//! Pulse Alt+Tab no Linux (X11): janelas pelo EWMH, miniaturas pelo
//! `XGetImage`, teclado pela thread do X ([`super::grab`]) e o Alt+Tab do KWin
//! liberado/devolvido pelo kglobalaccel ([`super::kde_shortcut`]).

use super::model::{self, Handler};
use super::session::SwitcherWindow;
use super::{grab, kde_shortcut, thumbs};
use crate::assistant::x11::{self, Connection};
use crate::custom_dock::{linux_apps, linux_windows};
use std::os::raw::c_int;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, WebviewWindow};
use x11_dl::xlib;

/// Com compositor a janela transparente deixa o CSS fazer curva e sombra do
/// painel (como a Dock e o overlay).
pub const TRANSPARENT: bool = true;
pub const ACTIVATE_STAGE: &str = "net_active_window";
pub const CLOSE_STAGE: &str = "net_close_window";
pub const HOTKEY_STAGE: &str = "x_grab_key";
pub const TAKEOVER_STAGE: &str = "kglobalaccel_release";

pub fn unsupported_reason() -> Option<String> {
    crate::assistant::x11::wayland_session().then(|| {
        "Sessão Wayland: o sistema não deixa um app listar as janelas de outros \
         programas nem capturar o Alt+Tab. O Pulse Alt+Tab funciona em sessão X11."
            .to_owned()
    })
}

pub fn is_kde() -> bool {
    kde_shortcut::is_kde()
}

// ---------------------------------------------------------------------------
// Lista de janelas
// ---------------------------------------------------------------------------

fn window_class(task: &linux_windows::TaskWindow) -> String {
    let class = if task.class_name.trim().is_empty() {
        &task.class_instance
    } else {
        &task.class_name
    };
    class.trim().to_lowercase()
}

pub fn build_windows(history: &[u64]) -> Vec<SwitcherWindow> {
    let tasks = linux_windows::list_task_windows().unwrap_or_default();
    if tasks.is_empty() {
        return Vec::new();
    }
    let ids: Vec<u64> = tasks.iter().map(|t| t.id).collect();
    let stacking = linux_windows::stacking_order();
    let order = model::mru_order(&ids, history, &stacking);
    let (current_desktop, desktops) = linux_windows::desktops_of(&ids);
    let entries = linux_apps::installed_entries(false);

    order
        .into_iter()
        .filter_map(|id| tasks.iter().find(|t| t.id == id))
        .map(|task| {
            let exe = task.pid.and_then(linux_windows::exe_name_of);
            let entry = linux_apps::match_entry(
                &entries,
                &task.class_instance,
                &task.class_name,
                exe.as_deref(),
            );
            let class = window_class(task);
            let app_name = entry
                .map(|e| e.name.clone())
                .filter(|n| !n.trim().is_empty())
                .or_else(|| (!task.class_name.trim().is_empty()).then(|| task.class_name.clone()))
                .or_else(|| exe.clone())
                .unwrap_or_else(|| "Aplicativo".to_owned());
            let icon_url = entry
                .and_then(|e| e.icon.as_deref())
                .and_then(linux_apps::icon_for)
                .or_else(|| linux_apps::icon_for(&format!("class:{class}")));
            let desktop = desktops
                .iter()
                .find(|(d, _)| *d == task.id)
                .and_then(|(_, d)| *d);
            let other_desktop = match (desktop, current_desktop) {
                (Some(d), Some(cur)) if d != cur => Some(d + 1),
                _ => None,
            };
            SwitcherWindow {
                id: task.id,
                title: if task.title.trim().is_empty() {
                    app_name.clone()
                } else {
                    task.title.clone()
                },
                app_name,
                icon_url,
                pid: task.pid,
                minimized: task.minimized,
                current: task.active,
                other_desktop,
            }
        })
        .collect()
}

pub fn activate(id: u64) -> Result<(), String> {
    linux_windows::activate(id)
}

pub fn close(id: u64) -> Result<(), String> {
    linux_windows::close(id)
}

/// Aquece `.desktop` e ícones para a primeira abertura.
pub fn warm_up() {
    let _ = linux_apps::installed_entries(false);
}

// ---------------------------------------------------------------------------
// Janela do painel
// ---------------------------------------------------------------------------

