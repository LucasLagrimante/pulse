//! Sessão do Pulse Alt+Tab: lista, seleção, janela do painel e coletas.
//!
//! Igual no Linux (X11) e no Windows; o que muda por sistema fica em `sys`
//! (`linux_sys`/`win_sys`): listar e ativar janelas, capturar miniaturas,
//! segurar o teclado e mostrar o painel sem roubar o foco.
//!
//! A captura de teclado da plataforma chama o [`Bridge`]; a interface chama os
//! comandos Tauri. Toda mudança de estado sai como `pulse://switcher-state`
//! para a janela `window-switcher`; miniaturas e métricas chegam depois, em
//! eventos próprios, sem segurar a abertura do painel.

use super::model::{self, Handler, KeyAction};
use super::sys;
use super::{proc_stats, thumbs, SwitcherStatus, WINDOW_LABEL};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/// Toque rápido (Alt+Tab e solta) troca sem mostrar o painel.
const SHOW_DELAY: Duration = Duration::from_millis(90);
const HISTORY_CAP: usize = 64;
const EVENT_STATE: &str = "pulse://switcher-state";
const EVENT_THUMBS: &str = "pulse://switcher-thumbs";
const EVENT_METRICS: &str = "pulse://switcher-metrics";

static APP: OnceLock<AppHandle> = OnceLock::new();
static STATUS: Mutex<Option<SwitcherStatus>> = Mutex::new(None);
static HISTORY: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static APPLY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwitcherWindow {
    pub id: u64,
    pub title: String,
    pub app_name: String,
    pub icon_url: Option<String>,
    pub pid: Option<u32>,
    pub minimized: bool,
    /// Era a janela ativa quando o painel abriu.
    pub current: bool,
    /// Área de trabalho (1, 2…) quando não é a atual; `None` = atual ou todas.
    pub other_desktop: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Alt pressionado: o teclado está com a captura da plataforma.
    Hold,
    /// Busca: o painel tem foco e o usuário digita.
    Search,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitcherState {
    pub open: bool,
    pub session_id: u64,
    pub mode: Mode,
    pub windows: Vec<SwitcherWindow>,
    pub selected: usize,
    pub columns: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitcherSnapshot {
    pub state: SwitcherState,
    pub thumbnails: Vec<thumbs::Thumbnail>,
    pub metrics: Vec<proc_stats::WindowMetrics>,
}

struct Session {
    id: u64,
    mode: Mode,
    windows: Vec<SwitcherWindow>,
    selected: usize,
    columns: usize,
    shown: bool,
    thumbnails: Vec<thumbs::Thumbnail>,
    metrics: Vec<proc_stats::WindowMetrics>,
}

impl Session {
    fn state(&self) -> SwitcherState {
        SwitcherState {
            open: true,
            session_id: self.id,
            mode: self.mode,
            windows: self.windows.clone(),
            selected: self.selected,
            columns: self.columns,
        }
    }
}

fn closed_state() -> SwitcherState {
    SwitcherState {
        open: false,
        session_id: GENERATION.load(Ordering::SeqCst),
        mode: Mode::Hold,
        windows: Vec::new(),
        selected: 0,
        columns: 1,
    }
}

fn app() -> Option<&'static AppHandle> {
    APP.get()
}

fn emit<P: Serialize + Clone>(event: &str, payload: P) {
    if let Some(app) = app() {
        let _ = app.emit_to(WINDOW_LABEL, event, payload);
    }
}

fn lock_session() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

fn emit_state(session: &Session) {
    emit(EVENT_STATE, session.state());
}

// ---------------------------------------------------------------------------
// Lista de janelas
// ---------------------------------------------------------------------------

fn build_windows() -> Vec<SwitcherWindow> {
    let history = HISTORY.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let windows = sys::build_windows(&history);
    let ids: Vec<u64> = windows.iter().map(|w| w.id).collect();
    thumbs::retain(&ids);
    windows
}

// ---------------------------------------------------------------------------
// Janela do painel
// ---------------------------------------------------------------------------

fn ensure_window(app: &AppHandle) -> Option<WebviewWindow> {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        return Some(window);
    }
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        WINDOW_LABEL,
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("Pulse Alt+Tab")
    .inner_size(560.0, 330.0)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .focused(false)
    .shadow(false);
    let built =
        crate::webview_memory::apply_shared_browser_args(sys::configure_builder(builder)).build();
    match built {
        Ok(window) => {
            sys::prepare(&window);
            Some(window)
        }
        Err(error) => {
            crate::debug::record_failure(
                "window_switcher_create",
                0,
                crate::debug::Failure::new("Não foi possível criar a janela do Pulse Alt+Tab")
                    .stage("webview_build")
                    .detail(error.to_string()),
            );
            None
        }
    }
}

