//! Atalho global do assistente via `RegisterHotKey` (Windows) ou `XGrabKey`
//! (Linux/X11).
//!
//! No Windows, `RegisterHotKey` é sempre o caminho preferencial (não usa hook
//! de baixo nível e convive com anti-cheat). Para atalhos com `Win` reservados
//! pelo shell/IME (ex.: `Ctrl + Win + Espaço`, `ERROR_HOTKEY_ALREADY_REGISTERED`),
//! o fallback roda no processo auxiliar isolado `--hotkey-hook` com
//! `WH_KEYBOARD_LL` (nunca no processo principal `pulse-windows.exe`) e envia a
//! tecla máscara unassigned `0xE8` ao consumir o acorde, impedindo que o
//! `Win-up` seguinte abra o Menu Iniciar independentemente da ordem na cadeia
//! LL em relação ao `--win-key-hook` do Pulse Runner.

use super::config::HotkeyConfig;

/// Atalhos globais independentes: ligar/desligar um nunca mexe nos outros.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Assistant,
    Runner,
    Dictation,
    Meeting,
}

impl Slot {
    fn index(self) -> usize {
        self as usize
    }

    fn thread_name(self) -> &'static str {
        match self {
            Slot::Assistant => "pulse-assistant-hotkey",
            Slot::Runner => "pulse-runner-hotkey",
            Slot::Dictation => "pulse-dictation-hotkey",
            Slot::Meeting => "pulse-meeting-hotkey",
        }
    }

    #[cfg(target_os = "linux")]
    fn toggle_arg(self) -> &'static str {
        match self {
            Slot::Assistant => TOGGLE_ARG,
            Slot::Runner => RUNNER_TOGGLE_ARG,
            Slot::Dictation => DICTATION_TOGGLE_ARG,
            Slot::Meeting => MEETING_TOGGLE_ARG,
        }
    }
}

#[cfg(any(windows, test))]
const MOD_BIT_CTRL: u32 = 1;
#[cfg(any(windows, test))]
const MOD_BIT_ALT: u32 = 2;
#[cfg(any(windows, test))]
const MOD_BIT_SHIFT: u32 = 4;
#[cfg(any(windows, test))]
const MOD_BIT_WIN: u32 = 8;

#[cfg(any(windows, test))]
fn mod_bits(cfg: &HotkeyConfig) -> u32 {
    let mut bits = 0u32;
    if cfg.ctrl {
        bits |= MOD_BIT_CTRL;
    }
    if cfg.alt {
        bits |= MOD_BIT_ALT;
    }
    if cfg.shift {
        bits |= MOD_BIT_SHIFT;
    }
    if cfg.win {
        bits |= MOD_BIT_WIN;
    }
    bits
}

/// Decisão pura do hook auxiliar `--hotkey-hook` para um evento de teclado.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HookDecision {
    /// Dispara o atalho no processo principal do Pulse.
    trigger: bool,
    /// Envia a tecla máscara unassigned `0xE8` (down + up) para evitar que o
    /// `Win-up` seguinte abra o Menu Iniciar — funciona em qualquer ordem entre
    /// `--win-key-hook` e `--hotkey-hook` (e também com o Runner desligado).
    mask_win_menu: bool,
    /// Consome o evento (`LRESULT(1)`) para impedir o IME/app de receber a tecla.
    swallow: bool,
}

#[cfg(any(windows, test))]
impl HookDecision {
    const PASS: Self = Self {
        trigger: false,
        mask_win_menu: false,
        swallow: false,
    };
}

#[cfg(any(windows, test))]
fn decide_helper_key(
    target_vk: u32,
    target_mods: u32,
    vk: u32,
    is_down: bool,
    is_up: bool,
    current_mods: u32,
    was_down: &mut bool,
) -> HookDecision {
    if !(is_down || is_up) || vk != target_vk {
        return HookDecision::PASS;
    }
    if is_up {
        *was_down = false;
        return HookDecision::PASS;
    }
    if current_mods == target_mods {
        let first_press = !*was_down;
        *was_down = true;
        return HookDecision {
            trigger: first_press,
            mask_win_menu: first_press && (target_mods & MOD_BIT_WIN) != 0,
            swallow: true,
        };
    }
    HookDecision::PASS
}

