#[cfg(windows)]
pub mod windows {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    type Handle = *mut std::ffi::c_void;
    type Hwnd = *mut std::ffi::c_void;
    type Bool = i32;
    type Dword = u32;
    type Lpcwstr = *const u16;
    type FocusHandler = Box<dyn Fn() + Send + Sync>;

    const ERROR_ALREADY_EXISTS: Dword = 183;
    const SW_RESTORE: i32 = 9;
    const EVENT_MODIFY_STATE: Dword = 0x0002;
    const SDDL_REVISION_1: Dword = 1;
    const INFINITE: Dword = 0xFFFF_FFFF;
    const WAIT_OBJECT_0: Dword = 0;

    static FOCUS_HANDLER: OnceLock<FocusHandler> = OnceLock::new();
    static PENDING_FOCUS: AtomicBool = AtomicBool::new(false);

    #[repr(C)]
    struct SecurityAttributes {
        n_length: Dword,
        lp_security_descriptor: *mut std::ffi::c_void,
        b_inherit_handle: Bool,
    }

    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *mut std::ffi::c_void,
            b_initial_owner: Bool,
            lp_name: Lpcwstr,
        ) -> Handle;
        fn CreateEventW(
            lp_event_attributes: *const SecurityAttributes,
            b_manual_reset: Bool,
            b_initial_state: Bool,
            lp_name: Lpcwstr,
        ) -> Handle;
        fn OpenEventW(dw_desired_access: Dword, b_inherit_handle: Bool, lp_name: Lpcwstr)
            -> Handle;
        fn SetEvent(h_event: Handle) -> Bool;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: Dword) -> Dword;
        fn GetLastError() -> Dword;
        fn CloseHandle(h_object: Handle) -> Bool;
        fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        fn FindWindowW(lp_class_name: Lpcwstr, lp_window_name: Lpcwstr) -> Hwnd;
        fn ShowWindow(h_wnd: Hwnd, n_cmd_show: i32) -> Bool;
        fn SetForegroundWindow(h_wnd: Hwnd) -> Bool;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_security_descriptor: Lpcwstr,
            string_sd_revision: Dword,
            security_descriptor: *mut *mut std::ffi::c_void,
            security_descriptor_size: *mut Dword,
        ) -> Bool;
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn show_event_name(mutex_name: &str) -> String {
        format!("{mutex_name}_ShowMain")
    }

    fn request_focus() {
        match FOCUS_HANDLER.get() {
            Some(handler) => handler(),
            None => PENDING_FOCUS.store(true, Ordering::SeqCst),
        }
    }

    /// Registra a ação de "trazer o Pulse para a frente" no processo dono.
    /// Funciona mesmo quando o Pulse roda elevado (Admin) e a 2ª instância
    /// foi aberta sem elevação (atravessa UIPI via Named Event).
    pub fn set_focus_handler(handler: impl Fn() + Send + Sync + 'static) {
        if FOCUS_HANDLER.set(Box::new(handler)).is_ok()
            && PENDING_FOCUS.swap(false, Ordering::SeqCst)
        {
            request_focus();
        }
    }

    fn create_cross_uipi_event(event_name: &str) -> Handle {
        // Permite `EVENT_MODIFY_STATE` (0x0002) e `SYNCHRONIZE` (0x00100000) ao
        // usuário autenticado na sessão e marca Low Mandatory Label para que uma
        // 2ª instância não-elevada (Medium) consiga sinalizar o Pulse elevado (High).
        let sddl = wide("D:(A;;GA;;;OW)(A;;0x00100002;;;AU)S:(ML;;NW;;;LW)");
        let mut sd: *mut std::ffi::c_void = std::ptr::null_mut();
        let name_w = wide(event_name);
        unsafe {
            let ok = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            );
            let sa = if ok != 0 && !sd.is_null() {
                Some(SecurityAttributes {
                    n_length: std::mem::size_of::<SecurityAttributes>() as Dword,
                    lp_security_descriptor: sd,
                    b_inherit_handle: 0,
                })
            } else {
                None
            };
            let sa_ptr = sa
                .as_ref()
                .map(|s| s as *const SecurityAttributes)
                .unwrap_or(std::ptr::null());
            let ev = CreateEventW(sa_ptr, 0, 0, name_w.as_ptr());
            if !sd.is_null() {
                LocalFree(sd);
            }
            ev
        }
    }

    fn start_focus_listener(mutex_name: &str) -> Handle {
        let ev = create_cross_uipi_event(&show_event_name(mutex_name));
        if ev.is_null() {
            return std::ptr::null_mut();
        }
        let raw = ev as usize;
        let _ = std::thread::Builder::new()
            .name("pulse-single-instance-win".into())
            .spawn(move || {
                let handle = raw as Handle;
                loop {
                    let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
                    if wait != WAIT_OBJECT_0 {
                        break;
                    }
                    request_focus();
                }
            });
        ev
    }

    fn signal_existing(mutex_name: &str) {
        let name_w = wide(&show_event_name(mutex_name));
        unsafe {
            let ev = OpenEventW(EVENT_MODIFY_STATE, 0, name_w.as_ptr());
            if !ev.is_null() {
                let signaled = SetEvent(ev) != 0;
                CloseHandle(ev);
                if signaled {
                    return;
                }
            }
            // Fallback para instâncias antigas sem o Named Event.
            let title = wide("Pulse");
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AcquireError {
        CreationFailed,
        AlreadyRunning,
    }

    pub struct InstanceGuard {
        handle: Handle,
        show_event: Handle,
    }

    impl InstanceGuard {
        pub fn acquire(name: &str) -> Result<Self, AcquireError> {
            let wide_name = wide(name);
            let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 1, wide_name.as_ptr()) };
            if handle.is_null() {
                return Err(AcquireError::CreationFailed);
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                signal_existing(name);
                unsafe {
                    CloseHandle(handle);
                }
                return Err(AcquireError::AlreadyRunning);
            }
            let show_event = start_focus_listener(name);
            Ok(Self { handle, show_event })
        }

        /// Usado pela cópia elevada do Pulse: a instância anterior ainda está
        /// encerrando, então espera o mutex ser liberado em vez de focá-la e sair.
        /// Esgotado o prazo, cai no comportamento normal de `acquire`.
        pub fn acquire_after_relaunch(
            name: &str,
            timeout: std::time::Duration,
        ) -> Result<Self, AcquireError> {
            let wide_name = wide(name);
            let started = std::time::Instant::now();
            while started.elapsed() < timeout {
                let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 1, wide_name.as_ptr()) };
                if handle.is_null() {
                    return Err(AcquireError::CreationFailed);
                }
                if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
                    let show_event = start_focus_listener(name);
                    return Ok(Self { handle, show_event });
                }
                unsafe {
                    CloseHandle(handle);
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Self::acquire(name)
        }
    }

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            if !self.show_event.is_null() {
                unsafe {
                    CloseHandle(self.show_event);
                }
            }
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