pub fn configure_builder<'a>(
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    builder
        // No GTK, `resizable(false)` prende a janela no tamanho natural do
        // WebKit e ignora o redimensionamento (mesmo caso do overlay).
        .resizable(true)
        .transparent(TRANSPARENT)
}

/// Sem foco ao aparecer nem ao clicar (a janela atual continua ativa até a
/// escolha), sempre por cima e fora da barra de tarefas e do próprio Alt+Tab.
pub fn prepare(window: &WebviewWindow) {
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
        use gtk::prelude::{GtkWindowExt, WidgetExt};
        let Ok(gtk_window) = w.gtk_window() else {
            return;
        };
        gtk_window.set_accept_focus(false);
        gtk_window.set_focus_on_map(false);
        gtk_window.set_skip_taskbar_hint(true);
        gtk_window.set_skip_pager_hint(true);
        gtk_window.set_keep_above(true);
        if !gtk_window.is_visible() {
            gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
        }
    });
}

pub fn set_keyboard(window: &WebviewWindow, enabled: bool) {
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
        use gtk::prelude::GtkWindowExt;
        let Ok(gtk_window) = w.gtk_window() else {
            return;
        };
        gtk_window.set_accept_focus(enabled);
        if enabled {
            gtk_window.present();
        }
    });
}

/// Posição e tamanho em pixels físicos.
pub fn place(window: &WebviewWindow, x: i32, y: i32, width: i32, height: i32) {
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
        use gtk::prelude::{GtkWindowExt, WidgetExt};
        if let Ok(gtk_window) = w.gtk_window() {
            let s = gtk_window.scale_factor().max(1);
            gtk_window.resize((width / s).max(1), (height / s).max(1));
            gtk_window.move_(x / s, y / s);
        }
    });
}

pub fn show(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.set_always_on_top(true);
}

pub fn hide(window: &WebviewWindow) {
    let _ = window.hide();
}

// ---------------------------------------------------------------------------
// Teclado e atalho do KDE
// ---------------------------------------------------------------------------

pub fn hotkey_start(handler: Arc<dyn Handler>) -> Result<(), String> {
    grab::start(handler)
}

pub fn hotkey_stop() {
    grab::stop();
}

pub fn release_keyboard() {
    grab::release_keyboard();
}

/// Libera o Alt+Tab do KWin. `true` = havia atalho do KDE e ele está liberado.
pub fn take_over() -> Result<bool, String> {
    kde_shortcut::take_over().map(|t| t != kde_shortcut::Takeover::NotKde)
}

pub fn restore() -> Result<(), String> {
    kde_shortcut::restore().map(|_| ())
}

pub fn has_pending_backup() -> bool {
    kde_shortcut::has_pending_backup()
}

static SIGNAL_PIPE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_exit_signal(signal: c_int) {
    // Só `write` (async-signal-safe): o resto é feito pela thread do guarda.
    let fd = SIGNAL_PIPE.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte = signal as u8;
        // SAFETY: escrita de 1 byte num pipe aberto pelo guarda.
        unsafe {
            libc::write(fd, std::ptr::from_ref(&byte).cast(), 1);
        }
    }
}

/// `SIGTERM`/`SIGINT`/`SIGHUP` (`pkill`, logout, Ctrl+C no `tauri dev`) matam o
/// processo sem passar pelo `RunEvent::Exit`: o Alt+Tab do KWin ficaria
/// `none` até a próxima abertura do Pulse (e para sempre, se ele for
/// desinstalado). O guarda roda `cleanup` e então termina com o mesmo sinal,
/// pelo tratamento padrão. Sinais que já têm tratamento de outro código ficam
/// como estão.
pub fn install_exit_guard(cleanup: fn()) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut fds = [0 as c_int; 2];
        // SAFETY: `fds` tem espaço para as duas pontas.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return;
        }
        let read_fd = fds[0];
        SIGNAL_PIPE.store(fds[1], Ordering::Relaxed);
        let spawned = std::thread::Builder::new()
            .name("pulse-window-switcher-exit".into())
            .spawn(move || loop {
                let mut byte = 0u8;
                // SAFETY: leitura de 1 byte para um buffer local.
                let n = unsafe { libc::read(read_fd, std::ptr::from_mut(&mut byte).cast(), 1) };
                if n == 1 {
                    cleanup();
                    let signal = c_int::from(byte);
                    // SAFETY: volta ao tratamento padrão e reenvia o sinal.
                    unsafe {
                        libc::signal(signal, libc::SIG_DFL);
                        libc::raise(signal);
                    }
                    return;
                }
                if n < 0
                    && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                {
                    continue;
                }
                return;
            });
        if spawned.is_err() {
            return;
        }
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            // SAFETY: consulta e troca do tratamento só quando ainda é o padrão.
            unsafe {
                let mut current: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut current) != 0
                    || current.sa_sigaction != libc::SIG_DFL
                {
                    continue;
                }
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_exit_signal as *const () as usize;
                action.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Miniaturas
