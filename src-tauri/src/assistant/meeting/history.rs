//! Listagem e gestão do histórico de reuniões em `%LOCALAPPDATA%\Pulse\meetings\`.

use super::{summary, writer};
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingInfo {
    pub name: String,
    pub timestamp_ms: i64,
    pub duration_secs: u64,
    pub speakers: Vec<String>,
    pub lines: usize,
    pub preview: String,
    /// `"recording"` | `"finishing"` | `"unfinished"` | `"transcribed"` | `"summarizing"` | `"summarized"`
    pub state: String,
    pub files: Vec<String>,
    pub participants: Vec<String>,
}

pub fn meetings_root() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("meetings")
}

/// Resolve um nome de pasta validando contra path traversal.
pub fn resolve_meeting_dir(name: &str) -> Result<PathBuf, String> {
    let clean = name.trim();
    if clean.is_empty() || clean.contains("..") || clean.contains('/') || clean.contains('\\') {
        return Err("Nome de reunião inválido.".into());
    }
    Ok(meetings_root().join(clean))
}

pub fn list_meetings(active_name: Option<&str>, active_phase: &str) -> Vec<MeetingInfo> {
    let root = meetings_root();
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

    dirs.into_iter()
        .filter_map(|dir| inspect_dir(&dir, active_name, active_phase))
        .collect()
}

fn inspect_dir(dir: &Path, active_name: Option<&str>, active_phase: &str) -> Option<MeetingInfo> {
    let name = dir.file_name()?.to_str()?.to_owned();
    let files: Vec<String> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|f| !is_blank_ai_file(dir, f))
        .collect();

    let has = |f: &str| files.iter().any(|x| x == f);
    let mut transcript = writer::load_jsonl(&dir.join("transcript-final.jsonl"));
    if transcript.is_empty() {
        transcript = writer::load_jsonl(&dir.join("transcript.jsonl"));
    }

    let duration_secs = transcript.iter().map(|e| e.end_ms).max().unwrap_or(0) / 1000;

    let mut speaker_set = BTreeSet::new();
    for e in &transcript {
        if !e.speaker.trim().is_empty() {
            speaker_set.insert(e.speaker.clone());
        }
    }
    let speakers: Vec<String> = speaker_set.into_iter().collect();

    let preview: String = transcript
        .iter()
        .take(5)
        .map(|e| format!("{}: {}", e.speaker, e.text.trim()))
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(400)
        .collect();

    let state = if active_name == Some(name.as_str()) {
        if active_phase == "finishing" {
            "finishing".to_owned()
        } else {
            "recording".to_owned()
        }
    } else if summary::is_summarizing(dir) {
        "summarizing".to_owned()
    } else if has("resumo.md") || has("ata.md") {
        "summarized".to_owned()
    } else if has("transcript-final.md") || has("transcript-final.jsonl") {
        "transcribed".to_owned()
    } else {
        "unfinished".to_owned()
    };

    let timestamp_ms = parse_dir_timestamp(&name).unwrap_or_else(|| {
        fs::metadata(dir)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    });

    Some(MeetingInfo {
        name,
        timestamp_ms,
        duration_secs,
        speakers,
        lines: transcript.len(),
        preview,
        state,
        files,
        participants: writer::load_participants(dir),
    })
}

/// Arquivo de IA sem texto conta como ausente: uma geração que falhou (versões antigas gravavam
/// a resposta vazia do modelo) não pode marcar a reunião como "Com resumo e ata" e esconder o
/// botão de gerar. Arquivos que não são da IA (áudio, transcrição) nunca são filtrados.
fn is_blank_ai_file(dir: &Path, file: &str) -> bool {
    if !summary::AI_FILES.contains(&file) {
        return false;
    }
    match fs::read_to_string(dir.join(file)) {
        Ok(text) => text.trim().is_empty(),
        Err(_) => false,
    }
}

fn parse_dir_timestamp(name: &str) -> Option<i64> {
    chrono::NaiveDateTime::parse_from_str(name, "%Y-%m-%d_%H-%M-%S")
        .ok()
        .and_then(|ndt| ndt.and_local_timezone(chrono::Local).single())
        .map(|dt| dt.timestamp_millis())
}

pub fn read_best_transcript(name: &str) -> Result<String, String> {
    let dir = resolve_meeting_dir(name)?;
    for candidate in [
        "transcricao-revisada.md",
        "transcript-final.md",
        "transcript.md",
    ] {
        let p = dir.join(candidate);
        if p.is_file() {
            return fs::read_to_string(p).map_err(|e| e.to_string());
        }
    }
    Err("Transcrição não encontrada.".into())
}

pub fn read_meeting_file(name: &str, file: &str) -> Result<String, String> {
    let dir = resolve_meeting_dir(name)?;
    if file.contains("..") || file.contains('/') || file.contains('\\') {
        return Err("Nome de arquivo inválido.".into());
    }
    let path = dir.join(file);
    fs::read_to_string(path).map_err(|e| format!("Falha ao ler {file}: {e}"))
}

pub fn delete_ai_files(name: &str) -> Result<(), String> {
    let dir = resolve_meeting_dir(name)?;
    for f in summary::AI_FILES {
        let p = dir.join(f);
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
    Ok(())
}

pub fn delete_meeting(name: &str) -> Result<(), String> {
    let dir = resolve_meeting_dir(name)?;
    if !dir.exists() {
        return Ok(());
    }
    fs::remove_dir_all(dir).map_err(|e| format!("Falha ao excluir reunião: {e}"))
}

pub fn open_path_in_os(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = path;
        Err("Abertura de pasta indisponível nesta plataforma.".into())
    }
}

/// Abre o gerenciador de arquivos destacando `path` quando for um arquivo.
pub fn reveal_path_in_os(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        return open_path_in_os(path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let mut command = crate::process::hidden_command("explorer.exe");
        command.raw_arg(format!(r#"/select,"{}""#, path.display()));
        command.spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let target = path.parent().unwrap_or(path);
        open_path_in_os(target)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = path;
        Err("Abertura de pasta indisponível nesta plataforma.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_ai_files_do_not_mark_meeting_as_summarized() {
        let dir = std::env::temp_dir().join(format!(
            "pulse-meeting-test-{}_00-00-00",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("transcript-final.jsonl"),
            r#"{"start_ms":0,"end_ms":1000,"speaker":"Eu","channel":"mic","text":"Oi"}"#,
        )
        .unwrap();
        fs::write(dir.join("resumo.md"), "\n").unwrap();
        fs::write(dir.join("ata.md"), "  \n").unwrap();
        fs::write(dir.join("transcript-final.md"), "").unwrap();

        let info = inspect_dir(&dir, None, "idle").unwrap();
        assert_eq!(info.state, "transcribed");
        assert!(!info.files.iter().any(|f| f == "resumo.md" || f == "ata.md"));
        // Transcrição vazia não é arquivo de IA: continua listada.
        assert!(info.files.iter().any(|f| f == "transcript-final.md"));

        fs::write(dir.join("resumo.md"), "# Resumo\n").unwrap();
        let info = inspect_dir(&dir, None, "idle").unwrap();
        assert_eq!(info.state, "summarized");

        let _ = fs::remove_dir_all(&dir);
    }
}
