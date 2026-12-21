//! Janelas de nível superior no X11 (EWMH) para a Dock do Pulse Shell no Linux.
//!
//! Lê `_NET_CLIENT_LIST` do root e, de cada janela, nome, `WM_CLASS`, PID,
//! tipo e estado. Ativa, minimiza e fecha por mensagens cliente ao root (o
//! gerenciador de janelas decide). Usa a conexão Xlib de `assistant::x11`
//! (mesmo tratador de erros), mantida aberta entre as leituras.
//!
//! No Wayland não há como listar janelas de outros clientes: a lista fica
//! vazia e a Dock mostra só os apps fixados.

use crate::assistant::x11::{trapped, Connection};
use std::{
    os::raw::{c_int, c_long, c_ulong},
    sync::Mutex,
};
use x11_dl::xlib;

/// Janela candidata à Dock (já filtrada: sem barras, menus, popups…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskWindow {
    pub id: u64,
    pub title: String,
    pub class_instance: String,
    pub class_name: String,
    pub pid: Option<u32>,
    pub active: bool,
    pub minimized: bool,
}

/// Átomos EWMH usados na filtragem (0 = o servidor não conhece).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WmAtoms {
    pub type_normal: u64,
    pub type_dialog: u64,
    pub type_utility: u64,
    pub type_dock: u64,
    pub type_desktop: u64,
    pub state_skip_taskbar: u64,
    pub state_hidden: u64,
}

/// Divide o conteúdo de uma propriedade de formato 32 (um `long` do C por item).
pub fn parse_longs(bytes: &[u8]) -> Vec<u64> {
    const WIDTH: usize = std::mem::size_of::<c_long>();
    let (chunks, _) = bytes.as_chunks::<WIDTH>();
    chunks
        .iter()
        .map(|chunk| {
            let mut buf = [0u8; 8];
            buf[..WIDTH].copy_from_slice(chunk);
            u64::from_ne_bytes(buf)
        })
        .collect()
}

/// `WM_CLASS` = `instância\0classe\0`.
pub fn parse_wm_class(bytes: &[u8]) -> (String, String) {
    let mut parts = bytes
        .split(|b| *b == 0)
        .map(|part| String::from_utf8_lossy(part).into_owned());
    let instance = parts.next().unwrap_or_default();
    let class = parts.next().unwrap_or_default();
    (instance, class)
}

/// Uma janela entra na Dock se não for barra/desktop/popup e não pedir para
/// ficar fora da lista de tarefas. Sem `_NET_WM_WINDOW_TYPE` vale como normal.
pub fn is_task_window(types: &[u64], states: &[u64], atoms: &WmAtoms) -> bool {
    if atoms.state_skip_taskbar != 0 && states.contains(&atoms.state_skip_taskbar) {
        return false;
    }
    if types.is_empty() {
        return true;
    }
    types.iter().any(|t| {
        *t != 0 && (*t == atoms.type_normal || *t == atoms.type_dialog || *t == atoms.type_utility)
    }) && !types
        .iter()
        .any(|t| *t != 0 && (*t == atoms.type_dock || *t == atoms.type_desktop))
}

struct Session(Connection);

// SAFETY: o ponteiro `Display` só é usado com o `Mutex` abaixo travado, então
// nunca há dois threads na mesma conexão.
unsafe impl Send for Session {}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn with_connection<R>(f: impl FnOnce(&Connection) -> Result<R, String>) -> Result<R, String> {
    let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(Session(Connection::open()?));
    }
    let session = guard
        .as_ref()
        .ok_or_else(|| "Sessão X11 indisponível".to_string())?;
    let result = f(&session.0);
    if result.is_err() {
        // Conexão possivelmente quebrada (servidor reiniciou): reabre na próxima.
        *guard = None;
    }
    result
}

fn property_longs(conn: &Connection, window: u64, name: &str, max: i64) -> Vec<u64> {
    conn.property(window as xlib::Window, conn.atom(name), 0, max)
        .map(|bytes| parse_longs(&bytes))
        .unwrap_or_default()
}

fn property_text(conn: &Connection, window: u64, name: &str) -> Option<String> {
    let bytes = conn.property(window as xlib::Window, conn.atom(name), 0, 512)?;
    let text = String::from_utf8_lossy(&bytes)
        .trim_end_matches('\0')
        .trim()
        .to_owned();
    (!text.is_empty()).then_some(text)
}

fn atoms(conn: &Connection) -> WmAtoms {
    WmAtoms {
        type_normal: conn.atom("_NET_WM_WINDOW_TYPE_NORMAL"),
        type_dialog: conn.atom("_NET_WM_WINDOW_TYPE_DIALOG"),
        type_utility: conn.atom("_NET_WM_WINDOW_TYPE_UTILITY"),
        type_dock: conn.atom("_NET_WM_WINDOW_TYPE_DOCK"),
        type_desktop: conn.atom("_NET_WM_WINDOW_TYPE_DESKTOP"),
        state_skip_taskbar: conn.atom("_NET_WM_STATE_SKIP_TASKBAR"),
        state_hidden: conn.atom("_NET_WM_STATE_HIDDEN"),
    }
}