// ---------------------------------------------------------------------------

/// Com compositor (KWin, Mutter, picom), cada janela é redirecionada para um
/// pixmap próprio e o `XGetImage` dela devolve o conteúdo inteiro mesmo se
/// estiver coberta por outras. `Err` se ela não está visível para o X
/// (minimizada, em outra área de trabalho sem compositor, ou já fechada).
fn capture(conn: &Connection, id: u64) -> Result<thumbs::Thumbnail, String> {
    let window = id as xlib::Window;
    let mut attrs: xlib::XWindowAttributes = unsafe { std::mem::zeroed() };
    // SAFETY: conexão própria do chamador; `attrs` é saída.
    let (status, error) = unsafe {
        x11::trapped(&conn.x, conn.display, || {
            (conn.x.XGetWindowAttributes)(conn.display, window, &mut attrs)
        })
    };
    if status == 0 || error.is_some() {
        return Err("janela indisponível".into());
    }
    if attrs.map_state != xlib::IsViewable {
        return Err("janela não mapeada".into());
    }
    let (w, h) = (attrs.width.max(0) as u32, attrs.height.max(0) as u32);
    if w < 8 || h < 8 || u64::from(w) * u64::from(h) > thumbs::MAX_SOURCE_PIXELS {
        return Err("tamanho fora do suportado".into());
    }
    // SAFETY: retângulo dentro da janela; a imagem é destruída abaixo.
    let (image, error) = unsafe {
        x11::trapped(&conn.x, conn.display, || {
            (conn.x.XGetImage)(
                conn.display,
                window,
                0,
                0,
                w,
                h,
                (conn.x.XAllPlanes)(),
                xlib::ZPixmap,
            )
        })
    };
    if image.is_null() || error.is_some() {
        if !image.is_null() {
            // SAFETY: imagem devolvida pelo Xlib.
            unsafe {
                (conn.x.XDestroyImage)(image);
            }
        }
        return Err("o servidor X recusou a captura".into());
    }
    // SAFETY: `image` não é nulo e vive até o XDestroyImage.
    let result = unsafe {
        let img = &*image;
        let bgrx = img.bits_per_pixel == 32
            && img.byte_order == xlib::LSBFirst
            && img.red_mask == 0x00ff_0000
            && img.green_mask == 0x0000_ff00
            && img.blue_mask == 0x0000_00ff;
        if !bgrx || img.data.is_null() {
            Err(format!(
                "formato de pixel não suportado ({} bpp)",
                img.bits_per_pixel
            ))
        } else {
            let pitch = img.bytes_per_line as usize;
            let (iw, ih) = (img.width as u32, img.height as u32);
            let bytes = std::slice::from_raw_parts(img.data as *const u8, pitch * ih as usize);
            thumbs::from_bgrx(id, bytes, iw, ih, pitch)
        }
    };
    unsafe {
        (conn.x.XDestroyImage)(image);
    }
    result
}

/// Captura em sequência, entregando cada miniatura assim que fica pronta.
/// Para se `keep_going` disser que a sessão acabou; teto de tempo total para
/// nunca disputar o servidor X com o resto da sessão.
pub fn capture_all(
    ids: &[u64],
    keep_going: impl Fn() -> bool,
    mut deliver: impl FnMut(thumbs::Thumbnail),
) {
    let Ok(conn) = Connection::open() else {
        return;
    };
    let started = Instant::now();
    for id in ids {
        if !keep_going() || started.elapsed() > Duration::from_secs(3) {
            break;
        }
        if let Ok(thumb) = capture(&conn, *id) {
            deliver(thumb);
        }
    }
}