/// Mostra centralizado no monitor do cursor, do tamanho exato da grade.
fn show_panel(session_id: u64) {
    let Some(app) = app() else {
        return;
    };
    let Some(window) = ensure_window(app) else {
        return;
    };
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let (area_pos, area_size, scale) = match monitor {
        Some(m) => {
            let area = m.work_area();
            (area.position, area.size, m.scale_factor())
        }
        None => (
            tauri::PhysicalPosition::new(0, 0),
            tauri::PhysicalSize::new(1920, 1080),
            1.0,
        ),
    };
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let max_w = (f64::from(area_size.width) / scale * 0.94) as u32;
    let max_h = (f64::from(area_size.height) / scale * 0.9) as u32;
    // Sem janela transparente (Windows), a janela é o próprio painel: sem a
    // folga da sombra em volta.
    let trim = if sys::TRANSPARENT {
        0
    } else {
        2 * model::SHADOW_MARGIN
    };

    let mode = {
        let mut guard = lock_session();
        let Some(session) = guard.as_mut().filter(|s| s.id == session_id) else {
            return;
        };
        let layout = model::layout_for(session.windows.len(), max_w + trim, max_h + trim);
        session.columns = layout.columns;
        session.shown = true;
        emit_state(session);
        let pw = (f64::from(layout.width.saturating_sub(trim)) * scale).round() as i32;
        let ph = (f64::from(layout.height.saturating_sub(trim)) * scale).round() as i32;
        let x = area_pos.x + (area_size.width as i32 - pw) / 2;
        let y = area_pos.y + (area_size.height as i32 - ph) / 2;
        sys::place(&window, x, y, pw.max(1), ph.max(1));
        session.mode
    };
    // Um quadro para o React trocar o conteúdo antes de mapear a janela.
    std::thread::sleep(Duration::from_millis(16));
    if !is_current(session_id) {
        return;
    }
    sys::show(&window);
    if mode == Mode::Search {
        sys::set_keyboard(&window, true);
    }
}

fn hide_panel() {
    emit(EVENT_STATE, closed_state());
    if let Some(window) = app().and_then(|a| a.get_webview_window(WINDOW_LABEL)) {
        sys::set_keyboard(&window, false);
        sys::hide(&window);
    }
}

fn is_current(session_id: u64) -> bool {
    lock_session().as_ref().is_some_and(|s| s.id == session_id)
}

// ---------------------------------------------------------------------------
// Ciclo da sessão
// ---------------------------------------------------------------------------