#[cfg(windows)]
mod imp {
    use super::{
        decide_helper_key, mod_bits, HotkeyConfig, Slot, MOD_BIT_ALT, MOD_BIT_CTRL, MOD_BIT_SHIFT,
        MOD_BIT_WIN,
    };
    use std::mem::size_of;
    use std::os::windows::process::CommandExt;
    use std::process::Child;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Mutex;
    use windows::Win32::Foundation::{CloseHandle, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, GetCurrentThreadId, OpenProcess, WaitForSingleObject, INFINITE,
        PROCESS_SYNCHRONIZE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT,
        INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT, MOD_WIN, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WM_APP, WM_HOTKEY,
        WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    const HOTKEY_ID_BASE: i32 = 0x5055; // "PU"
    const WM_QUIT_HOTKEY: u32 = WM_APP + 0x51;
    const WM_HOOK_TRIGGER: u32 = WM_APP + 0x52;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    /// Virtual-key unassigned na tabela Win32 (padrão `#MenuMaskKey` do AutoHotkey):
    /// sinaliza ao shell que houve tecla entre `Win-down` e `Win-up` sem gerar
    /// caractere, atalho nem troca de IME.
    const VK_MENU_MASK: u16 = 0xE8;

    /// Processo auxiliar isolado para o fallback `WH_KEYBOARD_LL`.
    ///
    /// REGRA CRÍTICA (ver `launcher/win_key.rs`): nunca instalar `WH_KEYBOARD_LL`
    /// dentro do processo principal `pulse-windows.exe` (que hospeda WebView2 e o
    /// Pulse Runner), pois faz o Menu Iniciar do Windows abrir junto com o Runner.
    pub const HOOK_HOST_ARG: &str = "--hotkey-hook";

    struct SlotHandle {
        tid: u32,
        helper: Option<Child>,
    }

    static THREADS: [Mutex<Option<SlotHandle>>; 4] = [
        Mutex::new(None),
        Mutex::new(None),
        Mutex::new(None),
        Mutex::new(None),
    ];

    // Estado usado exclusivamente dentro do processo auxiliar `--hotkey-hook`.
    static HELPER_DISPATCH_TID: AtomicU32 = AtomicU32::new(0);
    static HELPER_VK: AtomicU32 = AtomicU32::new(0);
    static HELPER_MODS: AtomicU32 = AtomicU32::new(0);
    static HELPER_DOWN: AtomicBool = AtomicBool::new(false);

    unsafe fn current_mod_bits() -> u32 {
        let down = |vk: u16| (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0;
        let mut bits = 0u32;
        if down(VK_CONTROL.0) {
            bits |= MOD_BIT_CTRL;
        }
        if down(VK_MENU.0) {
            bits |= MOD_BIT_ALT;
        }
        if down(VK_SHIFT.0) {
            bits |= MOD_BIT_SHIFT;
        }
        if down(VK_LWIN.0) || down(VK_RWIN.0) {
            bits |= MOD_BIT_WIN;
        }
        bits
    }

    unsafe fn send_win_menu_mask() {
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(VK_MENU_MASK),
                    ..Default::default()
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(VK_MENU_MASK),
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        };
        let _ = SendInput(&[down, up], size_of::<INPUT>() as i32);
    }

    unsafe extern "system" fn helper_keyboard_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && lparam.0 != 0 {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            // Não filtramos `LLKHF_INJECTED`: quando o `--win-key-hook` do Pulse
            // Runner intercepta um acorde com `Win` (ex.: `Ctrl+Win+Espaço`), ele
            // reinjeta `Win + tecla` via `SendInput` com `LLKHF_INJECTED`.
            let msg = wparam.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let target_vk = HELPER_VK.load(Ordering::Relaxed);
            if (is_down || is_up) && kb.vkCode == target_vk {
                let mut was_down = HELPER_DOWN.load(Ordering::Acquire);
                let current_mods = if is_down { current_mod_bits() } else { 0 };
                let decision = decide_helper_key(
                    target_vk,
                    HELPER_MODS.load(Ordering::Relaxed),
                    kb.vkCode,
                    is_down,
                    is_up,
                    current_mods,
                    &mut was_down,
                );
                HELPER_DOWN.store(was_down, Ordering::Release);
                if decision.trigger {
                    let tid = HELPER_DISPATCH_TID.load(Ordering::Relaxed);
                    if tid != 0 {
                        let _ = PostThreadMessageW(tid, WM_HOOK_TRIGGER, WPARAM(0), LPARAM(0));
                    }
                }
                if decision.mask_win_menu {
                    send_win_menu_mask();
                }
                if decision.swallow {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }

    /// Executa o modo auxiliar `--hotkey-hook <dispatch_tid> <parent_pid> <vk> <mods>`.
    /// Retorna `true` se o argumento foi tratado (o processo deve encerrar).
    pub fn run_hook_host_if_requested() -> bool {
        let args: Vec<String> = std::env::args().collect();
        let Some(pos) = args.iter().position(|a| a == HOOK_HOST_ARG) else {
            return false;
        };
        let dispatch_tid: u32 = args.get(pos + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let parent_pid: u32 = args.get(pos + 2).and_then(|s| s.parse().ok()).unwrap_or(0);
        let vk: u32 = args.get(pos + 3).and_then(|s| s.parse().ok()).unwrap_or(0);
        let mods: u32 = args.get(pos + 4).and_then(|s| s.parse().ok()).unwrap_or(0);
        if dispatch_tid == 0 || parent_pid == 0 || vk == 0 {
            return true;
        }
        HELPER_DISPATCH_TID.store(dispatch_tid, Ordering::Relaxed);
        HELPER_VK.store(vk, Ordering::Relaxed);
        HELPER_MODS.store(mods, Ordering::Relaxed);
        HELPER_DOWN.store(false, Ordering::Relaxed);

        unsafe {
            let my_tid = GetCurrentThreadId();
            let mut msg = MSG::default();
            // Garante que a fila de mensagens exista antes da thread sentinela.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);

            // Sai automaticamente assim que o processo pai do Pulse encerrar.
            let _ = std::thread::Builder::new()
                .name("pulse-hotkey-parent-watch".into())
                .spawn(move || {
                    if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) {
                        let _ = WaitForSingleObject(handle, INFINITE);
                        let _ = CloseHandle(handle);
                    }
                    let _ = PostThreadMessageW(my_tid, WM_QUIT, WPARAM(0), LPARAM(0));
                });

            let hmod = GetModuleHandleW(None).ok();
            let Ok(hook) = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(helper_keyboard_proc),
                hmod.map(Into::into),
                0,
            ) else {
                return true;
            };
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
            let _ = UnhookWindowsHookEx(hook);
        }
        true
    }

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
        let bits = mod_bits(cfg);
        let allow_ll_fallback = cfg.win;
        let slot_idx = slot.index();
        let hotkey_id = HOTKEY_ID_BASE + slot_idx as i32;
        let (tx, rx) = std::sync::mpsc::channel::<Result<(u32, bool), String>>();
        std::thread::Builder::new()
            .name(slot.thread_name().into())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let registered_native = RegisterHotKey(None, hotkey_id, mods, vk).is_ok();
                if !registered_native && !allow_ll_fallback {
                    let _ = tx.send(Err(
                        "Esse atalho já está em uso por outro programa. Escolha outro.".into(),
                    ));
                    return;
                }
                let _ = tx.send(Ok((tid, registered_native)));
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if (msg.message == WM_HOTKEY && msg.wParam.0 as i32 == hotkey_id)
                        || msg.message == WM_HOOK_TRIGGER
                    {
                        on_press();
                    } else if msg.message == WM_QUIT_HOTKEY {
                        break;
                    }
                }
                if registered_native {
                    let _ = UnregisterHotKey(None, hotkey_id);
                }
            })
            .map_err(|e| e.to_string())?;
        let (tid, registered_native) = rx
            .recv()
            .map_err(|_| "Falha ao registrar o atalho.".to_owned())??;
        let helper = if registered_native {
            None
        } else {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let pid = unsafe { GetCurrentProcessId() };
            let child = std::process::Command::new(exe)
                .args([
                    HOOK_HOST_ARG,
                    &tid.to_string(),
                    &pid.to_string(),
                    &vk.to_string(),
                    &bits.to_string(),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Falha ao iniciar auxiliar de atalho: {e}"))?;
            Some(child)
        };
        *THREADS[slot_idx].lock().unwrap_or_else(|e| e.into_inner()) =
            Some(SlotHandle { tid, helper });
        Ok(())
    }

    pub fn unregister_in(slot: Slot) {
        if let Some(mut handle) = THREADS[slot.index()]
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            if let Some(mut child) = handle.helper.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            unsafe {
                let _ = PostThreadMessageW(handle.tid, WM_QUIT_HOTKEY, WPARAM(0), LPARAM(0));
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
    use super::{x11keys, HotkeyConfig, Slot};
    use std::os::raw::{c_int, c_ulong};
    use std::sync::Mutex;
    use std::thread::JoinHandle;
    use x11_dl::xlib;

    struct Worker {
        /// Ponta de escrita do pipe que acorda a thread para encerrar.
        stop_fd: c_int,
        handle: JoinHandle<()>,
    }

    static WORKERS: [Mutex<Option<Worker>>; 4] = [
        Mutex::new(None),
        Mutex::new(None),
        Mutex::new(None),
        Mutex::new(None),
    ];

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
    use super::{HotkeyConfig, Slot};

    pub fn register(
        _cfg: &HotkeyConfig,
        _on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        Err("Atalho global do assistente disponível apenas no Windows e no Linux (X11).".into())
    }

    pub fn unregister() {}

    pub fn register_in(
        _slot: Slot,
        _cfg: &HotkeyConfig,
        _on_press: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        Err("Atalho global disponível apenas no Windows e no Linux (X11).".into())
    }

    pub fn unregister_in(_slot: Slot) {}
}

pub use imp::{register, register_in, unregister, unregister_in};

/// Executa o processo auxiliar `--hotkey-hook` no Windows; no-op em outros SOs.
pub fn run_hook_host_if_requested() -> bool {
    #[cfg(windows)]
    {
        imp::run_hook_host_if_requested()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Argumento de linha de comando que alterna o assistente na instância já
/// aberta (para ligar a um atalho do sistema quando o global não funciona).
pub const TOGGLE_ARG: &str = "--assistant-toggle";

/// Idem para o Pulse Runner (`--launcher-toggle`).
pub const RUNNER_TOGGLE_ARG: &str = "--launcher-toggle";

/// Idem para o Ditado (`--dictation-toggle`).
pub const DICTATION_TOGGLE_ARG: &str = "--dictation-toggle";
pub const MEETING_TOGGLE_ARG: &str = "--meeting-toggle";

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

    #[test]
    fn helper_triggers_and_masks_win_menu_on_first_press() {
        let ctrl_win = MOD_BIT_CTRL | MOD_BIT_WIN;
        let mut was_down = false;
        let first = decide_helper_key(0x20, ctrl_win, 0x20, true, false, ctrl_win, &mut was_down);
        assert_eq!(
            first,
            HookDecision {
                trigger: true,
                mask_win_menu: true,
                swallow: true,
            }
        );
        assert!(was_down);

        // Auto-repeat engole a tecla, mas não re-dispara nem reenvia máscara.
        let repeat = decide_helper_key(0x20, ctrl_win, 0x20, true, false, ctrl_win, &mut was_down);
        assert_eq!(
            repeat,
            HookDecision {
                trigger: false,
                mask_win_menu: false,
                swallow: true,
            }
        );

        // Key-up libera para o próximo disparo sem engolir.
        let up = decide_helper_key(0x20, ctrl_win, 0x20, false, true, ctrl_win, &mut was_down);
        assert_eq!(up, HookDecision::PASS);
        assert!(!was_down);
    }

    #[test]
    fn helper_passes_unmatched_keys_and_skips_mask_without_win() {
        let ctrl_alt = MOD_BIT_CTRL | MOD_BIT_ALT;
        let mut was_down = false;

        // Tecla diferente (inclusive a própria máscara 0xE8) passa intacta.
        assert_eq!(
            decide_helper_key(0x20, ctrl_alt, 0xE8, true, false, ctrl_alt, &mut was_down),
            HookDecision::PASS
        );
        // Modificadores diferentes passam intactos.
        assert_eq!(
            decide_helper_key(
                0x20,
                ctrl_alt,
                0x20,
                true,
                false,
                MOD_BIT_CTRL,
                &mut was_down
            ),
            HookDecision::PASS
        );
        // Atalho sem Win dispara e engole, sem enviar máscara 0xE8.
        assert_eq!(
            decide_helper_key(0x20, ctrl_alt, 0x20, true, false, ctrl_alt, &mut was_down),
            HookDecision {
                trigger: true,
                mask_win_menu: false,
                swallow: true,
            }
        );
    }
}