/// Janelas abertas, na ordem de `_NET_CLIENT_LIST` (mais antigas primeiro).
pub fn list_task_windows() -> Result<Vec<TaskWindow>, String> {
    with_connection(|conn| {
        let root = conn.root();
        let list = conn
            .property(root, conn.atom("_NET_CLIENT_LIST"), 0, 4096)
            .ok_or_else(|| "O gerenciador de janelas não expõe _NET_CLIENT_LIST.".to_owned())?;
        let ids = parse_longs(&list);
        let active = property_longs(conn, root, "_NET_ACTIVE_WINDOW", 1)
            .first()
            .copied()
            .unwrap_or(0);
        let known = atoms(conn);
        let mut windows = Vec::with_capacity(ids.len());
        for id in ids {
            let types = property_longs(conn, id, "_NET_WM_WINDOW_TYPE", 16);
            let states = property_longs(conn, id, "_NET_WM_STATE", 32);
            if !is_task_window(&types, &states, &known) {
                continue;
            }
            let (class_instance, class_name) = conn
                .property(id as xlib::Window, conn.atom("WM_CLASS"), 0, 256)
                .map(|bytes| parse_wm_class(&bytes))
                .unwrap_or_default();
            let title = property_text(conn, id, "_NET_WM_NAME")
                .or_else(|| property_text(conn, id, "WM_NAME"))
                .unwrap_or_default();
            let pid = property_longs(conn, id, "_NET_WM_PID", 1)
                .first()
                .and_then(|p| u32::try_from(*p).ok());
            windows.push(TaskWindow {
                id,
                title,
                class_instance,
                class_name,
                pid,
                active: id == active,
                minimized: known.state_hidden != 0 && states.contains(&known.state_hidden),
            });
        }
        Ok(windows)
    })
}

/// `_NET_CLIENT_LIST_STACKING` (de baixo para cima): a janela do topo é a
/// usada mais recentemente. Vazio se o gerenciador não expõe a lista.
pub fn stacking_order() -> Vec<u64> {
    with_connection(|conn| {
        Ok(conn
            .property(conn.root(), conn.atom("_NET_CLIENT_LIST_STACKING"), 0, 4096)
            .map(|bytes| parse_longs(&bytes))
            .unwrap_or_default())
    })
    .unwrap_or_default()
}

/// Área de trabalho atual e a de cada janela (`_NET_WM_DESKTOP`; `0xFFFFFFFF`
/// = em todas, devolvida como `None`).
pub fn desktops_of(ids: &[u64]) -> (Option<u32>, Vec<(u64, Option<u32>)>) {
    with_connection(|conn| {
        let current = property_longs(conn, conn.root(), "_NET_CURRENT_DESKTOP", 1)
            .first()
            .and_then(|d| u32::try_from(*d).ok());
        let per_window = ids
            .iter()
            .map(|id| {
                let desktop = property_longs(conn, *id, "_NET_WM_DESKTOP", 1)
                    .first()
                    .and_then(|d| u32::try_from(*d).ok())
                    .filter(|d| *d != u32::MAX);
                (*id, desktop)
            })
            .collect();
        Ok((current, per_window))
    })
    .unwrap_or((None, Vec::new()))
}

fn send_to_root(
    conn: &Connection,
    window: u64,
    message: &str,
    data: [c_long; 5],
) -> Result<(), String> {
    let message_type = conn.atom(message);
    if message_type == 0 {
        return Err(format!("Átomo {message} indisponível."));
    }
    let mut payload = xlib::ClientMessageData::default();
    payload.as_longs_mut().copy_from_slice(&data);
    let event = xlib::XClientMessageEvent {
        type_: xlib::ClientMessage,
        serial: 0,
        send_event: xlib::True,
        display: conn.display,
        window: window as xlib::Window,
        message_type,
        format: 32,
        data: payload,
    };
    let mut event = xlib::XEvent::from(event);
    let mask = xlib::SubstructureRedirectMask | xlib::SubstructureNotifyMask;
    // SAFETY: conexão válida (travada por `with_connection`); o evento vive até o retorno.
    let (status, error) = unsafe {
        trapped(&conn.x, conn.display, || {
            let status: c_int =
                (conn.x.XSendEvent)(conn.display, conn.root(), xlib::False, mask, &mut event);
            (conn.x.XFlush)(conn.display);
            status
        })
    };
    if status == 0 || error.is_some() {
        return Err(format!("O servidor X recusou {message}."));
    }
    Ok(())
}