/// Instância única no Linux/macOS.
///
/// - Trava: `flock` exclusivo em `<runtime>/<nome>.lock` (`$XDG_RUNTIME_DIR` no
///   Linux; sem ele, a pasta de dados do Pulse). O kernel solta a trava quando o
///   processo morre, então não há trava órfã depois de um crash.
/// - Foco: a instância dona escuta um socket Unix (`<nome>.sock`); a segunda
///   instância envia `focus` e sai, e a dona mostra a janela principal pelo
///   handler registrado em [`set_focus_handler`] (o tray registra no setup).
#[cfg(unix)]
pub mod unix {
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    type FocusHandler = Box<dyn Fn() + Send + Sync>;

    static FOCUS_HANDLER: OnceLock<FocusHandler> = OnceLock::new();
    /// Pedido de foco que chegou antes de a janela existir.
    static PENDING_FOCUS: AtomicBool = AtomicBool::new(false);
    /// Alternar o Pulse Assistente (`--assistant-toggle`, ligado a um atalho
    /// do sistema quando o atalho global não funciona, ex.: Wayland).
    static ASSISTANT_HANDLER: OnceLock<FocusHandler> = OnceLock::new();
    /// Alternar o Pulse Runner (`--launcher-toggle`), mesmo molde do assistente.
    static LAUNCHER_HANDLER: OnceLock<FocusHandler> = OnceLock::new();
    /// Alternar o Ditado (`--dictation-toggle`), mesmo molde do assistente.
    static DICTATION_HANDLER: OnceLock<FocusHandler> = OnceLock::new();
    const FOCUS_MESSAGE: &[u8] = b"focus\n";
    const ASSISTANT_MESSAGE: &[u8] = b"assistant\n";
    const LAUNCHER_MESSAGE: &[u8] = b"launcher\n";
    const DICTATION_MESSAGE: &[u8] = b"dictation\n";

