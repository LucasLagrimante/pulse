//! Gatilho do Pulse Runner no Linux: atalho global via `XGrabKey`.
//!
//! No Windows o Runner abre no toque da tecla Windows (hook de baixo nível).
//! No X11 isso não é viável sem brigar com o KDE, que já usa o toque do Super
//! para o Menu de Aplicativos; por isso o gatilho é uma **combinação**:
//!
//! - padrão: **Super+Espaço**;
//! - se o KDE (ou outro programa) já a usa (`BadAccess`), cai para
//!   **Alt+Shift+Espaço** (o `Ctrl+Alt+Espaço` é do assistente, não serve);
//! - no Wayland, ou se nenhuma funcionar, o caminho garantido é ligar um
//!   atalho do sistema ao comando `pulse-windows --launcher-toggle`.
//!
//! Reaproveita o `XGrabKey` do assistente (`assistant::hotkey`) num *slot*
//! próprio, independente do atalho do assistente.

use crate::assistant::config::HotkeyConfig;
use crate::assistant::hotkey::{self, Slot};
use serde::Serialize;
use std::sync::Mutex;

/// Super+Espaço.
pub fn primary_hotkey() -> HotkeyConfig {
    HotkeyConfig {
        ctrl: false,
        alt: false,
        shift: false,
        win: true,
        key: 0x20,
    }
}

/// Alt+Shift+Espaço, usado quando o primário já está tomado.
pub fn fallback_hotkey() -> HotkeyConfig {
    HotkeyConfig {
        ctrl: false,
        alt: true,
        shift: true,
        win: false,
        key: 0x20,
    }
}

/// Estado do gatilho para a interface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerStatus {
    /// Atalho global registrado agora (ex.: "Super + Espaço").
    pub active_label: Option<String>,
    /// O atalho padrão estava ocupado e entrou o alternativo.
    pub using_fallback: bool,
    /// Motivo de não haver atalho registrado.
    pub error: Option<String>,
    /// Comando para ligar a um atalho do sistema (fallback universal).
    pub toggle_command: String,
    /// Aviso de plataforma (Wayland).
    pub platform_note: Option<String>,
}

static STATUS: Mutex<Option<TriggerStatus>> = Mutex::new(None);

fn toggle_command() -> String {
    format!("pulse-windows {}", hotkey::RUNNER_TOGGLE_ARG)
}

fn platform_note() -> Option<String> {
    crate::assistant::x11::wayland_session().then(|| {
        format!(
            "Sessão Wayland: o atalho global depende do compositor e pode não disparar. \
             Para garantir, crie um atalho do sistema (no KDE: Configurações do Sistema → \
             Atalhos → Novo → Comando) que execute `{}`.",
            toggle_command()
        )
    })
}

fn store(status: TriggerStatus) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
}

pub fn status() -> TriggerStatus {
    STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| TriggerStatus {
            toggle_command: toggle_command(),
            platform_note: platform_note(),
            ..TriggerStatus::default()
        })
}

/// Liga ou solta o atalho do Runner.
pub fn apply(enabled: bool, on_press: impl Fn() + Clone + Send + 'static) -> Result<(), String> {
    if !enabled {
        hotkey::unregister_in(Slot::Runner);
        store(TriggerStatus {
            toggle_command: toggle_command(),
            platform_note: platform_note(),
            ..TriggerStatus::default()
        });
        return Ok(());
    }
    let primary = primary_hotkey();
    let (result, cfg, fallback) =
        match hotkey::register_in(Slot::Runner, &primary, on_press.clone()) {
            Ok(()) => (Ok(()), primary, false),
            Err(first) => {
                let alt = fallback_hotkey();
                match hotkey::register_in(Slot::Runner, &alt, on_press) {
                    Ok(()) => (Ok(()), alt, true),
                    Err(second) => (
                        Err(format!(
                            "{} ({first}) / {} ({second})",
                            hotkey::label(&primary),
                            hotkey::label(&alt)
                        )),
                        primary,
                        false,
                    ),
                }
            }
        };
    store(TriggerStatus {
        active_label: result.is_ok().then(|| hotkey::label(&cfg)),
        using_fallback: result.is_ok() && fallback,
        error: result.clone().err(),
        toggle_command: toggle_command(),
        platform_note: platform_note(),
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_is_super_space() {
        let cfg = primary_hotkey();
        assert!(cfg.win && !cfg.ctrl && !cfg.alt && !cfg.shift);
        assert_eq!(cfg.key, 0x20);
        assert_eq!(hotkey::label(&cfg), "Super + Espaço");
    }

    #[test]
    fn fallback_is_alt_shift_space() {
        assert_eq!(hotkey::label(&fallback_hotkey()), "Alt + Shift + Espaço");
    }

    #[test]
    fn hotkeys_never_collide_with_each_other_or_the_assistant() {
        let assistant = HotkeyConfig::default();
        let (a, b) = (primary_hotkey(), fallback_hotkey());
        assert_ne!(a, b);
        assert_ne!(a, assistant);
        assert_ne!(b, assistant);
    }

    #[test]
    fn default_status_exposes_toggle_command() {
        assert_eq!(toggle_command(), "pulse-windows --launcher-toggle");
        assert!(status().toggle_command.ends_with("--launcher-toggle"));
    }
}