/// Largura e altura atuais da janela (`None` se ela sumiu).
fn window_size(conn: &Connection, window: u64) -> Option<(u32, u32)> {
    let mut attrs: xlib::XWindowAttributes = unsafe { std::mem::zeroed() };
    // SAFETY: conexão válida (travada por `with_connection`); `attrs` é saída.
    let (status, error) = unsafe {
        trapped(&conn.x, conn.display, || {
            (conn.x.XGetWindowAttributes)(conn.display, window as xlib::Window, &mut attrs)
        })
    };
    (status != 0 && error.is_none())
        .then(|| {
            (
                u32::try_from(attrs.width).ok(),
                u32::try_from(attrs.height).ok(),
            )
        })
        .and_then(|(w, h)| Some((w?, h?)))
}

/// Janelas DOCK do processo de `class` (comparação sem caixa no `WM_CLASS`)
/// com os dois lados até `max_side` px (`None` = qualquer tamanho).
fn dock_windows_of_class(conn: &Connection, class: &str, max_side: Option<u32>) -> Vec<u64> {
    let ids = conn
        .property(conn.root(), conn.atom("_NET_CLIENT_LIST"), 0, 4096)
        .map(|bytes| parse_longs(&bytes))
        .unwrap_or_default();
    let dock = conn.atom("_NET_WM_WINDOW_TYPE_DOCK");
    ids.into_iter()
        .filter(|id| {
            dock != 0 && property_longs(conn, *id, "_NET_WM_WINDOW_TYPE", 16).contains(&dock)
        })
        .filter(|id| {
            conn.property(*id as xlib::Window, conn.atom("WM_CLASS"), 0, 256)
                .map(|bytes| parse_wm_class(&bytes))
                .is_some_and(|(instance, name)| {
                    instance.eq_ignore_ascii_case(class) || name.eq_ignore_ascii_case(class)
                })
        })
        .filter(|id| {
            max_side.is_none_or(|max| {
                window_size(conn, *id).is_some_and(|(w, h)| w > 0 && h > 0 && w <= max && h <= max)
            })
        })
        .collect()
}

/// Torna transparentes (`_NET_WM_WINDOW_OPACITY = 0`, aplicado pelo
/// compositor) as janelas DOCK de `class` com até `max_side` px de lado.
/// Devolve os ids alterados. Reversível com [`clear_dock_opacity`].
pub fn make_small_docks_transparent(class: &str, max_side: u32) -> Result<Vec<u64>, String> {
    with_connection(|conn| {
        let atom = conn.atom("_NET_WM_WINDOW_OPACITY");
        if atom == 0 {
            return Err("Átomo _NET_WM_WINDOW_OPACITY indisponível.".to_owned());
        }
        let ids = dock_windows_of_class(conn, class, Some(max_side));
        let value: c_ulong = 0;
        let mut changed = Vec::with_capacity(ids.len());
        for id in ids {
            // SAFETY: conexão válida; `value` vive até o retorno do XChangeProperty.
            let (_, error) = unsafe {
                trapped(&conn.x, conn.display, || {
                    (conn.x.XChangeProperty)(
                        conn.display,
                        id as xlib::Window,
                        atom,
                        xlib::XA_CARDINAL,
                        32,
                        xlib::PropModeReplace,
                        std::ptr::from_ref(&value).cast(),
                        1,
                    )
                })
            };
            if error.is_none() {
                changed.push(id);
            }
        }
        // SAFETY: conexão válida.
        unsafe { (conn.x.XFlush)(conn.display) };
        Ok(changed)
    })
}

/// Remove a opacidade 0 que [`make_small_docks_transparent`] deixou em
/// qualquer janela DOCK de `class` (opacidade escolhida por outro meio, maior
/// que 0, fica). Devolve quantas janelas voltaram a aparecer.
pub fn clear_dock_opacity(class: &str) -> Result<usize, String> {
    with_connection(|conn| {
        let atom = conn.atom("_NET_WM_WINDOW_OPACITY");
        if atom == 0 {
            return Ok(0);
        }
        let mut cleared = 0;
        for id in dock_windows_of_class(conn, class, None) {
            if property_longs(conn, id, "_NET_WM_WINDOW_OPACITY", 1).first() != Some(&0) {
                continue;
            }
            // SAFETY: conexão válida.
            let (_, error) = unsafe {
                trapped(&conn.x, conn.display, || {
                    (conn.x.XDeleteProperty)(conn.display, id as xlib::Window, atom)
                })
            };
            if error.is_none() {
                cleared += 1;
            }
        }
        // SAFETY: conexão válida.
        unsafe { (conn.x.XFlush)(conn.display) };
        Ok(cleared)
    })
}

