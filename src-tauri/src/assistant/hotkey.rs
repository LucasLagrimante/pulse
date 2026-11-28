//! Atalho global do assistente via `RegisterHotKey`.
//!
//! Sem hook de teclado de baixo nível: `RegisterHotKey` é o mecanismo oficial
//! do Windows, não injeta nada em outros processos e convive com anti-cheat
//! (BattlEye, EAC) — por isso funciona dentro de jogos sem o `game_guard`.

use super::config::HotkeyConfig;

#[cfg(windows)]
mod imp {
    use super::HotkeyConfig;
    use std::sync::Mutex;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT, MOD_WIN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY,
    };

    const HOTKEY_ID: i32 = 0x5055; // "PU"
    const WM_QUIT_HOTKEY: u32 = WM_APP + 0x51;

    static THREAD: Mutex<Option<u32>> = Mutex::new(None);

    pub fn register(
        cfg: &HotkeyConfig,
        on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        unregister();
        let mut mods: HOT_KEY_MODIFIERS = MOD_NOREPEAT;
        if cfg.ctrl {
            mods |= MOD_CONTROL;
        }
        if cfg.alt {
            mods |= MOD_ALT;
        }
        if cfg.shift {
            mods |= MOD_SHIFT;
        }
        if cfg.win {
            mods |= MOD_WIN;
        }
        let vk = cfg.key;
        let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        std::thread::Builder::new()
            .name("pulse-assistant-hotkey".into())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                if RegisterHotKey(None, HOTKEY_ID, mods, vk).is_err() {
                    let _ = tx.send(Err(
                        "Esse atalho já está em uso por outro programa. Escolha outro.".into(),
                    ));
                    return;
                }
                let _ = tx.send(Ok(tid));
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                        on_press();
                    } else if msg.message == WM_QUIT_HOTKEY {
                        break;
                    }
                }
                let _ = UnregisterHotKey(None, HOTKEY_ID);
            })
            .map_err(|e| e.to_string())?;
        let tid = rx
            .recv()
            .map_err(|_| "Falha ao registrar o atalho.".to_owned())??;
        *THREAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(tid);
        Ok(())
    }

    pub fn unregister() {
        if let Some(tid) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT_HOTKEY, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::HotkeyConfig;

    pub fn register(
        _cfg: &HotkeyConfig,
        _on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        Err("Atalho global do assistente disponível apenas no Windows por enquanto.".into())
    }

    pub fn unregister() {}
}

pub use imp::{register, unregister};

/// Texto do atalho para a interface ("Ctrl + Alt + Espaço").
pub fn label(cfg: &HotkeyConfig) -> String {
    let mut parts: Vec<String> = Vec::new();
    if cfg.ctrl {
        parts.push("Ctrl".into());
    }
    if cfg.alt {
        parts.push("Alt".into());
    }
    if cfg.shift {
        parts.push("Shift".into());
    }
    if cfg.win {
        parts.push("Win".into());
    }
    let key = match cfg.key {
        0x20 => "Espaço".to_owned(),
        0x0D => "Enter".to_owned(),
        0x70..=0x87 => format!("F{}", cfg.key - 0x6F),
        k @ (0x30..=0x39 | 0x41..=0x5A) => char::from_u32(k).map(String::from).unwrap_or_default(),
        k => format!("Tecla {k:#04x}"),
    };
    parts.push(key);
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_readable() {
        assert_eq!(label(&HotkeyConfig::default()), "Ctrl + Alt + Espaço");
        assert_eq!(
            label(&HotkeyConfig {
                ctrl: false,
                alt: true,
                shift: true,
                win: false,
                key: 0x50
            }),
            "Alt + Shift + P"
        );
        assert_eq!(
            label(&HotkeyConfig {
                key: 0x7B,
                ..HotkeyConfig::default()
            }),
            "Ctrl + Alt + F12"
        );
    }
}
