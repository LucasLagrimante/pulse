//! Utilitários do Xlib para o assistente no Linux (atalho e captura).
//!
//! O tratador de erro do Xlib é **global ao processo** e o padrão encerra o
//! programa; o GTK instala o dele. [`trapped`] troca o tratador só durante as
//! nossas chamadas, engole os erros da **nossa** conexão (guardando o código)
//! e repassa os das outras conexões ao tratador anterior.

use std::os::raw::c_int;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::Mutex;
use x11_dl::xlib;

static TRAP: Mutex<()> = Mutex::new(());
static OUR_DISPLAY: AtomicUsize = AtomicUsize::new(0);
static PREVIOUS_HANDLER: AtomicUsize = AtomicUsize::new(0);
/// Primeiro código de erro recebido na nossa conexão (-1 = nenhum).
static FIRST_ERROR: AtomicI32 = AtomicI32::new(-1);

type ErrorHandler = unsafe extern "C" fn(*mut xlib::Display, *mut xlib::XErrorEvent) -> c_int;

unsafe extern "C" fn on_x_error(
    display: *mut xlib::Display,
    event: *mut xlib::XErrorEvent,
) -> c_int {
    if display as usize == OUR_DISPLAY.load(Ordering::SeqCst) {
        if !event.is_null() {
            let _ = FIRST_ERROR.compare_exchange(
                -1,
                i32::from((*event).error_code),
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
        return 0;
    }
    let previous = PREVIOUS_HANDLER.load(Ordering::SeqCst);
    if previous != 0 {
        // SAFETY: o valor veio de um `ErrorHandler` devolvido pelo Xlib.
        let handler = std::mem::transmute::<usize, ErrorHandler>(previous);
        return handler(display, event);
    }
    0
}

/// Roda `f` com os erros de `display` capturados; sincroniza antes de
/// devolver, então erros assíncronos (ex.: `BadAccess` do `XGrabKey`) já
/// chegaram. Devolve o resultado e o primeiro código de erro, se houve.
///
/// # Safety
/// `display` precisa ser uma conexão válida aberta por `x`.
pub unsafe fn trapped<R>(
    x: &xlib::Xlib,
    display: *mut xlib::Display,
    f: impl FnOnce() -> R,
) -> (R, Option<u8>) {
    let _guard = TRAP.lock().unwrap_or_else(|e| e.into_inner());
    FIRST_ERROR.store(-1, Ordering::SeqCst);
    OUR_DISPLAY.store(display as usize, Ordering::SeqCst);
    let previous = (x.XSetErrorHandler)(Some(on_x_error));
    PREVIOUS_HANDLER.store(previous.map_or(0, |h| h as usize), Ordering::SeqCst);
    let result = f();
    (x.XSync)(display, xlib::False);
    (x.XSetErrorHandler)(previous);
    PREVIOUS_HANDLER.store(0, Ordering::SeqCst);
    OUR_DISPLAY.store(0, Ordering::SeqCst);
    let code = FIRST_ERROR.swap(-1, Ordering::SeqCst);
    (result, u8::try_from(code).ok())
}

/// Sessão Wayland (o X, se houver, é o XWayland: sem atalho global
/// garantido e sem acesso às janelas nativas do Wayland).
pub fn wayland_session() -> bool {
    std::env::var("XDG_SESSION_TYPE")
        .map(|v| v.eq_ignore_ascii_case("wayland"))
        .unwrap_or(false)
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Conexão Xlib que se fecha sozinha.
pub struct Connection {
    pub x: xlib::Xlib,
    pub display: *mut xlib::Display,
}

impl Connection {
    pub fn open() -> Result<Self, String> {
        let x = xlib::Xlib::open()
            .map_err(|_| "Biblioteca do X11 (libX11) não encontrada.".to_owned())?;
        // SAFETY: `XOpenDisplay(NULL)` usa `$DISPLAY`; devolve nulo se falhar.
        let display = unsafe { (x.XOpenDisplay)(std::ptr::null()) };
        if display.is_null() {
            return Err("Sem conexão com o servidor X11 (variável DISPLAY).".into());
        }
        Ok(Self { x, display })
    }

    pub fn root(&self) -> xlib::Window {
        // SAFETY: conexão válida enquanto `self` vive.
        unsafe { (self.x.XDefaultRootWindow)(self.display) }
    }

    pub fn atom(&self, name: &str) -> xlib::Atom {
        let Ok(c) = std::ffi::CString::new(name) else {
            return 0;
        };
        // SAFETY: conexão válida e string terminada em zero.
        unsafe { (self.x.XInternAtom)(self.display, c.as_ptr(), xlib::False) }
    }

    /// Lê uma propriedade inteira da janela (até `max_len` itens de 32 bits).
    pub fn property(
        &self,
        window: xlib::Window,
        property: xlib::Atom,
        kind: xlib::Atom,
        max_len: i64,
    ) -> Option<Vec<u8>> {
        if property == 0 {
            return None;
        }
        let mut actual_type: xlib::Atom = 0;
        let mut format: c_int = 0;
        let mut items: std::os::raw::c_ulong = 0;
        let mut after: std::os::raw::c_ulong = 0;
        let mut data: *mut u8 = std::ptr::null_mut();
        // SAFETY: ponteiros de saída válidos; `data` é liberado com XFree.
        let (status, error) = unsafe {
            trapped(&self.x, self.display, || {
                (self.x.XGetWindowProperty)(
                    self.display,
                    window,
                    property,
                    0,
                    max_len,
                    xlib::False,
                    kind,
                    &mut actual_type,
                    &mut format,
                    &mut items,
                    &mut after,
                    &mut data,
                )
            })
        };
        if status != i32::from(xlib::Success) || error.is_some() || data.is_null() {
            return None;
        }
        // Formato 32 vem em `long` do C (8 bytes no x86_64).
        let unit = match format {
            8 => 1,
            16 => std::mem::size_of::<std::os::raw::c_short>(),
            32 => std::mem::size_of::<std::os::raw::c_long>(),
            _ => 0,
        };
        // SAFETY: o Xlib devolveu `items` unidades em `data`.
        let bytes = unsafe { std::slice::from_raw_parts(data, items as usize * unit).to_vec() };
        unsafe {
            (self.x.XFree)(data.cast());
        }
        Some(bytes)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: conexão aberta em `open` e fechada só aqui.
        unsafe {
            (self.x.XCloseDisplay)(self.display);
        }
    }
}