/// Traz a janela para a frente (e para a área de trabalho atual).
pub fn activate(id: u64) -> Result<(), String> {
    // origem 2 = pager/barra de tarefas: o KWin não nega o foco.
    with_connection(|conn| send_to_root(conn, id, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]))
}

/// Minimiza (ICCCM `WM_CHANGE_STATE` com `IconicState`).
pub fn minimize(id: u64) -> Result<(), String> {
    with_connection(|conn| send_to_root(conn, id, "WM_CHANGE_STATE", [3, 0, 0, 0, 0]))
}

/// Pede o fechamento da janela (o app pode perguntar antes, como num clique no X).
pub fn close(id: u64) -> Result<(), String> {
    with_connection(|conn| send_to_root(conn, id, "_NET_CLOSE_WINDOW", [0, 2, 0, 0, 0]))
}

/// Posição do ponteiro em coordenadas da tela virtual.
pub fn pointer_position() -> Option<(i32, i32)> {
    with_connection(|conn| {
        let mut root_ret: c_ulong = 0;
        let mut child_ret: c_ulong = 0;
        let (mut rx, mut ry, mut wx, mut wy): (c_int, c_int, c_int, c_int) = (0, 0, 0, 0);
        let mut mask: u32 = 0;
        // SAFETY: ponteiros de saída válidos; conexão travada pelo chamador.
        let (ok, error) = unsafe {
            trapped(&conn.x, conn.display, || {
                (conn.x.XQueryPointer)(
                    conn.display,
                    conn.root(),
                    &mut root_ret,
                    &mut child_ret,
                    &mut rx,
                    &mut ry,
                    &mut wx,
                    &mut wy,
                    &mut mask,
                )
            })
        };
        if ok == 0 || error.is_some() {
            return Err("XQueryPointer falhou.".to_owned());
        }
        Ok((rx, ry))
    })
    .ok()
}

/// Nome do executável de um PID (`/proc/<pid>/exe`), para casar com o `Exec=`.
pub fn exe_name_of(pid: u32) -> Option<String> {
    let target = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let name = target.file_name()?.to_str()?;
    // Binários apagados (atualização em curso) aparecem como "nome (deleted)".
    Some(name.trim_end_matches(" (deleted)").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATOMS: WmAtoms = WmAtoms {
        type_normal: 10,
        type_dialog: 11,
        type_utility: 12,
        type_dock: 13,
        type_desktop: 14,
        state_skip_taskbar: 20,
        state_hidden: 21,
    };

    #[test]
    fn parse_longs_reads_native_width_items() {
        let mut bytes = Vec::new();
        for value in [7u64, 0x0400_0001] {
            let raw = value.to_ne_bytes();
            bytes.extend_from_slice(&raw[..std::mem::size_of::<c_long>()]);
        }
        assert_eq!(parse_longs(&bytes), vec![7, 0x0400_0001]);
        assert!(parse_longs(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn wm_class_splits_instance_and_class() {
        assert_eq!(
            parse_wm_class(b"navigator\0Firefox\0"),
            ("navigator".to_owned(), "Firefox".to_owned())
        );
        assert_eq!(parse_wm_class(b"solo"), ("solo".to_owned(), String::new()));
        assert_eq!(parse_wm_class(b""), (String::new(), String::new()));
    }

    #[test]
    fn task_window_filter_follows_ewmh_rules() {
        // Sem tipo: janela comum.
        assert!(is_task_window(&[], &[], &ATOMS));
        assert!(is_task_window(&[10], &[], &ATOMS));
        assert!(is_task_window(&[11], &[], &ATOMS));
        // Barra/painel e desktop ficam de fora.
        assert!(!is_task_window(&[13], &[], &ATOMS));
        assert!(!is_task_window(&[14], &[], &ATOMS));
        // Tipos desconhecidos (menu, tooltip, notificação) também.
        assert!(!is_task_window(&[99], &[], &ATOMS));
        // SKIP_TASKBAR sempre exclui; HIDDEN (minimizada) continua listada.
        assert!(!is_task_window(&[10], &[20], &ATOMS));
        assert!(is_task_window(&[10], &[21], &ATOMS));
        // Tipo normal acompanhado de DOCK: DOCK vence.
        assert!(!is_task_window(&[10, 13], &[], &ATOMS));
    }

    /// Teste vivo no KDE/X11 com o painel já encolhido pelo Pulse: some com o
    /// ponto e devolve. Rode com
    /// `cargo test --lib live_small_dock_opacity -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_small_dock_opacity() {
        let ids = make_small_docks_transparent("plasmashell", 16).expect("opacidade");
        println!("transparentes: {ids:?}");
        assert!(!ids.is_empty());
        let cleared = clear_dock_opacity("plasmashell").expect("limpar");
        println!("restauradas: {cleared}");
        assert_eq!(cleared, ids.len());
    }
}
