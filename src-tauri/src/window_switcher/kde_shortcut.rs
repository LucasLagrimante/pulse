//! Libera e devolve o Alt+Tab do KWin pelo kglobalaccel (D-Bus).
//!
//! O KDE é dono do Alt+Tab ("Passear pelas janelas"): enquanto o atalho
//! estiver com ele, o `XGrabKey` do Pulse recebe `BadAccess`. Ao ligar o
//! Pulse Alt+Tab, as teclas originais das duas ações (direta e reversa) são
//! gravadas em `pulse-dir/window-switcher-kde-shortcuts.json` e zeradas com
//! `setForeignShortcutKeys`; ao desligar (ou ao sair do Pulse) o backup é
//! reaplicado e apagado. Se o Pulse cair com o atalho tomado, o backup
//! continua em disco e é devolvido no próximo início com a função desligada.
//!
//! Nada é apagado do `kglobalshortcutsrc` à mão: quem grava é o próprio
//! kglobalaccel, então o KWin e as Configurações do Sistema enxergam a troca.

use super::model::{find_action_id, KWIN_ACTIONS};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use zbus::blocking::Connection;

const SERVICE: &str = "org.kde.kglobalaccel";
const PATH: &str = "/kglobalaccel";
const IFACE: &str = "org.kde.KGlobalAccel";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct BackupEntry {
    action_id: Vec<String>,
    /// Sequências de tecla no formato do Qt (`a(ai)`).
    keys: Vec<Vec<i32>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Backup {
    entries: Vec<BackupEntry>,
}

fn backup_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("window-switcher-kde-shortcuts.json")
}

fn read_backup() -> Option<Backup> {
    let text = std::fs::read_to_string(backup_path()).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_backup(backup: &Backup) -> Result<(), String> {
    let path = backup_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(backup).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// Sessão do KDE Plasma (o kglobalaccel só existe lá).
pub fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.split(':').any(|part| part.eq_ignore_ascii_case("KDE")))
        .unwrap_or(false)
}

/// Há atalho do KDE tomado pelo Pulse (backup pendente em disco).
pub fn has_pending_backup() -> bool {
    backup_path().exists()
}

fn connect() -> Result<Connection, String> {
    Connection::session().map_err(|e| format!("D-Bus da sessão indisponível: {e}"))
}

fn kwin_action_ids(conn: &Connection) -> Result<Vec<Vec<String>>, String> {
    let reply = conn
        .call_method(
            Some(SERVICE),
            PATH,
            Some(IFACE),
            "allActionsForComponent",
            &(vec!["kwin".to_owned()],),
        )
        .map_err(|e| format!("kglobalaccel (allActionsForComponent): {e}"))?;
    reply
        .body()
        .deserialize::<Vec<Vec<String>>>()
        .map_err(|e| format!("kglobalaccel (resposta inesperada): {e}"))
}

fn shortcut_keys(conn: &Connection, action_id: &[String]) -> Result<Vec<Vec<i32>>, String> {
    let reply = conn
        .call_method(
            Some(SERVICE),
            PATH,
            Some(IFACE),
            "shortcutKeys",
            &(action_id.to_vec(),),
        )
        .map_err(|e| format!("kglobalaccel (shortcutKeys): {e}"))?;
    let keys: Vec<(Vec<i32>,)> = reply
        .body()
        .deserialize()
        .map_err(|e| format!("kglobalaccel (shortcutKeys, resposta): {e}"))?;
    Ok(keys.into_iter().map(|(seq,)| seq).collect())
}

fn set_keys(conn: &Connection, action_id: &[String], keys: &[Vec<i32>]) -> Result<(), String> {
    let payload: Vec<(Vec<i32>,)> = keys.iter().map(|seq| (seq.clone(),)).collect();
    conn.call_method(
        Some(SERVICE),
        PATH,
        Some(IFACE),
        "setForeignShortcutKeys",
        &(action_id.to_vec(), payload),
    )
    .map(|_| ())
    .map_err(|e| format!("kglobalaccel (setForeignShortcutKeys): {e}"))
}

/// Resultado de [`take_over`], para a interface explicar o que aconteceu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takeover {
    /// Atalho do KWin liberado agora (backup gravado).
    Released,
    /// Já estava liberado por uma execução anterior (backup existente).
    AlreadyReleased,
    /// Não é KDE: nada a liberar.
    NotKde,
}

/// Grava as teclas atuais do KWin e zera o Alt+Tab dele.
pub fn take_over() -> Result<Takeover, String> {
    if !is_kde() {
        return Ok(Takeover::NotKde);
    }
    let conn = connect()?;
    let all = kwin_action_ids(&conn)?;
    let existing = read_backup();
    let mut backup = existing.clone().unwrap_or_default();
    let mut ids = Vec::new();
    for action in KWIN_ACTIONS {
        let Some(id) = find_action_id(&all, action) else {
            continue;
        };
        // Com backup já existente (Pulse caiu com o atalho tomado) as teclas
        // atuais estão vazias: o backup antigo é a verdade.
        if !backup
            .entries
            .iter()
            .any(|e| e.action_id.get(1) == id.get(1))
        {
            let keys = shortcut_keys(&conn, &id)?;
            backup.entries.push(BackupEntry {
                action_id: id.clone(),
                keys,
            });
        }
        ids.push(id);
    }
    if ids.is_empty() {
        return Err("O KWin não expõe a ação \"Passear pelas janelas\".".into());
    }
    // Backup em disco antes de mexer: se algo falhar no meio, dá para devolver.
    write_backup(&backup)?;
    for id in &ids {
        set_keys(&conn, id, &[])?;
    }
    Ok(if existing.is_some() {
        Takeover::AlreadyReleased
    } else {
        Takeover::Released
    })
}

/// Devolve ao KWin as teclas do backup e apaga o arquivo. Sem backup, nada.
pub fn restore() -> Result<bool, String> {
    let Some(backup) = read_backup() else {
        return Ok(false);
    };
    let conn = connect()?;
    for entry in &backup.entries {
        set_keys(&conn, &entry.action_id, &entry.keys)?;
    }
    std::fs::remove_file(backup_path()).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_round_trips_qt_key_sequences() {
        let backup = Backup {
            entries: vec![BackupEntry {
                action_id: vec![
                    "kwin".into(),
                    "Walk Through Windows".into(),
                    "KWin".into(),
                    "Passear pelas janelas".into(),
                ],
                // Alt+Tab = Qt::ALT | Qt::Key_Tab.
                keys: vec![vec![150_994_945, 0, 0, 0]],
            }],
        };
        let text = serde_json::to_string(&backup).expect("serializa");
        assert_eq!(serde_json::from_str::<Backup>(&text).expect("lê"), backup);
    }
}
