//! Atalho global do assistente via `RegisterHotKey` (Windows) ou `XGrabKey`
//! (Linux/X11).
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

/// Linux (X11): `XGrabKey` na janela raiz, numa conexão própria do Xlib e
/// numa thread própria. Sem root e sem ler `/dev/input`: é o mesmo mecanismo
/// que os ambientes de desktop usam para os atalhos deles. O Xlib é carregado
/// em tempo de execução (`x11-dl`), então o Pulse abre mesmo sem libX11.
///
/// No Wayland o compositor só entrega teclas a clientes XWayland em foco (no
/// KDE, depende de "Suporte a aplicativos X11 legados"), então o atalho pode
/// não disparar: o caminho garantido é ligar um atalho do sistema ao comando
/// `pulse-windows --assistant-toggle` (ver `single_instance`).
#[cfg(target_os = "linux")]
mod imp {
    use super::super::x11::{self, Connection};
    use super::x11keys;
    use super::HotkeyConfig;
    use std::os::raw::{c_int, c_ulong};
    use std::sync::Mutex;
    use std::thread::JoinHandle;
    use x11_dl::xlib;

    struct Worker {
        /// Ponta de escrita do pipe que acorda a thread para encerrar.
        stop_fd: c_int,
        handle: JoinHandle<()>,
    }

    /// Atalhos independentes: cada um tem a própria conexão X, thread e pipe,
    /// então ligar/desligar um nunca mexe no outro.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Slot {
        Assistant,
        Runner,
    }

    impl Slot {
        fn index(self) -> usize {
            self as usize
        }

        fn thread_name(self) -> &'static str {
            match self {
                Slot::Assistant => "pulse-assistant-hotkey",
                Slot::Runner => "pulse-runner-hotkey",
            }
        }

        /// Comando de linha de comando equivalente (fallback no Wayland).
        fn toggle_arg(self) -> &'static str {
            match self {
                Slot::Assistant => super::TOGGLE_ARG,
                Slot::Runner => super::RUNNER_TOGGLE_ARG,
            }
        }
    }

    static WORKERS: [Mutex<Option<Worker>>; 2] = [Mutex::new(None), Mutex::new(None)];

    pub fn register(
        cfg: &HotkeyConfig,
        on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        register_in(Slot::Assistant, cfg, on_press)
    }

    pub fn unregister() {
        unregister_in(Slot::Assistant);
    }

    pub fn register_in(
        slot: Slot,
        cfg: &HotkeyConfig,
        on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        unregister_in(slot);
        let toggle_arg = slot.toggle_arg();
        let keysym = x11keys::keysym_for_vk(cfg.key)
            .ok_or("Essa tecla não é suportada como atalho no Linux. Escolha outra.")?;
        let mask = x11keys::modifier_mask(cfg);
        let mut fds = [0 as c_int; 2];
        // SAFETY: `fds` tem espaço para os dois descritores.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err("Falha ao preparar o atalho.".into());
        }
        let (read_fd, write_fd) = (fds[0], fds[1]);
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let spawned = std::thread::Builder::new()
            .name(slot.thread_name().into())
            .spawn(move || {
                run(keysym, mask, read_fd, toggle_arg, &tx, on_press);
                // SAFETY: ponta de leitura, usada só por esta thread.
                unsafe {
                    libc::close(read_fd);
                }
            });
        let handle = match spawned {
            Ok(h) => h,
            Err(e) => {
                // SAFETY: descritores recém-criados e ainda não usados.
                unsafe {
                    libc::close(read_fd);
                    libc::close(write_fd);
                }
                return Err(e.to_string());
            }
        };
        let result = rx
            .recv()
            .unwrap_or_else(|_| Err("Falha ao registrar o atalho.".to_owned()));
        let worker = Worker {
            stop_fd: write_fd,
            handle,
        };
        if result.is_err() {
            stop(worker);
        } else {
            *WORKERS[slot.index()]
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(worker);
        }
        result
    }

    fn stop(worker: Worker) {
        // SAFETY: `stop_fd` é a ponta de escrita do pipe, só fechada aqui.
        unsafe {
            let _ = libc::write(worker.stop_fd, [1u8].as_ptr().cast(), 1);
            libc::close(worker.stop_fd);
        }
        let _ = worker.handle.join();
    }

    pub fn unregister_in(slot: Slot) {
        let worker = WORKERS[slot.index()]
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(worker) = worker {
            stop(worker);
        }
    }

    fn unavailable(reason: &str, toggle_arg: &str) -> String {
        if x11::wayland_session() {
            format!(
                "Atalho global indisponível ({reason}). No Wayland, ligue um atalho do sistema ao comando `pulse-windows {toggle_arg}`."
            )
        } else {
            format!("Atalho global indisponível: {reason}")
        }
    }

    fn run(
        keysym: c_ulong,
        mask: u32,
        read_fd: c_int,
        toggle_arg: &str,
        tx: &std::sync::mpsc::Sender<Result<(), String>>,
        on_press: impl Fn(),
    ) {
        let ready = |r: Result<(), String>| {
            let _ = tx.send(r);
        };
        let conn = match Connection::open() {
            Ok(c) => c,
            Err(e) => return ready(Err(unavailable(&e, toggle_arg))),
        };
        let (x, display, root) = (&conn.x, conn.display, conn.root());
        // SAFETY: tudo abaixo usa só a conexão `display`, exclusiva desta
        // thread e fechada pelo `Drop` de `conn`.
        unsafe {
            let keycode = c_int::from((x.XKeysymToKeycode)(display, keysym));
            if keycode == 0 {
                return ready(Err(
                    "Essa tecla não existe no layout de teclado atual.".into()
                ));
            }
            let ((), error) = x11::trapped(x, display, || {
                for variant in x11keys::grab_variants(mask) {
                    (x.XGrabKey)(
                        display,
                        keycode,
                        variant,
                        root,
                        xlib::False,
                        xlib::GrabModeAsync,
                        xlib::GrabModeAsync,
                    );
                }
            });
            let ungrab = || {
                let _ = x11::trapped(x, display, || {
                    for variant in x11keys::grab_variants(mask) {
                        (x.XUngrabKey)(display, keycode, variant, root);
                    }
                });
            };
            if let Some(code) = error {
                ungrab();
                return ready(Err(if code == xlib::BadAccess {
                    "Esse atalho já está em uso por outro programa. Escolha outro.".into()
                } else {
                    unavailable(&format!("erro X11 {code}"), toggle_arg)
                }));
            }
            // Segurar a tecla não repete o disparo (equivale ao MOD_NOREPEAT):
            // com a repetição "detectável" o X manda só KeyPress repetidos.
            let mut supported: c_int = 0;
            (x.XkbSetDetectableAutoRepeat)(display, xlib::True, &mut supported);
            ready(Ok(()));

            let x_fd = (x.XConnectionNumber)(display);
            let mut down = false;
            loop {
                while (x.XPending)(display) > 0 {
                    let mut event: xlib::XEvent = std::mem::zeroed();
                    (x.XNextEvent)(display, &mut event);
                    let kind = event.get_type();
                    if kind != xlib::KeyPress && kind != xlib::KeyRelease {
                        continue;
                    }
                    let key = event.key;
                    if key.keycode as c_int != keycode {
                        continue;
                    }
                    if kind == xlib::KeyRelease {
                        down = false;
                    } else if x11keys::state_matches(key.state, mask) && !down {
                        down = true;
                        on_press();
                    }
                }
                let mut fds = [
                    libc::pollfd {
                        fd: x_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: read_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                if libc::poll(fds.as_mut_ptr(), 2, -1) < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                if fds[1].revents != 0 {
                    break;
                }
                if fds[0].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                    // Servidor X fechou a conexão (sessão encerrando).
                    return;
                }
            }
            ungrab();
        }
    }
}

