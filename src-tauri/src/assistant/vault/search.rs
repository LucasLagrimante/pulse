//! Busca híbrida no vault: BM25 (FTS5) + cosseno dos vetores, fundidos por RRF.

use super::super::secrets;
use super::index::blob_to_vec;
use crate::launcher::indexer::normalize_text;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;

pub const SNIPPET_CHARS: usize = 360;
const CANDIDATES: usize = 20;
const RRF_K: f64 = 60.0;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub path: String,
    pub heading: String,
    pub snippet: String,
    pub score: f64,
}

/// Consulta FTS5 segura: termos entre aspas unidos por OR.
pub fn fts_query(text: &str) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    for raw in normalize_text(text).split(|c: char| !c.is_alphanumeric()) {
        if raw.chars().count() < 2 || STOPWORDS.contains(&raw) {
            continue;
        }
        if !terms.iter().any(|t| t == raw) {
            terms.push(raw.to_owned());
        }
        if terms.len() >= 12 {
            break;
        }
    }
    if terms.is_empty() {
        return None;
    }
    Some(
        terms
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

const STOPWORDS: &[&str] = &[
    "de", "da", "do", "das", "dos", "em", "no", "na", "nos", "nas", "um", "uma", "os", "as", "que",
    "para", "por", "com", "se", "eu", "me", "meu", "minha", "sobre", "como", "the", "and", "of",
    "to", "in", "is", "ao", "ou", "mais", "isso", "esse", "essa", "tem",
];

pub fn rrf(lists: &[Vec<i64>]) -> Vec<(i64, f64)> {
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for list in lists {
        for (rank, id) in list.iter().enumerate() {
            *scores.entry(*id).or_insert(0.0) += 1.0 / (RRF_K + rank as f64 + 1.0);
        }
    }
    let mut out: Vec<(i64, f64)> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

/// Vetores em memória (carregados sob demanda, liberados quando ocioso).
#[derive(Debug, Default)]
pub struct VectorStore {
    pub ids: Vec<i64>,
    pub data: Vec<f32>,
    pub dim: usize,
}

impl VectorStore {
    pub fn load(conn: &Connection) -> Result<Self, String> {
        let mut stmt = conn
            .prepare("SELECT chunk_id, dim, data FROM vectors")
            .map_err(|e| e.to_string())?;
        let mut store = VectorStore::default();
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for (id, dim, blob) in rows.flatten() {
            let v = blob_to_vec(&blob);
            if store.dim == 0 {
                store.dim = dim as usize;
            }
            if v.len() != store.dim {
                continue;
            }
            store.ids.push(id);
            store.data.extend_from_slice(&v);
        }
        Ok(store)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn top_k(&self, query: &[f32], k: usize) -> Vec<i64> {
        if self.dim == 0 || query.len() != self.dim {
            return Vec::new();
        }
        let mut scored: Vec<(i64, f32)> = self
            .ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                (
                    *id,
                    cosine(query, &self.data[i * self.dim..(i + 1) * self.dim]),
                )
            })
            .filter(|(_, s)| *s > 0.15)
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.into_iter().take(k).map(|(id, _)| id).collect()
    }
}

fn fts_ids(conn: &Connection, text: &str) -> Vec<i64> {
    let Some(q) = fts_query(text) else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ?1 ORDER BY bm25(chunks_fts, 2.0, 1.0) LIMIT ?2",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![q, CANDIDATES as i64], |r| r.get::<_, i64>(0))
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

fn snippet(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SNIPPET_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(SNIPPET_CHARS).collect();
    format!("{}…", cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut))
}

pub fn search(
    conn: &Connection,
    store: Option<&VectorStore>,
    query_vec: Option<&[f32]>,
    text: &str,
    k: usize,
) -> Result<Vec<Hit>, String> {
    let k = k.clamp(1, 8);
    let mut lists = vec![fts_ids(conn, text)];
    if let (Some(store), Some(q)) = (store, query_vec) {
        lists.push(store.top_k(q, CANDIDATES));
    }
    let fused = rrf(&lists);
    let mut hits = Vec::new();
    // No máximo dois trechos da mesma nota.
    let mut per_note: HashMap<String, usize> = HashMap::new();
    for (id, score) in fused {
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT path, heading, text FROM chunks WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        let Some((path, heading, body)) = row else {
            continue;
        };
        if secrets::is_sensitive_path(&path) {
            continue;
        }
        let n = per_note.entry(path.clone()).or_insert(0);
        if *n >= 2 {
            continue;
        }
        *n += 1;
        hits.push(Hit {
            path,
            heading: secrets::redact_text(&heading).text,
            snippet: snippet(&secrets::redact_text(&body).text),
            score,
        });
        if hits.len() >= k {
            break;
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::super::index;
    use super::*;
    use std::fs;

    #[test]
    fn fts_query_quotes_and_drops_stopwords() {
        assert_eq!(
            fts_query("Como faço o backup do \"Pulse\"?").as_deref(),
            Some("\"faco\" OR \"backup\" OR \"pulse\"")
        );
        assert_eq!(fts_query("de da do"), None);
        assert_eq!(fts_query(""), None);
    }

    #[test]
    fn rrf_rewards_agreement() {
        let fused = rrf(&[vec![1, 2, 3], vec![3, 1, 9]]);
        assert_eq!(fused[0].0, 1);
        assert_eq!(fused[1].0, 3);
        assert!(fused.iter().any(|(id, _)| *id == 9));
    }

    #[test]
    fn cosine_basics() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
    }

    #[test]
    fn hybrid_search_finds_by_text_and_vector() {
        let dir = std::env::temp_dir().join(format!(
            "pulse-search-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Backup.md"),
            "# Backup\nUse o restic para cópias diárias.",
        )
        .unwrap();
        fs::write(dir.join("Receita.md"), "# Bolo\nFarinha, ovos e açúcar.").unwrap();
        let conn = index::open(None).unwrap();
        // Vetor de mentira: [tem "restic", tem "bolo"].
        let embed = |texts: Vec<String>| -> Result<Vec<Vec<f32>>, String> {
            Ok(texts
                .iter()
                .map(|t| {
                    let t = t.to_lowercase();
                    vec![
                        t.contains("restic") as i32 as f32,
                        t.contains("bolo") as i32 as f32,
                    ]
                })
                .collect())
        };
        index::sync(&conn, &dir, &[], Some(&embed)).unwrap();
        let store = VectorStore::load(&conn).unwrap();
        assert_eq!(store.len(), 2);

        // Texto acerta direto (acento ignorado).
        let hits = search(&conn, Some(&store), None, "copias diarias", 3).unwrap();
        assert_eq!(hits[0].path, "Backup.md");

        // Só o vetor acerta (nenhuma palavra em comum).
        let hits = search(&conn, Some(&store), Some(&[0.0, 1.0]), "sobremesa", 3).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "Receita.md");
        let _ = fs::remove_dir_all(dir);
    }
}
