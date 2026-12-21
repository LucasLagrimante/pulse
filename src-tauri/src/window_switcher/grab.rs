//! Thread do X11 do Pulse Alt+Tab.
//!
//! Numa conexão própria do Xlib:
//! - `XGrabKey` de Alt+Tab e Alt+Shift+Tab na raiz (com as variantes de Caps
//!   e Num Lock);
//! - ao disparar, `XGrabKeyboard` até o Alt ser solto: Tab, setas, Esc, Enter,
//!   Q e Espaço chegam aqui, não à janela em foco, sem o painel precisar de
//!   foco (ele nunca rouba o foco da janela atual);
//! - `PropertyNotify` de `_NET_ACTIVE_WINDOW` na raiz alimenta o histórico de
//!   uso recente (MRU).
//!
//! Soltura do Alt perdida (o grab do teclado chegou depois dela) é coberta por
//! uma checagem periódica do estado dos modificadores enquanto há sessão.

use super::model::{self, Handler};
use crate::assistant::x11::{self, Connection};
use std::os::raw::{c_int, c_uint, c_ulong};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;
use x11_dl::xlib;

const SHIFT_MASK: c_uint = 1 << 0;
const LOCK_MASK: c_uint = 1 << 1;
const MOD1_MASK: c_uint = 1 << 3;
const MOD2_MASK: c_uint = 1 << 4;

/// Comandos para a thread (escritos no pipe que a acorda).
const CMD_STOP: u8 = 1;
const CMD_RELEASE_KEYBOARD: u8 = 2;

/// Ponte entre a thread do X e a sessão do switcher.
struct Worker {
    wake_fd: c_int,
    handle: JoinHandle<()>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

fn write_cmd(fd: c_int, cmd: u8) {
    // SAFETY: ponta de escrita válida enquanto o `Worker` existe.
    unsafe {
        let _ = libc::write(fd, [cmd].as_ptr().cast(), 1);
    }
}

/// Inicia a thread e registra o atalho. Tenta algumas vezes: logo depois de
/// o kglobalaccel soltar o Alt+Tab, o servidor X ainda pode recusar o grab.
pub fn start(handler: std::sync::Arc<dyn Handler>) -> Result<(), String> {
    stop();
    let mut last_error = String::new();
    for attempt in 0..6 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
        match spawn(handler.clone()) {
            Ok(worker) => {
                *WORKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(worker);
                return Ok(());
            }
            Err(e) => last_error = e,
        }
    }
    Err(last_error)
}

pub fn stop() {
    let worker = WORKER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(worker) = worker {
        write_cmd(worker.wake_fd, CMD_STOP);
        let _ = worker.handle.join();
        // SAFETY: fechada só aqui, depois que a thread terminou.
        unsafe {
            libc::close(worker.wake_fd);
        }
    }
}

/// Pede à thread que solte o teclado (sessão encerrada pela interface).
pub fn release_keyboard() {
    if let Some(worker) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        write_cmd(worker.wake_fd, CMD_RELEASE_KEYBOARD);
    }
}

fn spawn(handler: std::sync::Arc<dyn Handler>) -> Result<Worker, String> {
    let mut fds = [0 as c_int; 2];
    // SAFETY: `fds` tem espaço para os dois descritores.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        return Err("Falha ao preparar o Pulse Alt+Tab.".into());
    }
    let (read_fd, write_fd) = (fds[0], fds[1]);
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let spawned = std::thread::Builder::new()
        .name("pulse-window-switcher".into())
        .spawn(move || {
            run(read_fd, &tx, handler.as_ref());
            // SAFETY: ponta de leitura, usada só por esta thread.
            unsafe {
                libc::close(read_fd);
            }
        });
    let handle = match spawned {
        Ok(h) => h,
        Err(e) => {
            // SAFETY: descritores recém-criados.
            unsafe {
                libc::close(read_fd);
                libc::close(write_fd);
            }
            return Err(e.to_string());
        }
    };
    let ready = rx
        .recv()
        .unwrap_or_else(|_| Err("Falha ao registrar o Alt+Tab.".to_owned()));
    if let Err(error) = ready {
        let _ = handle.join();
        // SAFETY: a thread já terminou.
        unsafe {
            libc::close(write_fd);
        }
        return Err(error);
    }
    Ok(Worker {
        wake_fd: write_fd,
        handle,
    })
}

fn grab_masks() -> Vec<c_uint> {
    let mut masks = Vec::with_capacity(8);
    for base in [MOD1_MASK, MOD1_MASK | SHIFT_MASK] {
        for extra in [0, LOCK_MASK, MOD2_MASK, LOCK_MASK | MOD2_MASK] {
            masks.push(base | extra);
        }
    }
    masks
}

/// Alt ainda pressionado (estado atual do servidor, não do último evento).
unsafe fn alt_held(conn: &Connection) -> bool {
    let (mut root, mut child): (c_ulong, c_ulong) = (0, 0);
    let (mut rx, mut ry, mut wx, mut wy): (c_int, c_int, c_int, c_int) = (0, 0, 0, 0);
    let mut mask: c_uint = 0;
    let ok = (conn.x.XQueryPointer)(
        conn.display,
        conn.root(),
        &mut root,
        &mut child,
        &mut rx,
        &mut ry,
        &mut wx,
        &mut wy,
        &mut mask,
    );
    ok != 0 && mask & MOD1_MASK != 0
}

