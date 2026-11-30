//! Índice local do vault: FTS5 (BM25) + vetores Model2Vec em SQLite.
//!
//! Incremental por `mtime` + tamanho; a varredura segue as regras de I/O do
//! Pulse (ignora links, pastas ocultas e de sistema, cede a CPU a cada 15
//! arquivos e tem cota de arquivos).

use super::super::secrets;
use super::chunk::chunk_markdown;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const MAX_NOTES: usize = 20_000;
pub const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;
const EMBED_BATCH: usize = 48;

pub type EmbedFn<'a> = &'a dyn Fn(Vec<String>) -> Result<Vec<Vec<f32>>, String>;

pub fn open(path: Option<&Path>) -> Result<Connection, String> {
    let conn = match path {
        Some(p) => {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            Connection::open(p)
        }
        None => Connection::open_in_memory(),
    }
    .map_err(|e| format!("Índice do vault indisponível: {e}"))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS notes (
            path TEXT PRIMARY KEY, mtime INTEGER NOT NULL, size INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS chunks (
            id INTEGER PRIMARY KEY, path TEXT NOT NULL, heading TEXT NOT NULL,
            text TEXT NOT NULL, ord INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS idx_chunks_path ON chunks(path);
         CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
            heading, text, content='chunks', content_rowid='id',
            tokenize='unicode61 remove_diacritics 2');
         CREATE TABLE IF NOT EXISTS vectors (
            chunk_id INTEGER PRIMARY KEY, dim INTEGER NOT NULL, data BLOB NOT NULL);",
    )
    .map_err(|e| format!("Falha ao preparar o índice do vault: {e}"))?;
    Ok(conn)
}

pub fn vec_to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn blob_to_vec(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IndexReport {
    pub notes: usize,
    pub chunks: usize,
    pub vectors: usize,
    pub updated: usize,
    pub removed: usize,
    pub skipped: usize,
    /// Motivo de a busca semântica estar indisponível (só texto).
    pub semantic_unavailable: Option<String>,
    pub limited: bool,
}

/// Lista os `.md` do vault (relativos, com `/`), respeitando exclusões.
pub fn scan_notes(root: &Path, excluded: &[String]) -> (Vec<(String, i64, u64)>, bool) {
    let excluded: Vec<String> = excluded
        .iter()
        .map(|e| e.replace('\\', "/").trim_matches('/').to_lowercase())
        .collect();
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut seen = 0usize;
    let mut limited = false;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen.is_multiple_of(15) {
                std::thread::yield_now();
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue; // .obsidian, .trash, .git…
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let rel_lower = rel.to_lowercase();
            if excluded.iter().any(|e| {
                !e.is_empty() && (rel_lower == *e || rel_lower.starts_with(&format!("{e}/")))
            }) {
                continue;
            }
            if secrets::is_sensitive_path(&rel) {
                continue;
            }
            if ft.is_dir() {
                if matches!(name.as_str(), "node_modules" | "_resources") {
                    continue;
                }
                stack.push(path);
            } else if ft.is_file() && name.to_lowercase().ends_with(".md") {
                let Ok(meta) = entry.metadata() else { continue };
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                out.push((rel, mtime, meta.len()));
                if out.len() >= MAX_NOTES {
                    limited = true;
                    return (out, limited);
                }
            }
        }
    }
    (out, limited)
}

