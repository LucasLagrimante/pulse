//! Leitura e criação de notas com caminho sempre preso ao vault.
//!
//! O assistente **nunca sobrescreve nem apaga**: se o nome já existe, cria
//! "Título (2).md", "Título (3).md"…

use super::super::secrets;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub const READ_MAX_BYTES: usize = 6 * 1024;
pub const NOTE_MAX_BYTES: usize = 64 * 1024;

/// Resolve `relative` dentro de `root` sem permitir sair dele
/// (rejeita absolutos, `..`, prefixos de unidade e links que apontem para fora).
pub fn resolve_inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = Path::new(relative.trim().trim_start_matches(['/', '\\']));
    if rel.as_os_str().is_empty() {
        return Err("Caminho vazio.".into());
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err("Caminho fora do vault não é permitido.".into()),
        }
    }
    let root_canon = root
        .canonicalize()
        .map_err(|_| "Vault não encontrado.".to_owned())?;
    let joined = root_canon.join(rel);
    // Se já existe, o caminho real (seguindo links) precisa continuar dentro.
    if joined.exists() {
        let real = joined
            .canonicalize()
            .map_err(|_| "Caminho inválido.".to_owned())?;
        if !real.starts_with(&root_canon) {
            return Err("Caminho fora do vault não é permitido.".into());
        }
        return Ok(real);
    }
    // Não existe: confere o pai mais próximo que existe.
    let mut ancestor = joined.parent();
    while let Some(a) = ancestor {
        if a.exists() {
            let real = a
                .canonicalize()
                .map_err(|_| "Caminho inválido.".to_owned())?;
            if !real.starts_with(&root_canon) {
                return Err("Caminho fora do vault não é permitido.".into());
            }
            break;
        }
        ancestor = a.parent();
    }
    Ok(joined)
}

/// Nome de arquivo seguro a partir de um título livre.
pub fn sanitize_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_matches('.').trim().to_owned();
    let name: String = name.chars().take(100).collect();
    // Nomes reservados do Windows.
    let upper = name.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].iter().any(|r| upper == *r)
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if name.is_empty() || reserved {
        "Nota do Pulse".to_owned()
    } else {
        name
    }
}

