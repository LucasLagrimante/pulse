//! Pulse Alt+Tab — alternador de janelas próprio (Beta, Linux X11 e Windows).
//!
//! Substitui o Alt+Tab do sistema por um painel do Pulse com miniatura de
//! cada janela, ícone, CPU e memória do app (árvore de processos), área de
//! trabalho e estado, fechamento com Q e busca por nome (Espaço).
//!
//! - Linux (X11): o Alt+Tab do KDE é liberado pelo kglobalaccel ao ligar e
//!   devolvido ao desligar ou ao sair do Pulse ([`kde_shortcut`]). No Wayland
//!   o sistema não deixa um app listar janelas de outros clientes nem
//!   capturar o Alt+Tab: a função aparece como indisponível, com o motivo.
//! - Windows: um hook `WH_KEYBOARD_LL` engole o Tab do Alt+Tab; sem o hook
//!   (função desligada, Pulse fechado ou caído) o alternador do Windows volta
//!   sozinho, sem nada a restaurar.
//! - macOS: o alternador continua o do sistema.

pub mod model;

#[cfg(target_os = "linux")]
mod grab;
#[cfg(target_os = "linux")]
mod kde_shortcut;
#[cfg(any(target_os = "linux", windows))]
mod proc_stats;
#[cfg(any(target_os = "linux", windows))]
mod session;
#[cfg(target_os = "linux")]
#[path = "window_switcher/linux_sys.rs"]
mod sys;
#[cfg(windows)]
#[path = "window_switcher/win_sys.rs"]
mod sys;
#[cfg(any(target_os = "linux", windows))]
mod thumbs;

use serde::Serialize;
use tauri::AppHandle;

pub const WINDOW_LABEL: &str = "window-switcher";

/// Estado da função para a tela Beta.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwitcherStatus {
    /// A sessão gráfica permite (Linux X11 ou Windows).
    pub supported: bool,
    pub unsupported_reason: Option<String>,
    /// Atalho registrado e captura de teclado rodando.
    pub active: bool,
    pub shortcut_label: Option<String>,
    /// Sessão do KDE Plasma (o Alt+Tab do KWin é liberado/devolvido).
    pub kde: bool,
    /// O Alt+Tab do KWin está liberado pelo Pulse agora.
    pub kde_released: bool,
    pub error: Option<String>,
}

#[cfg(not(any(target_os = "linux", windows)))]
const UNSUPPORTED: &str =
    "O Pulse Alt+Tab existe no Linux (sessão X11) e no Windows. Aqui o alternador continua o do sistema.";

pub fn init(app: AppHandle) {
    #[cfg(any(target_os = "linux", windows))]
    session::init(app);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = app;
}

/// Liga ou desliga (chamado pela tela Beta, fora da thread da interface).
pub fn apply(enabled: bool) -> Result<(), String> {
    #[cfg(any(target_os = "linux", windows))]
    {
        session::apply(enabled)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        if enabled {
            Err(UNSUPPORTED.to_owned())
        } else {
            Ok(())
        }
    }
}

pub fn shutdown() {
    #[cfg(any(target_os = "linux", windows))]
    session::shutdown();
}

pub fn on_focus_lost() {
    #[cfg(any(target_os = "linux", windows))]
    session::on_focus_lost();
}

#[tauri::command]
pub async fn window_switcher_status() -> SwitcherStatus {
    #[cfg(any(target_os = "linux", windows))]
    {
        session::status()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        SwitcherStatus {
            unsupported_reason: Some(UNSUPPORTED.to_owned()),
            ..SwitcherStatus::default()
        }
    }
}

#[tauri::command]
pub async fn window_switcher_snapshot() -> Option<serde_json::Value> {
    #[cfg(any(target_os = "linux", windows))]
    {
        serde_json::to_value(session::snapshot()).ok()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

#[tauri::command]
pub async fn window_switcher_select(session_id: u64, index: usize) {
    #[cfg(any(target_os = "linux", windows))]
    session::select(session_id, index);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (session_id, index);
}

#[tauri::command]
pub async fn window_switcher_commit(session_id: u64, window_id: u64) {
    #[cfg(any(target_os = "linux", windows))]
    session::commit(session_id, window_id);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (session_id, window_id);
}

#[tauri::command]
pub async fn window_switcher_cancel(session_id: u64) {
    #[cfg(any(target_os = "linux", windows))]
    session::cancel(session_id);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = session_id;
}

#[tauri::command]
pub async fn window_switcher_close_window(session_id: u64, window_id: u64) {
    #[cfg(any(target_os = "linux", windows))]
    session::close(session_id, window_id);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (session_id, window_id);
}

/// Abre o painel em modo busca (botão "Testar agora" da tela Beta).
#[tauri::command]
pub async fn window_switcher_open() -> Result<(), String> {
    #[cfg(any(target_os = "linux", windows))]
    {
        tauri::async_runtime::spawn_blocking(session::open_search)
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Err(UNSUPPORTED.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::WINDOW_LABEL;

    /// Sem estar na capability, a janela não consegue chamar comando nem ouvir
    /// evento: o React cai na rota `main` e o painel vira um retângulo vazio.
    #[test]
    fn capability_lista_a_janela_do_alt_tab() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let windows = capability["windows"].as_array().expect("lista de janelas");
        assert!(windows.iter().any(|w| w.as_str() == Some(WINDOW_LABEL)));
    }
}