fn delete_note(conn: &Connection, path: &str) -> Result<(), String> {
    let ids: Vec<(i64, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, heading, text FROM chunks WHERE path = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    for (id, heading, text) in ids {
        conn.execute(
            "INSERT INTO chunks_fts(chunks_fts, rowid, heading, text) VALUES('delete', ?1, ?2, ?3)",
            params![id, heading, text],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM vectors WHERE chunk_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    conn.execute("DELETE FROM chunks WHERE path = ?1", params![path])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM notes WHERE path = ?1", params![path])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn index_note(
    conn: &Connection,
    root: &Path,
    rel: &str,
    mtime: i64,
    size: u64,
) -> Result<(Vec<(i64, String)>, bool), String> {
    delete_note(conn, rel)?;
    if secrets::is_sensitive_path(rel) {
        return Ok((Vec::new(), true));
    }
    let raw = std::fs::read_to_string(root.join(rel)).unwrap_or_default();
    if secrets::has_sensitive_frontmatter(&raw) {
        return Ok((Vec::new(), true));
    }
    let text = secrets::redact_text(&raw).text;
    let title = Path::new(rel)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut new_chunks = Vec::new();
    for (ord, chunk) in chunk_markdown(&title, &text).into_iter().enumerate() {
        conn.execute(
            "INSERT INTO chunks (path, heading, text, ord) VALUES (?1, ?2, ?3, ?4)",
            params![rel, chunk.heading, chunk.text, ord as i64],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO chunks_fts(rowid, heading, text) VALUES (?1, ?2, ?3)",
            params![id, chunk.heading, chunk.text],
        )
        .map_err(|e| e.to_string())?;
        // O título entra no texto embutido: ajuda notas curtas.
        new_chunks.push((id, format!("{title} — {}\n{}", chunk.heading, chunk.text)));
    }
    conn.execute(
        "INSERT OR REPLACE INTO notes (path, mtime, size) VALUES (?1, ?2, ?3)",
        params![rel, mtime, size as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok((new_chunks, false))
}

fn embed_missing(
    conn: &Connection,
    embed: Option<EmbedFn>,
    report: &mut IndexReport,
) -> Result<(), String> {
    let Some(embed) = embed else {
        report.semantic_unavailable = Some("Modelo de embeddings não instalado.".into());
        return Ok(());
    };
    let pending: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT c.id, c.path, c.heading, c.text FROM chunks c
                 LEFT JOIN vectors v ON v.chunk_id = c.id WHERE v.chunk_id IS NULL",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let path: String = r.get(1)?;
                let heading: String = r.get(2)?;
                let text: String = r.get(3)?;
                let title = Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Ok((r.get(0)?, format!("{title} — {heading}\n{text}")))
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    for batch in pending.chunks(EMBED_BATCH) {
        let texts: Vec<String> = batch.iter().map(|(_, t)| t.clone()).collect();
        match embed(texts) {
            Ok(vectors) if vectors.len() == batch.len() => {
                let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
                for ((id, _), v) in batch.iter().zip(vectors) {
                    tx.execute(
                        "INSERT OR REPLACE INTO vectors (chunk_id, dim, data) VALUES (?1, ?2, ?3)",
                        params![id, v.len() as i64, vec_to_blob(&v)],
                    )
                    .map_err(|e| e.to_string())?;
                }
                tx.commit().map_err(|e| e.to_string())?;
            }
            Ok(_) => {
                report.semantic_unavailable = Some("Resposta de embeddings incompleta.".into());
                break;
            }
            Err(e) => {
                report.semantic_unavailable = Some(e);
                break;
            }
        }
        std::thread::yield_now();
    }
    Ok(())
}

/// Sincroniza o índice com o vault. Bloqueante.
pub fn sync(
    conn: &Connection,
    root: &Path,
    excluded: &[String],
    embed: Option<EmbedFn>,
) -> Result<IndexReport, String> {
    let mut report = IndexReport::default();
    // Vault diferente ou versão antiga do filtro de segredos: reindexa do zero
    // para expurgar qualquer nota sensível indexada anteriormente.
    let root_key = root.to_string_lossy().into_owned();
    let indexed_root: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'root'", [], |r| {
            r.get(0)
        })
        .ok();
    let filter_ver: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'secrets_filter_version'",
            [],
            |r| r.get(0),
        )
        .ok();
    if indexed_root.as_deref() != Some(root_key.as_str())
        || filter_ver.as_deref() != Some(secrets::VAULT_FILTER_VERSION)
    {
        conn.execute_batch(
            "DELETE FROM vectors; DELETE FROM chunks; DELETE FROM notes;
             INSERT INTO chunks_fts(chunks_fts) VALUES('delete-all');",
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('root', ?1)",
            params![root_key],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('secrets_filter_version', ?1)",
            params![secrets::VAULT_FILTER_VERSION],
        )
        .map_err(|e| e.to_string())?;
    }

    let (files, limited) = scan_notes(root, excluded);
    report.limited = limited;
    let known: HashMap<String, (i64, i64)> = {
        let mut stmt = conn
            .prepare("SELECT path, mtime, size FROM notes")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    let current: std::collections::HashSet<&str> =
        files.iter().map(|(p, _, _)| p.as_str()).collect();
    for path in known.keys() {
        if !current.contains(path.as_str()) {
            delete_note(conn, path)?;
            report.removed += 1;
        }
    }
    for (i, (rel, mtime, size)) in files.iter().enumerate() {
        if *size > MAX_NOTE_BYTES {
            report.skipped += 1;
            continue;
        }
        if known.get(rel) == Some(&(*mtime, *size as i64)) {
            continue;
        }
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let (_, skipped) = index_note(&tx, root, rel, *mtime, *size)?;
        tx.commit().map_err(|e| e.to_string())?;
        if skipped {
            report.skipped += 1;
        } else {
            report.updated += 1;
        }
        if i % 15 == 0 {
            std::thread::yield_now();
        }
    }
    embed_missing(conn, embed, &mut report)?;
    report.notes = count(conn, "notes")?;
    report.chunks = count(conn, "chunks")?;
    report.vectors = count(conn, "vectors")?;
    Ok(report)
}

/// Reindexa uma nota recém-criada (sem varrer o vault inteiro).
pub fn index_one(
    conn: &Connection,
    root: &Path,
    rel: &str,
    embed: Option<EmbedFn>,
) -> Result<(), String> {
    let meta = std::fs::metadata(root.join(rel)).map_err(|e| e.to_string())?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    index_note(&tx, root, rel, mtime, meta.len())?;
    tx.commit().map_err(|e| e.to_string())?;
    let mut report = IndexReport::default();
    embed_missing(conn, embed, &mut report)
}

pub fn count(conn: &Connection, table: &str) -> Result<usize, String> {
    // `table` vem só de literais internos.
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
        r.get::<_, i64>(0)
    })
    .map(|n| n as usize)
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(crate) fn temp_vault(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pulse-index-{tag}-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(dir.join(".obsidian")).unwrap();
        fs::create_dir_all(dir.join("Projetos")).unwrap();
        fs::create_dir_all(dir.join("Privado")).unwrap();
        fs::write(
            dir.join("Backup.md"),
            "# Backup\nUse o restic para backup diário.",
        )
        .unwrap();
        fs::write(
            dir.join("Projetos/Pulse.md"),
            "# Pulse\nMonitor do Windows em Rust.",
        )
        .unwrap();
        fs::write(dir.join("Privado/Senhas.md"), "nada aqui").unwrap();
        fs::write(dir.join(".obsidian/app.md"), "config").unwrap();
        fs::write(dir.join("imagem.png"), "x").unwrap();
        dir
    }

    fn fake_embed(texts: Vec<String>) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|t| vec![t.len() as f32, 1.0, 0.0])
            .collect())
    }

    #[test]
    fn blob_roundtrip() {
        let v = vec![0.5f32, -1.25, 3.0];
        assert_eq!(blob_to_vec(&vec_to_blob(&v)), v);
    }

    #[test]
    fn scan_skips_hidden_excluded_and_non_md() {
        let v = temp_vault("scan");
        let (files, limited) = scan_notes(&v, &["privado".into()]);
        let mut names: Vec<&str> = files.iter().map(|(p, _, _)| p.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["Backup.md", "Projetos/Pulse.md"]);
        assert!(!limited);
        let _ = fs::remove_dir_all(v);
    }

    #[test]
    fn sync_is_incremental_and_tracks_removals() {
        let v = temp_vault("sync");
        // Privado/Senhas.md é bloqueado automaticamente pelo filtro de credenciais.
        fs::write(v.join("Privado/Notas.md"), "# Notas\nLembrete simples.").unwrap();
        let conn = open(None).unwrap();
        let r1 = sync(&conn, &v, &[], Some(&fake_embed)).unwrap();
        assert_eq!(r1.notes, 3);
        assert_eq!(r1.updated, 3);
        assert_eq!(r1.vectors, r1.chunks);
        assert!(r1.semantic_unavailable.is_none());

        let r2 = sync(&conn, &v, &[], Some(&fake_embed)).unwrap();
        assert_eq!(r2.updated, 0);

        fs::remove_file(v.join("Privado/Notas.md")).unwrap();
        let r3 = sync(&conn, &v, &[], None).unwrap();
        assert_eq!(r3.removed, 1);
        assert_eq!(r3.notes, 2);
        assert_eq!(r3.vectors, r3.chunks, "vetores órfãos removidos junto");
        let _ = fs::remove_dir_all(v);
    }

    #[test]
    fn sync_blocks_sensitive_files_and_redacts_secrets_in_notes() {
        let v = temp_vault("secrets");
        let fake_or = concat!("sk", "-or-v1-", "1234567890abcdef1234567890abcdef");
        fs::write(
            v.join("Projetos/Config.md"),
            format!("# Config\nAPI_KEY={fake_or}\nCPF: 123.456.789-00\nTexto comum."),
        )
        .unwrap();
        fs::write(
            v.join("Projetos/Pessoal.md"),
            "---\nsensitive: true\n---\nSegredo total",
        )
        .unwrap();
        let conn = open(None).unwrap();
        let report = sync(&conn, &v, &[], None).unwrap();
        assert!(
            report.skipped >= 1,
            "nota com frontmatter sensível deve ser pulada"
        );
        let stored: String = conn
            .query_row(
                "SELECT text FROM chunks WHERE path = 'Projetos/Config.md'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!stored.contains(fake_or));
        assert!(!stored.contains("123.456.789-00"));
        assert!(stored.contains("Texto comum."));
        let senhas_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM notes WHERE path LIKE '%Senhas%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(senhas_count, 0);
        let _ = fs::remove_dir_all(v);
    }

    #[test]
    fn sync_without_embeddings_reports_text_only() {
        let v = temp_vault("noemb");
        let conn = open(None).unwrap();
        let r = sync(&conn, &v, &[], None).unwrap();
        assert_eq!(r.vectors, 0);
        assert!(r.semantic_unavailable.is_some());
        let _ = fs::remove_dir_all(v);
    }
}