fn run(read_fd: c_int, tx: &std::sync::mpsc::Sender<Result<(), String>>, handler: &dyn Handler) {
    let ready = |r: Result<(), String>| {
        let _ = tx.send(r);
    };
    if x11::wayland_session() {
        return ready(Err(
            "Sessão Wayland: o Pulse Alt+Tab precisa de uma sessão X11.".into(),
        ));
    }
    let conn = match Connection::open() {
        Ok(c) => c,
        Err(e) => return ready(Err(e)),
    };
    let (x, display, root) = (&conn.x, conn.display, conn.root());
    let active_atom = conn.atom("_NET_ACTIVE_WINDOW");
    // SAFETY: conexão exclusiva desta thread, fechada pelo `Drop` de `conn`.
    unsafe {
        let tab = c_int::from((x.XKeysymToKeycode)(display, model::XK_TAB as c_ulong));
        if tab == 0 {
            return ready(Err("A tecla Tab não existe no layout atual.".into()));
        }
        let masks = grab_masks();
        let ((), error) = x11::trapped(x, display, || {
            for mask in &masks {
                (x.XGrabKey)(
                    display,
                    tab,
                    *mask,
                    root,
                    xlib::False,
                    xlib::GrabModeAsync,
                    xlib::GrabModeAsync,
                );
            }
            (x.XSelectInput)(display, root, xlib::PropertyChangeMask);
        });
        let ungrab_keys = || {
            let _ = x11::trapped(x, display, || {
                for mask in &masks {
                    (x.XUngrabKey)(display, tab, *mask, root);
                }
            });
        };
        if let Some(code) = error {
            ungrab_keys();
            return ready(Err(if code == xlib::BadAccess {
                "O Alt+Tab está em uso por outro programa (normalmente o gerenciador de janelas)."
                    .into()
            } else {
                format!("O servidor X recusou o atalho (erro {code}).")
            }));
        }
        let mut supported: c_int = 0;
        (x.XkbSetDetectableAutoRepeat)(display, xlib::True, &mut supported);
        ready(Ok(()));

        let x_fd = (x.XConnectionNumber)(display);
        let mut keyboard_grabbed = false;
        let release_keyboard = |grabbed: &mut bool| {
            if *grabbed {
                (x.XUngrabKeyboard)(display, xlib::CurrentTime);
                (x.XFlush)(display);
                *grabbed = false;
            }
        };

        'outer: loop {
            while (x.XPending)(display) > 0 {
                let mut event: xlib::XEvent = std::mem::zeroed();
                (x.XNextEvent)(display, &mut event);
                match event.get_type() {
                    xlib::PropertyNotify => {
                        let prop = event.property;
                        if prop.atom == active_atom {
                            if let Some(id) = conn
                                .property(root, active_atom, 0, 1)
                                .map(|b| crate::custom_dock::linux_windows::parse_longs(&b))
                                .and_then(|v| v.first().copied())
                            {
                                handler.active_changed(id);
                            }
                        }
                    }
                    xlib::KeyPress => {
                        let mut key = event.key;
                        let keysym = (x.XLookupKeysym)(&mut key, 0) as u64;
                        let shift = key.state & SHIFT_MASK != 0;
                        if !keyboard_grabbed {
                            if keysym != model::XK_TAB {
                                continue;
                            }
                            let status = (x.XGrabKeyboard)(
                                display,
                                root,
                                xlib::False,
                                xlib::GrabModeAsync,
                                xlib::GrabModeAsync,
                                xlib::CurrentTime,
                            );
                            if status != xlib::GrabSuccess {
                                continue;
                            }
                            keyboard_grabbed = true;
                            if !handler.begin(shift) {
                                release_keyboard(&mut keyboard_grabbed);
                                continue;
                            }
                            // Toque rápido: o Alt já foi solto antes do grab.
                            if !alt_held(&conn) {
                                handler.alt_released();
                                release_keyboard(&mut keyboard_grabbed);
                            }
                            continue;
                        }
                        handler.key(model::key_action(keysym, shift));
                        if !handler.wants_keyboard() {
                            release_keyboard(&mut keyboard_grabbed);
                        }
                    }
                    xlib::KeyRelease if keyboard_grabbed => {
                        let mut key = event.key;
                        let keysym = (x.XLookupKeysym)(&mut key, 0) as u64;
                        if model::is_alt_key(keysym) {
                            handler.alt_released();
                            release_keyboard(&mut keyboard_grabbed);
                        }
                    }
                    _ => {}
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
            // Com o teclado preso, acorda a cada 150 ms para conferir o Alt.
            let timeout = if keyboard_grabbed { 150 } else { -1 };
            let polled = libc::poll(fds.as_mut_ptr(), 2, timeout);
            if polled < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if fds[1].revents != 0 {
                let mut buf = [0u8; 16];
                let read = libc::read(read_fd, buf.as_mut_ptr().cast(), buf.len());
                for cmd in buf.iter().take(read.max(0) as usize) {
                    match *cmd {
                        CMD_STOP => break 'outer,
                        CMD_RELEASE_KEYBOARD => release_keyboard(&mut keyboard_grabbed),
                        _ => {}
                    }
                }
            }
            if fds[0].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                // Servidor X encerrou (fim da sessão gráfica).
                return;
            }
            if keyboard_grabbed {
                if !handler.wants_keyboard() {
                    release_keyboard(&mut keyboard_grabbed);
                } else if polled == 0 && !alt_held(&conn) {
                    handler.alt_released();
                    release_keyboard(&mut keyboard_grabbed);
                }
            }
        }
        release_keyboard(&mut keyboard_grabbed);
        ungrab_keys();
        (x.XFlush)(display);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grabs_cover_shift_and_lock_variants() {
        let masks = grab_masks();
        assert_eq!(masks.len(), 8);
        assert!(masks.iter().all(|m| m & MOD1_MASK != 0));
        assert!(masks.contains(&(MOD1_MASK | SHIFT_MASK | LOCK_MASK | MOD2_MASK)));
    }
}