fn begin(reverse: bool, mode: Mode) -> bool {
    let windows = build_windows();
    if windows.is_empty() {
        return false;
    }
    let id = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let ids: Vec<u64> = windows.iter().map(|w| w.id).collect();
    let selected = model::initial_selection(windows.len(), reverse);
    let pids: Vec<u32> = {
        let mut pids: Vec<u32> = windows.iter().filter_map(|w| w.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        pids
    };
    let cached = thumbs::cached_for(&ids);
    {
        let mut guard = lock_session();
        *guard = Some(Session {
            id,
            mode,
            windows,
            selected,
            columns: 1,
            shown: false,
            thumbnails: cached.clone(),
            metrics: Vec::new(),
        });
    }
    if !cached.is_empty() {
        emit(
            EVENT_THUMBS,
            ThumbsEvent {
                session_id: id,
                thumbnails: cached,
            },
        );
    }

    // Painel só depois do atraso (toque rápido não pisca nada); na busca, já.
    std::thread::spawn(move || {
        if mode == Mode::Hold {
            std::thread::sleep(SHOW_DELAY);
        }
        if lock_session()
            .as_ref()
            .is_some_and(|s| s.id == id && !s.shown)
        {
            show_panel(id);
        }
    });

    // Miniaturas: a selecionada primeiro, depois na ordem da lista.
    let mut capture_order = ids.clone();
    if selected < capture_order.len() {
        let first = capture_order.remove(selected);
        capture_order.insert(0, first);
    }
    std::thread::spawn(move || {
        sys::capture_all(
            &capture_order,
            || is_current(id),
            |thumb| {
                let mut guard = lock_session();
                let Some(session) = guard.as_mut().filter(|s| s.id == id) else {
                    return;
                };
                session.thumbnails.retain(|t| t.id != thumb.id);
                session.thumbnails.push(thumb.clone());
                emit(
                    EVENT_THUMBS,
                    ThumbsEvent {
                        session_id: id,
                        thumbnails: vec![thumb],
                    },
                );
            },
        );
    });

    // Memória já; CPU pela diferença de duas amostras.
    std::thread::spawn(move || {
        let deliver = |metrics: Vec<proc_stats::WindowMetrics>| {
            let mut guard = lock_session();
            let Some(session) = guard.as_mut().filter(|s| s.id == id) else {
                return false;
            };
            session.metrics = metrics.clone();
            emit(
                EVENT_METRICS,
                MetricsEvent {
                    session_id: id,
                    metrics,
                },
            );
            true
        };
        let first = proc_stats::sample(&pids);
        if !deliver(proc_stats::metrics(None, &first)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(400));
        if !is_current(id) {
            return;
        }
        let second = proc_stats::sample(&pids);
        deliver(proc_stats::metrics(Some(&first), &second));
    });
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ThumbsEvent {
    session_id: u64,
    thumbnails: Vec<thumbs::Thumbnail>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetricsEvent {
    session_id: u64,
    metrics: Vec<proc_stats::WindowMetrics>,
}

/// Encerra a sessão; com `target`, ativa a janela escolhida.
fn finish(target: Option<u64>) {
    let ended = lock_session().take();
    let Some(ended) = ended else {
        return;
    };
    if ended.mode == Mode::Hold {
        sys::release_keyboard();
    }
    if ended.shown {
        hide_panel();
    }
    if let Some(id) = target {
        // Depois que a captura soltar o teclado e o painel sair da frente.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            if let Err(error) = sys::activate(id) {
                crate::debug::record_failure(
                    "window_switcher_activate",
                    0,
                    crate::debug::Failure::new("Não foi possível ativar a janela escolhida")
                        .stage(sys::ACTIVATE_STAGE)
                        .detail(error),
                );
            }
        });
    }
}

fn selected_id() -> Option<u64> {
    lock_session()
        .as_ref()
        .and_then(|s| s.windows.get(s.selected).map(|w| w.id))
}

fn update(f: impl FnOnce(&mut Session)) {
    let mut guard = lock_session();
    if let Some(session) = guard.as_mut() {
        f(session);
        emit_state(session);
    }
}

fn close_window(window_id: u64) {
    if let Err(error) = sys::close(window_id) {
        crate::debug::record_failure(
            "window_switcher_close_window",
            0,
            crate::debug::Failure::new("Não foi possível pedir o fechamento da janela")
                .stage(sys::CLOSE_STAGE)
                .detail(error),
        );
        return;
    }
    let empty = {
        let mut guard = lock_session();
        let Some(session) = guard.as_mut() else {
            return;
        };
        session.windows.retain(|w| w.id != window_id);
        session.thumbnails.retain(|t| t.id != window_id);
        if session.selected >= session.windows.len() {
            session.selected = session.windows.len().saturating_sub(1);
        }
        emit_state(session);
        session.windows.is_empty()
    };
    if empty {
        finish(None);
    }
}

