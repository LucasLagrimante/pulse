//! Descobre os vaults do Obsidian pela configuração do próprio app
//! (`%APPDATA%\obsidian\obsidian.json`, `~/.config/obsidian/obsidian.json`).

use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DetectedVault {
    pub path: String,
    pub name: String,
    /// Aberto por último no Obsidian.
    pub open: bool,
    pub exists: bool,
}

pub fn obsidian_config_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("obsidian").join("obsidian.json"))
    }
    #[cfg(target_os = "macos")]
    {
        dirs::config_dir().map(|d| d.join("obsidian").join("obsidian.json"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Pacote nativo/AppImage primeiro; depois Flatpak e Snap.
        let native = dirs::config_dir().map(|d| d.join("obsidian").join("obsidian.json"));
        let sandboxed = dirs::home_dir().into_iter().flat_map(|home| {
            [
                home.join(".var/app/md.obsidian.Obsidian/config/obsidian/obsidian.json"),
                home.join("snap/obsidian/current/.config/obsidian/obsidian.json"),
            ]
        });
        native
            .clone()
            .into_iter()
            .chain(sandboxed)
            .find(|p| p.is_file())
            .or(native)
    }
}

/// Nome do vault a partir do caminho registrado pelo Obsidian.
///
/// `Path::file_name` só reconhece o separador da plataforma: no Linux, um
/// caminho vindo do `obsidian.json` do Windows (`C:\Notas\Pessoal`) seria
/// devolvido inteiro como nome. Separar por `\` e `/` mantém o rótulo certo em
/// qualquer sistema e também serve para caminhos UNC.
fn vault_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .find(|segment| !segment.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_owned())
}

pub fn parse_obsidian_json(text: &str) -> Vec<DetectedVault> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(vaults) = v.get("vaults").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out: Vec<(i64, DetectedVault)> = vaults
        .values()
        .filter_map(|entry| {
            let path = entry.get("path")?.as_str()?.to_owned();
            let name = vault_name(&path);
            let ts = entry.get("ts").and_then(Value::as_i64).unwrap_or(0);
            Some((
                ts,
                DetectedVault {
                    exists: Path::new(&path).is_dir(),
                    open: entry.get("open").and_then(Value::as_bool).unwrap_or(false),
                    name,
                    path,
                },
            ))
        })
        .collect();
    // Aberto primeiro, depois o usado mais recentemente.
    out.sort_by(|a, b| b.1.open.cmp(&a.1.open).then(b.0.cmp(&a.0)));
    out.into_iter().map(|(_, v)| v).collect()
}

pub fn detect() -> Vec<DetectedVault> {
    obsidian_config_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| parse_obsidian_json(&t))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vault_list_with_open_first() {
        let json = r#"{"vaults":{
            "a1":{"path":"C:\\Notas\\Trabalho","ts":100},
            "b2":{"path":"C:\\Notas\\Pessoal","ts":50,"open":true}
        }}"#;
        let v = parse_obsidian_json(json);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "Pessoal");
        assert!(v[0].open);
        assert_eq!(v[1].path, "C:\\Notas\\Trabalho");
    }

    #[test]
    fn tolerates_garbage() {
        assert!(parse_obsidian_json("não é json").is_empty());
        assert!(parse_obsidian_json(r#"{"vaults":[]}"#).is_empty());
    }
}