/// Lógica pura do atalho no X11: tecla virtual do Windows → keysym e
/// modificadores → máscara de estado do X.
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod x11keys {
    use super::HotkeyConfig;

    // Valores de <X11/X.h> e <X11/keysymdef.h>.
    pub const SHIFT_MASK: u32 = 1 << 0;
    pub const LOCK_MASK: u32 = 1 << 1;
    pub const CONTROL_MASK: u32 = 1 << 2;
    /// Alt.
    pub const MOD1_MASK: u32 = 1 << 3;
    /// Num Lock na configuração padrão do X.
    pub const MOD2_MASK: u32 = 1 << 4;
    /// Super/Win.
    pub const MOD4_MASK: u32 = 1 << 6;
    const RELEVANT: u32 = SHIFT_MASK | CONTROL_MASK | MOD1_MASK | MOD4_MASK;

    const XK_SPACE: u64 = 0x0020;
    const XK_RETURN: u64 = 0xff0d;
    const XK_F1: u64 = 0xffbe;

    /// Tecla virtual do Windows (o formato salvo no `HotkeyConfig`) → keysym.
    pub fn keysym_for_vk(vk: u32) -> Option<std::os::raw::c_ulong> {
        let sym = match vk {
            0x20 => XK_SPACE,
            0x0D => XK_RETURN,
            // F1..F24: os keysyms XK_F1..XK_F35 são consecutivos.
            0x70..=0x87 => XK_F1 + u64::from(vk - 0x70),
            // Dígitos: keysym = ASCII.
            0x30..=0x39 => u64::from(vk),
            // Letras: o keysym canônico é o minúsculo (XK_a = 0x61).
            0x41..=0x5A => u64::from(vk) + 0x20,
            _ => return None,
        };
        Some(sym as std::os::raw::c_ulong)
    }

    pub fn modifier_mask(cfg: &HotkeyConfig) -> u32 {
        let mut mask = 0;
        if cfg.ctrl {
            mask |= CONTROL_MASK;
        }
        if cfg.alt {
            mask |= MOD1_MASK;
        }
        if cfg.shift {
            mask |= SHIFT_MASK;
        }
        if cfg.win {
            mask |= MOD4_MASK;
        }
        mask
    }

    /// O X compara a máscara exata: sem estas variantes, Caps Lock ou Num
    /// Lock ligados impediriam o atalho de disparar.
    pub fn grab_variants(mask: u32) -> [u32; 4] {
        [
            mask,
            mask | LOCK_MASK,
            mask | MOD2_MASK,
            mask | LOCK_MASK | MOD2_MASK,
        ]
    }

    /// Estado do evento corresponde ao atalho (ignorando as travas).
    pub fn state_matches(state: u32, mask: u32) -> bool {
        state & RELEVANT == mask
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn maps_virtual_keys_to_keysyms() {
            assert_eq!(keysym_for_vk(0x20), Some(0x20));
            assert_eq!(keysym_for_vk(0x0D), Some(0xff0d));
            assert_eq!(keysym_for_vk(0x41), Some(0x61)); // A → XK_a
            assert_eq!(keysym_for_vk(0x5A), Some(0x7a)); // Z → XK_z
            assert_eq!(keysym_for_vk(0x30), Some(0x30)); // 0 → XK_0
            assert_eq!(keysym_for_vk(0x70), Some(0xffbe)); // F1
            assert_eq!(keysym_for_vk(0x7B), Some(0xffc9)); // F12
            assert_eq!(keysym_for_vk(0x87), Some(0xffd5)); // F24
            assert_eq!(keysym_for_vk(0x10), None); // Shift sozinho
            assert_eq!(keysym_for_vk(0x2E), None);
        }

        #[test]
        fn builds_modifier_mask() {
            assert_eq!(
                modifier_mask(&HotkeyConfig::default()),
                CONTROL_MASK | MOD1_MASK
            );
            let all = HotkeyConfig {
                ctrl: true,
                alt: true,
                shift: true,
                win: true,
                key: 0x20,
            };
            assert_eq!(
                modifier_mask(&all),
                CONTROL_MASK | MOD1_MASK | SHIFT_MASK | MOD4_MASK
            );
            let none = HotkeyConfig {
                ctrl: false,
                alt: false,
                shift: false,
                win: false,
                key: 0x7B,
            };
            assert_eq!(modifier_mask(&none), 0);
        }

        #[test]
        fn grabs_ignore_caps_and_num_lock() {
            let mask = CONTROL_MASK | MOD1_MASK;
            let variants = grab_variants(mask);
            assert_eq!(variants[0], mask);
            assert!(variants.contains(&(mask | LOCK_MASK)));
            assert!(variants.contains(&(mask | MOD2_MASK)));
            assert!(variants.contains(&(mask | LOCK_MASK | MOD2_MASK)));
        }

        #[test]
        fn state_match_ignores_locks_but_not_extra_modifiers() {
            let mask = CONTROL_MASK | MOD1_MASK;
            assert!(state_matches(mask, mask));
            assert!(state_matches(mask | LOCK_MASK | MOD2_MASK, mask));
            assert!(!state_matches(mask | SHIFT_MASK, mask));
            assert!(!state_matches(CONTROL_MASK, mask));
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::HotkeyConfig;

    pub fn register(
        _cfg: &HotkeyConfig,
        _on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        Err("Atalho global do assistente disponível apenas no Windows e no Linux (X11).".into())
    }

    pub fn unregister() {}
}

pub use imp::{register, unregister};
/// Linux: atalhos nomeados independentes (assistente × Pulse Runner).
#[cfg(target_os = "linux")]
pub use imp::{register_in, unregister_in, Slot};

/// Argumento de linha de comando que alterna o assistente na instância já
/// aberta (para ligar a um atalho do sistema quando o global não funciona).
pub const TOGGLE_ARG: &str = "--assistant-toggle";

/// Idem para o Pulse Runner (`--launcher-toggle`).
pub const RUNNER_TOGGLE_ARG: &str = "--launcher-toggle";

/// Aviso para a interface quando o atalho global pode não disparar.
pub fn platform_note() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if super::x11::wayland_session() {
            return Some(format!(
                "Sessão Wayland: o atalho global depende do compositor e pode não disparar. \
                 Para garantir, crie um atalho do sistema (no KDE: Configurações do Sistema → \
                 Atalhos → Novo → Comando) que execute `pulse-windows {TOGGLE_ARG}`."
            ));
        }
    }
    None
}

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
        parts.push(
            if cfg!(target_os = "linux") {
                "Super"
            } else {
                "Win"
            }
            .into(),
        );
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