fn enter_search() {
    let shown = {
        let mut guard = lock_session();
        let Some(session) = guard.as_mut() else {
            return;
        };
        session.mode = Mode::Search;
        emit_state(session);
        session.shown
    };
    sys::release_keyboard();
    let Some(app) = app() else {
        return;
    };
    if !shown {
        let id = lock_session().as_ref().map(|s| s.id);
        if let Some(id) = id {
            std::thread::spawn(move || show_panel(id));
        }
    } else if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        sys::set_keyboard(&window, true);
    }
}

struct Bridge;

impl Handler for Bridge {
    fn begin(&self, reverse: bool) -> bool {
        if lock_session().is_some() {
            // Sessão de busca aberta: Alt+Tab de novo só avança a seleção.
            update(|s| {
                s.selected = model::step(s.selected, s.windows.len(), if reverse { -1 } else { 1 })
            });
            return false;
        }
        begin(reverse, Mode::Hold)
    }

    fn key(&self, action: KeyAction) {
        match action {
            KeyAction::Next => update(|s| s.selected = model::step(s.selected, s.windows.len(), 1)),
            KeyAction::Prev => {
                update(|s| s.selected = model::step(s.selected, s.windows.len(), -1))
            }
            KeyAction::RowDown => update(|s| {
                s.selected = model::step_row(s.selected, s.windows.len(), s.columns, true)
            }),
            KeyAction::RowUp => update(|s| {
                s.selected = model::step_row(s.selected, s.windows.len(), s.columns, false)
            }),
            KeyAction::Commit => finish(selected_id()),
            KeyAction::Cancel => finish(None),
            KeyAction::CloseSelected => {
                if let Some(id) = selected_id() {
                    close_window(id);
                }
            }
            KeyAction::Search => enter_search(),
            KeyAction::Ignore => {}
        }
    }

    fn alt_released(&self) {
        let hold = lock_session()
            .as_ref()
            .is_some_and(|s| s.mode == Mode::Hold);
        if hold {
            finish(selected_id());
        }
    }

    fn active_changed(&self, id: u64) {
        let mut history = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
        model::note_active(&mut history, id, HISTORY_CAP);
    }

    fn wants_keyboard(&self) -> bool {
        lock_session()
            .as_ref()
            .is_some_and(|s| s.mode == Mode::Hold)
    }
}

// ---------------------------------------------------------------------------
// Ligar / desligar
// ---------------------------------------------------------------------------

fn store_status(status: SwitcherStatus) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
}

fn base_status() -> SwitcherStatus {
    let reason = sys::unsupported_reason();
    SwitcherStatus {
        supported: reason.is_none(),
        unsupported_reason: reason,
        kde: sys::is_kde(),
        ..SwitcherStatus::default()
    }
}

pub fn status() -> SwitcherStatus {
    STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(base_status)
}

pub fn init(app: AppHandle) {
    let _ = APP.set(app);
    std::thread::Builder::new()
        .name("pulse-window-switcher-init".into())
        .spawn(|| {
            if crate::beta_features::load().window_switcher {
                // Depois do boot: o kglobalaccel e o KWin podem ainda subir.
                std::thread::sleep(Duration::from_millis(1200));
                let _ = apply(true);
            } else if sys::has_pending_backup() {
                // O Pulse caiu com o Alt+Tab do sistema tomado: devolve agora.
                let started = Instant::now();
                let result = sys::restore();
                crate::debug::record_result(
                    "window_switcher_restore_kde",
                    started.elapsed().as_millis(),
                    &result,
                    "Não foi possível devolver o Alt+Tab do KDE",
                );
            }
        })
        .ok();
}