/// Primeiro caminho livre: `Título.md`, `Título (2).md`, …
pub fn unique_note_path(dir: &Path, title: &str) -> PathBuf {
    let base = sanitize_title(title);
    let first = dir.join(format!("{base}.md"));
    if !first.exists() {
        return first;
    }
    for n in 2..10_000 {
        let candidate = dir.join(format!("{base} ({n}).md"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!(
        "{base} ({}).md",
        chrono::Utc::now().timestamp_millis()
    ))
}

pub fn read_note(root: &Path, relative: &str) -> Result<(String, bool), String> {
    if secrets::is_sensitive_path(relative) {
        return Err(
            "Leitura bloqueada: arquivo identificado como credencial ou dado sensível.".into(),
        );
    }
    let path = resolve_inside(root, relative)?;
    if path.extension().and_then(|e| e.to_str()) != Some("md") {
        return Err("Só notas .md podem ser lidas.".into());
    }
    if let Ok(root_canon) = root.canonicalize() {
        if let Ok(rel_real) = path.strip_prefix(&root_canon) {
            if secrets::is_sensitive_path(&rel_real.to_string_lossy()) {
                return Err(
                    "Leitura bloqueada: arquivo identificado como credencial ou dado sensível."
                        .into(),
                );
            }
        }
    }
    let bytes = fs::read(&path).map_err(|_| "Nota não encontrada.".to_owned())?;
    let truncated = bytes.len() > READ_MAX_BYTES;
    let mut end = bytes.len().min(READ_MAX_BYTES);
    while end > 0 && std::str::from_utf8(&bytes[..end]).is_err() {
        end -= 1;
    }
    let raw = String::from_utf8_lossy(&bytes[..end]);
    if secrets::has_sensitive_frontmatter(&raw) {
        return Err(
            "Leitura bloqueada: nota marcada como privada ou contendo dados sensíveis.".into(),
        );
    }
    let clean = secrets::redact_text(&raw).text;
    Ok((clean, truncated))
}

/// Cria uma nota nova; devolve o caminho relativo ao vault.
pub fn create_note(
    root: &Path,
    folder: &str,
    title: &str,
    content: &str,
    now_iso: &str,
) -> Result<String, String> {
    if content.len() > NOTE_MAX_BYTES {
        return Err("Conteúdo grande demais para uma nota.".into());
    }
    let folder = if folder.trim().is_empty() {
        "."
    } else {
        folder
    };
    let clean_content = secrets::redact_text(content).text;
    let dir = resolve_inside(root, folder)?;
    fs::create_dir_all(&dir).map_err(|e| format!("Falha ao criar a pasta: {e}"))?;
    let path = unique_note_path(&dir, title);
    let body = format!(
        "---\ncreated: {now_iso}\nsource: pulse-assistant\n---\n\n# {}\n\n{}\n",
        sanitize_title(title),
        clean_content.trim()
    );
    // `create_new` garante que nada existente é sobrescrito (corrida inclusa).
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("Falha ao criar a nota: {e}"))?;
    file.write_all(body.as_bytes())
        .map_err(|e| format!("Falha ao gravar a nota: {e}"))?;
    let root_canon = root.canonicalize().map_err(|e| e.to_string())?;
    let real = path.canonicalize().unwrap_or(path);
    Ok(real
        .strip_prefix(&root_canon)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pulse-vault-{tag}-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rejects_escapes() {
        let v = temp_vault("esc");
        assert!(resolve_inside(&v, "../fora.md").is_err());
        assert!(resolve_inside(&v, "a/../../fora.md").is_err());
        #[cfg(windows)]
        assert!(resolve_inside(&v, "C:\\Windows\\win.ini").is_err());
        assert!(resolve_inside(&v, "").is_err());
        assert!(resolve_inside(&v, "Pasta/Nova nota.md").is_ok());
        // Barra inicial é tratada como relativa, nunca como raiz do disco.
        assert!(resolve_inside(&v, "/Pulse/x.md")
            .unwrap()
            .starts_with(v.canonicalize().unwrap()));
        let _ = fs::remove_dir_all(v);
    }

    #[test]
    fn sanitizes_titles() {
        assert_eq!(
            sanitize_title("Manual: backup/restauração?"),
            "Manual backup restauração"
        );
        assert_eq!(sanitize_title("..."), "Nota do Pulse");
        assert_eq!(sanitize_title("CON"), "Nota do Pulse");
        assert_eq!(sanitize_title("com1"), "Nota do Pulse");
        assert_eq!(sanitize_title("Console"), "Console");
    }

    #[test]
    fn create_never_overwrites() {
        let v = temp_vault("new");
        let a = create_note(&v, "Pulse", "Manual", "Conteúdo A", "2026-11-28").unwrap();
        let b = create_note(&v, "Pulse", "Manual", "Conteúdo B", "2026-11-28").unwrap();
        assert_eq!(a, "Pulse/Manual.md");
        assert_eq!(b, "Pulse/Manual (2).md");
        let (text, truncated) = read_note(&v, &a).unwrap();
        assert!(text.contains("Conteúdo A"));
        assert!(text.contains("source: pulse-assistant"));
        assert!(!truncated);
        assert!(create_note(&v, "../fora", "x", "y", "z").is_err());
        let _ = fs::remove_dir_all(v);
    }

    #[test]
    fn read_rejects_non_markdown() {
        let v = temp_vault("read");
        fs::write(v.join("segredo.txt"), "x").unwrap();
        assert!(read_note(&v, "segredo.txt").is_err());
        let _ = fs::remove_dir_all(v);
    }

    #[test]
    fn read_blocks_sensitive_files_and_redacts_inline_secrets() {
        let v = temp_vault("read-secrets");
        let fake_aws = concat!("AKIA", "IOSFODNN7EXAMPLE");
        let fake_gh = concat!("ghp", "_", "1234567890abcdef1234567890abcdef1234");
        fs::create_dir_all(v.join("Credenciais")).unwrap();
        fs::write(v.join("Credenciais/aws.md"), fake_aws).unwrap();
        fs::write(
            v.join("Privada.md"),
            "---\nprivate: true\n---\nConteúdo privado",
        )
        .unwrap();
        fs::write(
            v.join("Anotacao.md"),
            format!("Resumo normal\nCPF: 123.456.789-00\nTOKEN={fake_gh}"),
        )
        .unwrap();

        assert!(read_note(&v, "Credenciais/aws.md").is_err());
        assert!(read_note(&v, "Privada.md").is_err());
        let (text, _) = read_note(&v, "Anotacao.md").unwrap();
        assert!(text.contains("Resumo normal"));
        assert!(!text.contains("123.456.789-00"));
        assert!(!text.contains(fake_gh));
        let _ = fs::remove_dir_all(v);
    }
}