    /// Mensagem que a segunda instância manda para a dona.
    pub fn message_for_args<S: AsRef<str>>(args: &[S]) -> &'static [u8] {
        if args
            .iter()
            .any(|a| a.as_ref() == crate::assistant::hotkey::TOGGLE_ARG)
        {
            ASSISTANT_MESSAGE
        } else if args
            .iter()
            .any(|a| a.as_ref() == crate::assistant::hotkey::RUNNER_TOGGLE_ARG)
        {
            LAUNCHER_MESSAGE
        } else if args
            .iter()
            .any(|a| a.as_ref() == crate::assistant::hotkey::DICTATION_TOGGLE_ARG)
        {
            DICTATION_MESSAGE
        } else {
            FOCUS_MESSAGE
        }
    }

    /// Registra a ação de alternar o assistente (pedido sem dono é ignorado:
    /// o assistente ainda não subiu).
    pub fn set_assistant_handler(handler: impl Fn() + Send + Sync + 'static) {
        let _ = ASSISTANT_HANDLER.set(Box::new(handler));
    }

    /// Registra a ação de alternar o Pulse Runner (pedido sem dono é ignorado).
    pub fn set_launcher_handler(handler: impl Fn() + Send + Sync + 'static) {
        let _ = LAUNCHER_HANDLER.set(Box::new(handler));
    }

    /// Registra a ação de alternar o Ditado (pedido sem dono é ignorado).
    pub fn set_dictation_handler(handler: impl Fn() + Send + Sync + 'static) {
        let _ = DICTATION_HANDLER.set(Box::new(handler));
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AcquireError {
        CreationFailed,
        AlreadyRunning,
    }

    pub struct InstanceGuard {
        socket_path: Option<PathBuf>,
        // Mantém o descritor (e com ele o `flock`) vivo até o fim do processo.
        _lock: File,
    }

    fn sanitize(name: &str) -> String {
        let clean: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if clean.is_empty() {
            "pulse".to_owned()
        } else {
            clean
        }
    }

    fn base_dir() -> PathBuf {
        dirs::runtime_dir().unwrap_or_else(crate::storage::paths::pulse_local_dir)
    }

    pub(super) fn paths(name: &str) -> (PathBuf, PathBuf) {
        let base = base_dir();
        let name = sanitize(name);
        (
            base.join(format!("{name}.lock")),
            base.join(format!("{name}.sock")),
        )
    }

    fn open_lock(path: &PathBuf) -> Result<File, AcquireError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|_| AcquireError::CreationFailed)?;
        }
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)
            .map_err(|_| AcquireError::CreationFailed)
    }

    /// `Ok(true)` = trava obtida; `Ok(false)` = outra instância é dona.
    fn try_lock(file: &File) -> Result<bool, AcquireError> {
        // SAFETY: descritor válido enquanto `file` vive; flock não toca memória.
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == 0 {
            return Ok(true);
        }
        match std::io::Error::last_os_error().raw_os_error() {
            Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN => Ok(false),
            _ => Err(AcquireError::CreationFailed),
        }
    }

    fn request_focus() {
        match FOCUS_HANDLER.get() {
            Some(handler) => handler(),
            None => PENDING_FOCUS.store(true, Ordering::SeqCst),
        }
    }

    /// Registra a ação de "trazer o Pulse para a frente". Se uma segunda
    /// instância pediu foco antes do registro, a ação roda na hora.
    pub fn set_focus_handler(handler: impl Fn() + Send + Sync + 'static) {
        if FOCUS_HANDLER.set(Box::new(handler)).is_ok()
            && PENDING_FOCUS.swap(false, Ordering::SeqCst)
        {
            request_focus();
        }
    }

    fn notify_existing(socket_path: &PathBuf) {
        if let Ok(mut stream) = UnixStream::connect(socket_path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let args: Vec<String> = std::env::args().collect();
            let _ = stream.write_all(message_for_args(&args));
        }
    }

    fn start_listener(socket_path: &PathBuf) -> Option<PathBuf> {
        // Quem tem a trava é o único dono legítimo: socket existente é resto de crash.
        let _ = fs::remove_file(socket_path);
        let listener = UnixListener::bind(socket_path).ok()?;
        let spawned = std::thread::Builder::new()
            .name("pulse-single-instance".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut buffer = [0u8; 16];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    if buffer[..read].starts_with(b"focus") {
                        request_focus();
                    } else if buffer[..read].starts_with(b"assistant") {
                        if let Some(handler) = ASSISTANT_HANDLER.get() {
                            handler();
                        }
                    } else if buffer[..read].starts_with(b"launcher") {
                        if let Some(handler) = LAUNCHER_HANDLER.get() {
                            handler();
                        }
                    } else if buffer[..read].starts_with(b"dictation") {
                        if let Some(handler) = DICTATION_HANDLER.get() {
                            handler();
                        }
                    }
                }
            });
        if spawned.is_err() {
            let _ = fs::remove_file(socket_path);
            return None;
        }
        Some(socket_path.clone())
    }

    impl InstanceGuard {
        fn own(lock: File, socket_path: &PathBuf) -> Self {
            let mut lock = lock;
            let _ = lock.set_len(0);
            let _ = writeln!(lock, "{}", std::process::id());
            Self {
                socket_path: start_listener(socket_path),
                _lock: lock,
            }
        }

        pub fn acquire(name: &str) -> Result<Self, AcquireError> {
            let (lock_path, socket_path) = paths(name);
            let lock = open_lock(&lock_path)?;
            if try_lock(&lock)? {
                Ok(Self::own(lock, &socket_path))
            } else {
                notify_existing(&socket_path);
                Err(AcquireError::AlreadyRunning)
            }
        }

        /// Reinício após auto-atualização: a instância anterior ainda está
        /// encerrando, então espera a trava ser liberada em vez de focá-la e sair.
        /// Esgotado o prazo, cai no comportamento normal de `acquire`.
        pub fn acquire_after_relaunch(name: &str, timeout: Duration) -> Result<Self, AcquireError> {
            let (lock_path, socket_path) = paths(name);
            let lock = open_lock(&lock_path)?;
            let started = Instant::now();
            while started.elapsed() < timeout {
                if try_lock(&lock)? {
                    return Ok(Self::own(lock, &socket_path));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            drop(lock);
            Self::acquire(name)
        }
    }

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            if let Some(path) = self.socket_path.take() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn single_instance_guard_can_be_acquired() {
        use super::windows::InstanceGuard;
        let guard = InstanceGuard::acquire("Local\\Pulse_Test_Instance");
        assert!(guard.is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn assistant_toggle_arg_selects_message() {
        use super::unix::message_for_args;
        assert_eq!(message_for_args(&["pulse-windows"]), b"focus\n");
        assert_eq!(
            message_for_args(&["pulse-windows", "--assistant-toggle"]),
            b"assistant\n"
        );
        assert_eq!(
            message_for_args(&["pulse-windows", "--launcher-toggle"]),
            b"launcher\n"
        );
        assert_eq!(
            message_for_args(&["pulse-windows", "--dictation-toggle"]),
            b"dictation\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_guard_is_exclusive_and_forwards_focus_requests() {
        use super::unix::{set_focus_handler, AcquireError, InstanceGuard};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let name = format!("pulse-test-instance-{}", std::process::id());
        let first = InstanceGuard::acquire(&name).expect("primeira instância deve obter a trava");

        let focused = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&focused);
        set_focus_handler(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });

        // A segunda tentativa (outro descritor, mesmo arquivo) falha e pede foco.
        let second = InstanceGuard::acquire(&name);
        assert_eq!(second.err(), Some(AcquireError::AlreadyRunning));
        let deadline = Instant::now() + Duration::from_secs(3);
        while focused.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            focused.load(Ordering::SeqCst) >= 1,
            "pedido de foco não chegou"
        );

        // Reinício: espera a instância anterior soltar a trava.
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(first);
        });
        let relaunched = InstanceGuard::acquire_after_relaunch(&name, Duration::from_secs(5));
        releaser.join().unwrap();
        assert!(relaunched.is_ok());
        drop(relaunched);
        let (lock_path, sock_path) = super::unix::paths(&name);
        let _ = std::fs::remove_file(lock_path);
        let _ = std::fs::remove_file(sock_path);
    }
}