pub fn apply(enabled: bool) -> Result<(), String> {
    let _guard = APPLY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let started = Instant::now();
    if !enabled {
        finish(None);
        sys::hotkey_stop();
        let restored = sys::restore();
        crate::debug::record_result(
            "window_switcher_disable",
            started.elapsed().as_millis(),
            &restored,
            "Não foi possível devolver o Alt+Tab do KDE",
        );
        let mut status = base_status();
        status.error = restored.as_ref().err().cloned();
        store_status(status);
        return restored;
    }

    let mut status = base_status();
    if let Some(reason) = status.unsupported_reason.clone() {
        status.error = Some(reason.clone());
        store_status(status);
        return Err(reason);
    }

    let fail = |stage: &str, error: String, mut status: SwitcherStatus| {
        crate::debug::record_failure(
            "window_switcher_enable",
            started.elapsed().as_millis(),
            crate::debug::Failure::new("Não foi possível ativar o Pulse Alt+Tab")
                .stage(stage)
                .detail(error.clone()),
        );
        status.error = Some(error.clone());
        store_status(status);
        Err(error)
    };

    status.kde_released = match sys::take_over() {
        Ok(released) => released,
        Err(error) => return fail(sys::TAKEOVER_STAGE, error, status),
    };

    // Aquece o que a primeira abertura usaria (janela, nomes e ícones).
    if let Some(app) = app() {
        let _ = ensure_window(app);
    }
    sys::warm_up();

    if let Err(error) = sys::hotkey_start(Arc::new(Bridge)) {
        // Sem o atalho do Pulse, o do sistema volta: o usuário nunca fica sem Alt+Tab.
        let _ = sys::restore();
        status.kde_released = false;
        return fail(sys::HOTKEY_STAGE, error, status);
    }
    // Encerramento por sinal (pkill, logout) também devolve o atalho do sistema.
    sys::install_exit_guard(shutdown);
    status.active = true;
    status.shortcut_label = Some("Alt + Tab".to_owned());
    store_status(status);
    Ok(())
}

pub fn shutdown() {
    finish(None);
    sys::hotkey_stop();
    let _ = sys::restore();
}

// ---------------------------------------------------------------------------
// Comandos da interface
// ---------------------------------------------------------------------------

pub fn snapshot() -> SwitcherSnapshot {
    let guard = lock_session();
    match guard.as_ref() {
        Some(session) => SwitcherSnapshot {
            state: session.state(),
            thumbnails: session.thumbnails.clone(),
            metrics: session.metrics.clone(),
        },
        None => SwitcherSnapshot {
            state: closed_state(),
            thumbnails: Vec::new(),
            metrics: Vec::new(),
        },
    }
}

fn same_session(session_id: u64) -> bool {
    is_current(session_id)
}

pub fn select(session_id: u64, index: usize) {
    if !same_session(session_id) {
        return;
    }
    update(|s| {
        if index < s.windows.len() {
            s.selected = index;
        }
    });
}

pub fn commit(session_id: u64, window_id: u64) {
    if same_session(session_id) {
        finish(Some(window_id));
    }
}

/// `session_id` 0 = qualquer sessão (recuperação do `CrashBoundary`).
pub fn cancel(session_id: u64) {
    if session_id == 0 || same_session(session_id) {
        finish(None);
    }
}

pub fn close(session_id: u64, window_id: u64) {
    if same_session(session_id) {
        close_window(window_id);
    }
}

/// Abre em modo busca, sem Alt (botão da tela Beta ou comando externo).
pub fn open_search() -> Result<(), String> {
    if let Some(reason) = base_status().unsupported_reason {
        return Err(reason);
    }
    if lock_session().is_some() {
        enter_search();
        return Ok(());
    }
    if begin(false, Mode::Search) {
        Ok(())
    } else {
        Err("Nenhuma janela aberta para alternar.".into())
    }
}

/// O painel perdeu o foco na busca: fecha sem trocar de janela.
pub fn on_focus_lost() {
    let search = lock_session()
        .as_ref()
        .is_some_and(|s| s.mode == Mode::Search && s.shown);
    if search {
        finish(None);
    }
}
