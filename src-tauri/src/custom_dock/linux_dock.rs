//! Dock inferior do Pulse Shell no Linux (Beta).
//!
//! No Windows a Dock é Win32 + Direct2D; aqui é uma janela webview própria
//! (`shell-dock`), sem decoração e transparente, renderizada em React
//! (`ShellDock.tsx`), centralizada na base do monitor primário.
//!
//! - **X11**: a janela vira `_NET_WM_WINDOW_TYPE_DOCK` e, sem auto-ocultar, reserva
//!   a base da tela com `_NET_WM_STRUT_PARTIAL` (o topo continua reservado pela
//!   Barra Superior, outra janela). As janelas abertas vêm do EWMH
//!   (`linux_windows`), agrupadas por aplicativo (`.desktop` em `linux_apps`).
//! - **Auto-ocultar**: uma thread acompanha o ponteiro; encostar na borda inferior
//!   mostra a Dock e ela some ~600ms depois que o ponteiro sai.
//! - **Wayland**: sem protocolo para listar janelas de outros clientes nem reservar
//!   área; a Dock mostra só os apps fixados, sem reserva.

use super::linux_apps::{self, DesktopEntry};
use super::linux_panel;
use super::linux_topbar::{
    backend_from_display_type, clear_strut, monitor_rect, run_on_main_thread_blocking,
    DisplayBackend, ScreenRect,
};
use super::linux_windows::{self, TaskWindow};
use crate::beta_features::BetaFeaturesConfig;
use serde::Serialize;
use std::{
    collections::HashMap,
    ffi::c_ulong,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

pub const LABEL: &str = "shell-dock";
/// Mesmos valores de `src/shellDockModel.ts` (`DOCK_*`).
const PILL_PAD: f64 = 8.0;
const MARGIN_BOTTOM: f64 = 8.0;
const LABEL_HEIGHT: f64 = 28.0;
const MAGNIFY_HEADROOM: f64 = 0.6;
const INITIAL_WIDTH: f64 = 520.0;
const AUTOHIDE_DELAY: Duration = Duration::from_millis(600);
const AUTOHIDE_POLL: Duration = Duration::from_millis(80);

// ---------------------------------------------------------------------------
// Geometria e strut (puros)
// ---------------------------------------------------------------------------

/// Altura reservada na base: a pílula mais a margem, sem a folga de ampliação.
pub fn reserve_height(icon_size: u32) -> f64 {
    f64::from(icon_size) + 2.0 * PILL_PAD + MARGIN_BOTTOM
}

/// Altura lógica da janela: reserva + folga da ampliação + espaço do rótulo.
pub fn window_height(icon_size: u32, magnification: bool) -> f64 {
    let headroom = if magnification {
        (f64::from(icon_size) * MAGNIFY_HEADROOM).round()
    } else {
        0.0
    };
    reserve_height(icon_size) + headroom + LABEL_HEIGHT
}

/// Canto superior esquerdo da janela: centralizada na base do monitor.
pub fn dock_position(monitor: ScreenRect, width: u32, height: u32) -> (i32, i32) {
    let width = width.min(monitor.width);
    let height = height.min(monitor.height);
    let x = i64::from(monitor.x) + i64::from(monitor.width - width) / 2;
    let y = i64::from(monitor.y) + i64::from(monitor.height) - i64::from(height);
    (x as i32, y as i32)
}

/// `_NET_WM_STRUT_PARTIAL` para a base do monitor. O `bottom` conta a partir da
/// borda inferior da tela virtual (maior `y + altura` entre os monitores).
/// `None` quando outro monitor está abaixo deste na mesma faixa (o strut cobriria
/// aquele monitor inteiro) ou a geometria é inválida.
pub fn bottom_strut_partial(
    monitor: ScreenRect,
    all: &[ScreenRect],
    reserve: u32,
) -> Option<[c_ulong; 12]> {
    if monitor.width == 0 || reserve == 0 || monitor.x < 0 || monitor.y < 0 {
        return None;
    }
    let monitor_bottom = i64::from(monitor.y) + i64::from(monitor.height);
    let blocked = all.iter().any(|other| {
        *other != monitor
            && i64::from(other.y) + i64::from(other.height) > monitor_bottom
            && other.overlaps_horizontally(&monitor)
    });
    if blocked {
        return None;
    }
    let screen_bottom = all
        .iter()
        .map(|r| i64::from(r.y) + i64::from(r.height))
        .chain(std::iter::once(monitor_bottom))
        .max()
        .unwrap_or(monitor_bottom);
    let bottom = screen_bottom - monitor_bottom + i64::from(reserve);
    let mut values = [0 as c_ulong; 12];
    values[3] = bottom as c_ulong;
    values[10] = monitor.x as c_ulong;
    values[11] = (monitor.right() - 1) as c_ulong;
    Some(values)
}

// ---------------------------------------------------------------------------
// Auto-ocultar (máquina de estados pura)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoHide {
    pub visible: bool,
    outside_since: Option<Instant>,
}

impl AutoHide {
    pub fn new(visible: bool) -> Self {
        Self {
            visible,
            outside_since: None,
        }
    }

    /// Avança um passo. `Some(true)` = mostrar, `Some(false)` = esconder.
    /// `dock` é o retângulo físico da janela; `hold` (menu aberto) impede esconder.
    pub fn step(
        &mut self,
        pointer: (i32, i32),
        monitor: ScreenRect,
        dock: ScreenRect,
        now: Instant,
        hold: bool,
    ) -> Option<bool> {
        let (px, py) = pointer;
        let in_x = i64::from(px) >= i64::from(monitor.x) && i64::from(px) < monitor.right();
        let at_edge = in_x && i64::from(py) >= i64::from(monitor.y) + i64::from(monitor.height) - 1;
        if !self.visible {
            if at_edge {
                self.visible = true;
                self.outside_since = None;
                return Some(true);
            }
            return None;
        }
        let inside_dock = i64::from(px) >= i64::from(dock.x)
            && i64::from(px) < dock.right()
            && i64::from(py) >= i64::from(dock.y);
        if inside_dock || at_edge || hold {
            self.outside_since = None;
            return None;
        }
        let since = *self.outside_since.get_or_insert(now);
        if now.duration_since(since) >= AUTOHIDE_DELAY {
            self.visible = false;
            self.outside_since = None;
            return Some(false);
        }
        None
    }
}

/// Parte da janela que segura a Dock aberta: tudo menos a faixa do rótulo no
/// topo (transparente). Nunca fica com altura zero.
pub fn visible_band(dock: ScreenRect, label_px: u32) -> ScreenRect {
    let cut = label_px.min(dock.height.saturating_sub(1));
    ScreenRect {
        x: dock.x,
        y: dock.y.saturating_add(i32::try_from(cut).unwrap_or(0)),
        width: dock.width,
        height: dock.height - cut,
    }
}

// ---------------------------------------------------------------------------
// Itens da Dock (puros)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockItem {
    /// Identificador estável: caminho do `.desktop` (minúsculo) ou `class:<wm_class>`.
    pub key: String,
    pub name: String,
    /// Dica: título da janela quando há uma só, senão o nome do app.
    pub title: String,
    pub icon_id: Option<String>,
    /// Caminho do `.desktop` (para lançar e fixar); `None` em janelas sem entrada.
    pub desktop_path: Option<String>,
    pub pinned: bool,
    pub running: bool,
    pub active: bool,
    pub minimized: bool,
    pub window_count: usize,
    pub window_ids: Vec<u64>,
    /// Ações nativas do `.desktop` (só para o menu de contexto; fora do snapshot).
    #[serde(skip)]
    pub app_actions: Vec<String>,
}

struct Group {
    key: String,
    entry: Option<DesktopEntry>,
    class: String,
    windows: Vec<TaskWindow>,
}

fn window_class(window: &TaskWindow) -> String {
    let class = if window.class_name.trim().is_empty() {
        &window.class_instance
    } else {
        &window.class_name
    };
    class.trim().to_lowercase()
}

/// Agrupa janelas por aplicativo e monta a lista final: fixados (na ordem
/// configurada), depois os abertos não fixados (ordem salva, senão por idade).
pub fn build_items(
    windows: &[TaskWindow],
    entries: &[DesktopEntry],
    exe_of: &dyn Fn(u32) -> Option<String>,
    entry_of_path: &dyn Fn(&str) -> Option<DesktopEntry>,
    pinned: &[String],
    unpinned_order: &[String],
) -> Vec<DockItem> {
    let mut groups: Vec<Group> = Vec::new();
    for window in windows {
        let exe = window.pid.and_then(exe_of);
        let entry = linux_apps::match_entry(
            entries,
            &window.class_instance,
            &window.class_name,
            exe.as_deref(),
        )
        .cloned();
        let class = window_class(window);
        let key = match &entry {
            Some(e) => e.path.to_lowercase(),
            None => format!("class:{class}"),
        };
        match groups.iter_mut().find(|g| g.key == key) {
            Some(group) => group.windows.push(window.clone()),
            None => groups.push(Group {
                key,
                entry,
                class,
                windows: vec![window.clone()],
            }),
        }
    }

    let make = |group: Option<&Group>,
                entry: Option<DesktopEntry>,
                key: String,
                path: Option<String>,
                pinned: bool,
                fallback_name: String| {
        let windows: &[TaskWindow] = group.map(|g| g.windows.as_slice()).unwrap_or(&[]);
        let name = entry
            .as_ref()
            .map(|e| e.name.clone())
            .unwrap_or(fallback_name);
        let icon_id = entry
            .as_ref()
            .and_then(|e| e.icon.clone())
            .or_else(|| group.map(|g| format!("class:{}", g.class)));
        let title = match windows {
            [only] if !only.title.is_empty() => only.title.clone(),
            _ => name.clone(),
        };
        DockItem {
            key,
            name,
            title,
            icon_id,
            desktop_path: path,
            pinned,
            running: !windows.is_empty(),
            active: windows.iter().any(|w| w.active && !w.minimized),
            minimized: !windows.is_empty() && windows.iter().all(|w| w.minimized),
            window_count: windows.len(),
            window_ids: windows.iter().map(|w| w.id).collect(),
            app_actions: entry
                .as_ref()
                .map(|e| e.actions.iter().map(|a| a.name.clone()).collect())
                .unwrap_or_default(),
        }
    };

    let mut items = Vec::new();
    let mut used = std::collections::HashSet::new();
    for path in pinned {
        let lower = path.to_lowercase();
        let entry = entry_of_path(path);
        let group = groups.iter().find(|g| g.key == lower);
        if group.is_some() {
            used.insert(lower.clone());
        }
        let stem = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(path)
            .to_owned();
        items.push(make(group, entry, lower, Some(path.clone()), true, stem));
    }

    let mut rest: Vec<&Group> = groups.iter().filter(|g| !used.contains(&g.key)).collect();
    rest.sort_by_key(|g| {
        let order = unpinned_order
            .iter()
            .position(|k| *k == g.key)
            .unwrap_or(usize::MAX);
        let age = g.windows.iter().map(|w| w.id).min().unwrap_or(u64::MAX);
        (order, age)
    });
    for group in rest {
        let fallback = group
            .windows
            .first()
            .map(|w| {
                if w.class_name.is_empty() {
                    w.class_instance.clone()
                } else {
                    w.class_name.clone()
                }
            })
            .unwrap_or_default();
        let path = group.entry.as_ref().map(|e| e.path.clone());
        items.push(make(
            Some(group),
            group.entry.clone(),
            group.key.clone(),
            path,
            false,
            fallback,
        ));
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    Launch,
    Activate(u64),
    Minimize(u64),
}

/// Clique no ícone: abre se não há janela; com uma, alterna (minimiza se já
/// estiver em foco); com várias, cicla para a próxima a partir da ativa.
pub fn click_action(windows: &[(u64, bool, bool)]) -> ClickAction {
    match windows {
        [] => ClickAction::Launch,
        [(id, active, minimized)] => {
            if *active && !*minimized {
                ClickAction::Minimize(*id)
            } else {
                ClickAction::Activate(*id)
            }
        }
        many => {
            let focused = many
                .iter()
                .position(|(_, active, minimized)| *active && !*minimized);
            match focused {
                Some(index) => ClickAction::Activate(many[(index + 1) % many.len()].0),
                None => ClickAction::Activate(many[0].0),
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Launch,
    TogglePin,
    Close,
    /// Ação nativa do app: índice em `DesktopEntry::actions`.
    App(usize),
}

/// Máximo de ações nativas no menu (Chrome/VS Code declaram 2–3; evita listas gigantes).
pub const MAX_APP_ACTIONS: usize = 8;

/// Entradas do menu de contexto (rótulo, ação) para um item: primeiro as ações
/// nativas do app (como a jump list do Windows), depois as da Dock.
pub fn context_menu_model(item: &DockItem) -> Vec<(String, MenuAction)> {
    let mut menu = Vec::new();
    let can_launch = item.desktop_path.is_some();
    let launch_label = if item.running { "Nova janela" } else { "Abrir" };
    if can_launch {
        for (index, name) in item.app_actions.iter().enumerate() {
            // "Nova janela" do próprio app repetiria a entrada da Dock.
            if name.trim().eq_ignore_ascii_case(launch_label)
                || name.trim().eq_ignore_ascii_case("Nova janela")
            {
                continue;
            }
            if menu.len() >= MAX_APP_ACTIONS {
                break;
            }
            menu.push((name.clone(), MenuAction::App(index)));
        }
    }
    if can_launch {
        menu.push((launch_label.to_owned(), MenuAction::Launch));
    }
    if can_launch {
        let label = if item.pinned {
            "Desafixar da Dock"
        } else {
            "Fixar na Dock"
        };
        menu.push((label.to_owned(), MenuAction::TogglePin));
    }
    if item.running {
        let label = if item.window_count > 1 {
            "Fechar todas as janelas"
        } else {
            "Fechar janela"
        };
        menu.push((label.to_owned(), MenuAction::Close));
    }
    menu
}

// ---------------------------------------------------------------------------
// Estado da janela
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    pub reserve: f64,
}

/// Região da janela que recebe cliques. O resto da janela (folga transparente da
/// ampliação, do rótulo e do menu) deixa o clique passar para o app que está atrás.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    /// Só a pílula (repouso).
    Pill,
    /// Ponteiro sobre a pílula: largura toda e folga da ampliação (sem o rótulo).
    Expanded,
    /// Menu de contexto aberto: a janela inteira.
    Full,
}

impl InputMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pill" => Some(Self::Pill),
            "expanded" => Some(Self::Expanded),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

/// Retângulo de entrada (x, y, largura, altura) em px lógicos dentro da janela.
pub fn input_rect(layout: Layout, pill_width: f64, mode: InputMode) -> (f64, f64, f64, f64) {
    let width = layout.width.max(1.0);
    let height = layout.height.max(1.0);
    let reserve = layout.reserve.clamp(1.0, height);
    match mode {
        InputMode::Full => (0.0, 0.0, width, height),
        InputMode::Expanded => {
            let h = (height - LABEL_HEIGHT).max(reserve).min(height);
            (0.0, height - h, width, h)
        }
        InputMode::Pill => {
            let w = pill_width.clamp(1.0, width);
            ((width - w) / 2.0, height - reserve, w, reserve)
        }
    }
}

struct DockState {
    input_mode: InputMode,
    pill_width: f64,
    backend: DisplayBackend,
    strut_reserved: bool,
    last_error: Option<String>,
    layout: Option<Layout>,
}

fn state() -> &'static Mutex<DockState> {
    static STATE: OnceLock<Mutex<DockState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(DockState {
            input_mode: InputMode::Pill,
            pill_width: INITIAL_WIDTH,
            backend: DisplayBackend::Unknown,
            strut_reserved: false,
            last_error: None,
            layout: None,
        })
    })
}

static GENERATION: AtomicU64 = AtomicU64::new(0);
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static ITEM_COUNT: AtomicUsize = AtomicUsize::new(0);

pub fn is_running(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some()
}

pub fn item_count() -> usize {
    ITEM_COUNT.load(Ordering::Relaxed)
}

pub fn last_error() -> Option<String> {
    state().lock().ok().and_then(|s| s.last_error.clone())
}

pub fn backend() -> DisplayBackend {
    state()
        .lock()
        .map(|s| s.backend)
        .unwrap_or(DisplayBackend::Unknown)
}

fn record_error(message: Option<String>) {
    if let Ok(mut s) = state().lock() {
        s.last_error = message;
    }
}

struct MonitorInfo {
    primary: ScreenRect,
    all: Vec<ScreenRect>,
    scale: f64,
}

fn primary_monitor(app: &AppHandle) -> Result<MonitorInfo, String> {
    let monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| {
            app.available_monitors()
                .ok()
                .and_then(|list| list.into_iter().next())
        })
        .ok_or_else(|| "Nenhum monitor disponível para posicionar a Dock.".to_owned())?;
    let all = app
        .available_monitors()
        .map(|list| list.iter().map(monitor_rect).collect())
        .unwrap_or_default();
    Ok(MonitorInfo {
        primary: monitor_rect(&monitor),
        all,
        scale: monitor.scale_factor(),
    })
}

fn safe_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

fn to_physical(css: f64, scale: f64) -> u32 {
    (css * scale).round().max(1.0) as u32
}

/// Liga, reposiciona ou desliga a Dock conforme `custom_dock`. Nunca chame na
/// thread principal do GTK: espera o despacho nela por até 3s.
pub fn apply_config(app: &AppHandle, config: &BetaFeaturesConfig) -> Result<(), String> {
    if !config.custom_dock {
        stop(app);
        return Ok(());
    }
    let result = start_or_refresh(app, config);
    record_error(result.as_ref().err().cloned());
    result
}

fn current_layout(config: &BetaFeaturesConfig) -> Layout {
    let stored = state().lock().ok().and_then(|s| s.layout);
    let height = window_height(config.dock_icon_size, config.dock_magnification);
    let reserve = reserve_height(config.dock_icon_size);
    match stored {
        // A largura vem do conteúdo; a altura sempre acompanha as opções salvas.
        Some(layout) => Layout {
            width: layout.width,
            height,
            reserve,
        },
        None => Layout {
            width: INITIAL_WIDTH,
            height,
            reserve,
        },
    }
}

fn start_or_refresh(app: &AppHandle, config: &BetaFeaturesConfig) -> Result<(), String> {
    let monitor = primary_monitor(app)?;
    let scale = safe_scale(monitor.scale);
    let layout = current_layout(config);
    if let Ok(mut s) = state().lock() {
        s.layout = Some(layout);
    }
    let window = ensure_window(app)?;
    let (strut, _) = place_window(&window, &monitor, scale, layout, config.dock_auto_hide);

    let backend = run_on_main_thread_blocking(app, {
        let window = window.clone();
        move || configure_native_window(&window, strut)
    })??;
    if let Ok(mut s) = state().lock() {
        s.backend = backend;
        s.strut_reserved = backend == DisplayBackend::X11 && strut.is_some();
    }
    // Segunda passada: o WM pode ignorar a posição antes do map.
    let first_show = !window.is_visible().unwrap_or(false);
    if !config.dock_auto_hide || first_show {
        window
            .show()
            .map_err(|err| format!("Não foi possível exibir a Dock: {err}"))?;
    }
    place_window(&window, &monitor, scale, layout, config.dock_auto_hide);
    apply_input_shape(app, &window);

    if config.dock_auto_hide {
        spawn_autohide(app.clone());
    } else {
        GENERATION.fetch_add(1, Ordering::SeqCst);
    }
    Ok(())
}

/// Aplica tamanho e posição; devolve o strut calculado para o layout.
fn place_window(
    window: &tauri::WebviewWindow,
    monitor: &MonitorInfo,
    scale: f64,
    layout: Layout,
    auto_hide: bool,
) -> (Option<[c_ulong; 12]>, ScreenRect) {
    let width = to_physical(layout.width, scale).min(monitor.primary.width.max(1));
    let height = to_physical(layout.height, scale).min(monitor.primary.height.max(1));
    let (x, y) = dock_position(monitor.primary, width, height);
    let _ = window.set_size(tauri::Size::Physical(tauri::PhysicalSize::new(
        width, height,
    )));
    let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
        x, y,
    )));
    let strut = if auto_hide {
        None
    } else {
        bottom_strut_partial(
            monitor.primary,
            &monitor.all,
            to_physical(layout.reserve, scale),
        )
    };
    (
        strut,
        ScreenRect {
            x,
            y,
            width,
            height,
        },
    )
}

fn ensure_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    crate::webview_memory::apply_shared_browser_args(
        tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("index.html".into()))
            .title("Pulse — Dock")
            .inner_size(INITIAL_WIDTH, 120.0)
            .decorations(false)
            .transparent(true)
            // Mesmo motivo da Barra Superior: `resizable(false)` fixaria o tamanho natural.
            .resizable(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible_on_all_workspaces(true)
            .focused(false)
            .visible(false)
            .shadow(false),
    )
    .build()
    .map_err(|err| format!("Não foi possível criar a janela da Dock: {err}"))
}

/// Tipo DOCK + strut (X11). Roda na thread principal do GTK.
fn configure_native_window(
    window: &tauri::WebviewWindow,
    strut: Option<[c_ulong; 12]>,
) -> Result<DisplayBackend, String> {
    use gtk::prelude::*;

    let gtk_window = window
        .gtk_window()
        .map_err(|err| format!("Janela GTK da Dock indisponível: {err}"))?;
    let backend =
        backend_from_display_type(gtk::prelude::WidgetExt::display(&gtk_window).type_().name());

    gtk_window.set_skip_taskbar_hint(true);
    gtk_window.set_skip_pager_hint(true);
    gtk_window.set_keep_above(true);
    // A Dock nunca rouba o foco do app em uso: o clique só ativa a janela alvo.
    gtk_window.set_accept_focus(false);
    gtk_window.set_focus_on_map(false);

    if backend != DisplayBackend::X11 {
        return Ok(backend);
    }
    if !gtk_window.is_visible() {
        gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Dock);
    }
    gtk_window.realize();
    let Some(gdk_window) = gtk_window.window() else {
        return Err("Janela X11 da Dock não foi realizada.".to_owned());
    };
    apply_strut(&gdk_window, strut);
    Ok(backend)
}

fn apply_strut(gdk_window: &gtk::gdk::Window, strut: Option<[c_ulong; 12]>) {
    match strut {
        Some(values) => {
            let cardinal = gtk::gdk::Atom::intern("CARDINAL");
            gtk::gdk::property_change(
                gdk_window,
                &gtk::gdk::Atom::intern("_NET_WM_STRUT_PARTIAL"),
                &cardinal,
                32,
                gtk::gdk::PropMode::Replace,
                gtk::gdk::ChangeData::ULongs(&values),
            );
            gtk::gdk::property_change(
                gdk_window,
                &gtk::gdk::Atom::intern("_NET_WM_STRUT"),
                &cardinal,
                32,
                gtk::gdk::PropMode::Replace,
                gtk::gdk::ChangeData::ULongs(&values[..4]),
            );
        }
        None => clear_strut(gdk_window),
    }
}

/// Remove a reserva de área e destrói a janela da Dock.
pub fn stop(app: &AppHandle) {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let reserved = state().lock().map(|s| s.strut_reserved).unwrap_or(false);
    if reserved {
        let target = window.clone();
        let _ = run_on_main_thread_blocking(app, move || {
            use gtk::prelude::*;
            if let Some(gdk_window) = target.gtk_window().ok().and_then(|w| w.window()) {
                clear_strut(&gdk_window);
            }
        });
    }
    let _ = window.destroy();
    if let Ok(mut s) = state().lock() {
        s.strut_reserved = false;
        s.last_error = None;
        s.layout = None;
    }
    ITEM_COUNT.store(0, Ordering::Relaxed);
}

/// O frontend informa o tamanho do conteúdo (px CSS); a janela acompanha e
/// continua centralizada na base.
pub fn set_layout(
    app: &AppHandle,
    width: f64,
    height: f64,
    reserve: f64,
    pill_width: f64,
    menu_open: bool,
) -> Result<(), String> {
    if !(width.is_finite() && height.is_finite() && reserve.is_finite() && pill_width.is_finite())
        || width < 40.0
        || height < 20.0
        || width > 8192.0
        || height > 1024.0
    {
        return Err("Tamanho da Dock inválido.".to_owned());
    }
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    let config = crate::beta_features::load();
    let layout = Layout {
        width,
        height,
        reserve: reserve.clamp(1.0, height),
    };
    MENU_OPEN.store(menu_open, Ordering::SeqCst);
    if let Ok(mut s) = state().lock() {
        s.layout = Some(layout);
        s.pill_width = pill_width.clamp(1.0, width);
        if menu_open {
            s.input_mode = InputMode::Full;
        } else if s.input_mode == InputMode::Full {
            s.input_mode = InputMode::Pill;
        }
    }
    let monitor = primary_monitor(app)?;
    let scale = safe_scale(monitor.scale);
    let (strut, _) = place_window(&window, &monitor, scale, layout, config.dock_auto_hide);
    apply_input_shape(app, &window);
    if backend() == DisplayBackend::X11 {
        let target = window.clone();
        let _ = run_on_main_thread_blocking(app, move || {
            use gtk::prelude::*;
            if let Some(gdk_window) = target.gtk_window().ok().and_then(|w| w.window()) {
                apply_strut(&gdk_window, strut);
            }
        });
        if let Ok(mut s) = state().lock() {
            s.strut_reserved = strut.is_some();
        }
    }
    Ok(())
}

fn spawn_autohide(app: AppHandle) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = std::thread::Builder::new()
        .name("pulse-dock-autohide".to_owned())
        .spawn(move || {
            let mut machine = AutoHide::new(true);
            while GENERATION.load(Ordering::SeqCst) == generation {
                std::thread::sleep(AUTOHIDE_POLL);
                let Some(window) = app.get_webview_window(LABEL) else {
                    break;
                };
                let Some(pointer) = linux_windows::pointer_position() else {
                    continue;
                };
                let Ok(monitor) = primary_monitor(&app) else {
                    continue;
                };
                let dock = match (window.outer_position(), window.outer_size()) {
                    (Ok(pos), Ok(size)) => ScreenRect {
                        x: pos.x,
                        y: pos.y,
                        width: size.width,
                        height: size.height,
                    },
                    _ => continue,
                };
                // A faixa do rótulo no topo da janela é transparente: com o
                // cursor ali a Dock não deve continuar aberta.
                let band = visible_band(dock, to_physical(LABEL_HEIGHT, safe_scale(monitor.scale)));
                // Depois de escondida a posição continua válida (hide não move).
                let hold = MENU_OPEN.load(Ordering::SeqCst);
                match machine.step(pointer, monitor.primary, band, Instant::now(), hold) {
                    Some(true) => {
                        let _ = window.show();
                        let _ = window.set_position(tauri::Position::Physical(
                            tauri::PhysicalPosition::new(dock.x, dock.y),
                        ));
                    }
                    Some(false) => {
                        let _ = window.hide();
                    }
                    None => {}
                }
            }
        });
}

// ---------------------------------------------------------------------------
// Dados para o frontend
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShellDockSnapshot {
    pub supported: bool,
    pub theme: String,
    pub icon_size: u32,
    pub magnification: bool,
    pub auto_hide: bool,
    /// Sessão Wayland: sem janelas de outros apps, só os fixados.
    pub windows_unavailable: bool,
    pub items: Vec<DockItem>,
    /// Widgets ligados (`media`, `system`, `clock`, `downloads`, `trash`); as
    /// leituras vêm de `get_shell_dock_widgets`.
    pub widgets: Vec<String>,
}

fn wayland() -> bool {
    backend() == DisplayBackend::Wayland || crate::assistant::x11::wayland_session()
}

/// Itens atuais da Dock a partir das janelas e da configuração.
pub fn current_items(config: &BetaFeaturesConfig, force_entries: bool) -> Vec<DockItem> {
    let entries = linux_apps::installed_entries(force_entries);
    let windows = if wayland() {
        Vec::new()
    } else {
        linux_windows::list_task_windows().unwrap_or_default()
    };
    let exe_cache: Mutex<HashMap<u32, Option<String>>> = Mutex::new(HashMap::new());
    let exe_of = |pid: u32| -> Option<String> {
        let mut cache = exe_cache.lock().ok()?;
        cache
            .entry(pid)
            .or_insert_with(|| linux_windows::exe_name_of(pid))
            .clone()
    };
    let entry_of_path = |path: &str| linux_apps::entry_for_path(&entries, path);
    build_items(
        &windows,
        &entries,
        &exe_of,
        &entry_of_path,
        &config.dock_pinned_apps,
        &config.dock_unpinned_order,
    )
}

pub fn collect_snapshot() -> ShellDockSnapshot {
    let config = crate::beta_features::load();
    let items = current_items(&config, false);
    ITEM_COUNT.store(items.len(), Ordering::Relaxed);
    ShellDockSnapshot {
        supported: true,
        theme: config.dock_theme.clone(),
        icon_size: config.dock_icon_size,
        magnification: config.dock_magnification,
        auto_hide: config.dock_auto_hide,
        windows_unavailable: wayland(),
        items,
        widgets: config.dock_widgets.clone(),
    }
}

/// Candidatos da aba Pulse Shell: apps abertos primeiro, depois os instalados.
pub fn list_candidates() -> Vec<super::DockAppCandidate> {
    let config = crate::beta_features::load();
    let items = current_items(&config, true);
    let entries = linux_apps::installed_entries(false);
    build_candidates(&items, &entries, &config.dock_pinned_apps)
}

pub fn build_candidates(
    items: &[DockItem],
    entries: &[DesktopEntry],
    pinned: &[String],
) -> Vec<super::DockAppCandidate> {
    const MAX_INSTALLED: usize = 150;
    let is_pinned = |path: &str| pinned.iter().any(|p| p.eq_ignore_ascii_case(path));
    let mut out: Vec<super::DockAppCandidate> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in items.iter().filter(|i| i.running) {
        let Some(path) = item.desktop_path.as_ref() else {
            continue;
        };
        if seen.insert(path.to_lowercase()) {
            out.push(super::DockAppCandidate {
                name: item.name.clone(),
                exe_path: path.clone(),
                is_pinned: is_pinned(path),
                is_running: true,
            });
        }
    }
    let mut installed: Vec<&DesktopEntry> = entries
        .iter()
        .filter(|e| !e.no_display && !seen.contains(&e.path.to_lowercase()))
        .collect();
    installed.sort_by_key(|e| e.name.to_lowercase());
    let mut names = std::collections::HashSet::new();
    for entry in installed {
        if out.len() >= MAX_INSTALLED + items.len() {
            break;
        }
        // Mesmo nome em pastas diferentes (sistema/flatpak): mostra só o primeiro.
        if !names.insert(entry.name.to_lowercase()) && !is_pinned(&entry.path) {
            continue;
        }
        out.push(super::DockAppCandidate {
            name: entry.name.clone(),
            exe_path: entry.path.clone(),
            is_pinned: is_pinned(&entry.path),
            is_running: false,
        });
    }
    // Fixados primeiro, depois abertos, depois o resto (estável).
    out.sort_by_key(|c| (!c.is_pinned, !c.is_running));
    out
}

pub fn icons_for(ids: Vec<String>) -> HashMap<String, Option<String>> {
    ids.into_iter()
        .take(64)
        .map(|id| {
            let url = linux_apps::icon_for(&id);
            (id, url)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Ações
// ---------------------------------------------------------------------------

fn find_item(key: &str) -> Option<DockItem> {
    let config = crate::beta_features::load();
    current_items(&config, false)
        .into_iter()
        .find(|item| item.key == key)
}

/// Abre o aplicativo do `.desktop` (sem terminal anexado ao Pulse).
pub fn launch_desktop(path: &str) -> Result<(), String> {
    let entries = linux_apps::installed_entries(false);
    let entry = linux_apps::entry_for_path(&entries, path)
        .ok_or_else(|| format!("Atalho não encontrado: {path}"))?;
    spawn_exec(&entry.exec, entry.terminal, &entry.name)
}

/// Executa a ação nativa `index` do `.desktop` (ex.: "Nova janela anônima").
pub fn launch_desktop_action(path: &str, index: usize) -> Result<(), String> {
    let entries = linux_apps::installed_entries(false);
    let entry = linux_apps::entry_for_path(&entries, path)
        .ok_or_else(|| format!("Atalho não encontrado: {path}"))?;
    let action = entry
        .actions
        .get(index)
        .ok_or_else(|| format!("Ação indisponível em {}.", entry.name))?;
    spawn_exec(&action.exec, entry.terminal, &action.name)
}

fn spawn_exec(exec: &str, terminal: bool, name: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut argv = linux_apps::exec_argv(exec);
    if terminal {
        argv.splice(0..0, ["x-terminal-emulator".to_owned(), "-e".to_owned()]);
    }
    if argv.is_empty() {
        return Err(format!("Comando vazio em {name}."));
    }
    let program = argv.remove(0);
    let mut child = std::process::Command::new(&program)
        .args(&argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("Falha ao iniciar '{program}': {e}"))?;
    // Colhe o status para não deixar zumbi enquanto o Pulse viver.
    let _ = std::thread::Builder::new()
        .name("pulse-dock-reap".to_owned())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

pub fn activate_item(key: &str) -> Result<(), String> {
    let item = find_item(key).ok_or_else(|| "Item da Dock não encontrado.".to_owned())?;
    let windows: Vec<(u64, bool, bool)> = if item.window_ids.len() == item.window_count {
        // `active`/`minimized` por janela vêm de uma leitura nova.
        linux_windows::list_task_windows()
            .unwrap_or_default()
            .into_iter()
            .filter(|w| item.window_ids.contains(&w.id))
            .map(|w| (w.id, w.active, w.minimized))
            .collect()
    } else {
        Vec::new()
    };
    match click_action(&windows) {
        ClickAction::Launch => match &item.desktop_path {
            Some(path) => launch_desktop(path),
            None => Err("Aplicativo sem atalho .desktop para abrir.".to_owned()),
        },
        ClickAction::Activate(id) => linux_windows::activate(id),
        ClickAction::Minimize(id) => linux_windows::minimize(id),
    }
}

pub fn close_item(key: &str) -> Result<(), String> {
    let item = find_item(key).ok_or_else(|| "Item da Dock não encontrado.".to_owned())?;
    let mut last = Ok(());
    for id in item.window_ids {
        if let Err(err) = linux_windows::close(id) {
            last = Err(err);
        }
    }
    last
}

pub fn toggle_pin(key: &str) -> Result<BetaFeaturesConfig, String> {
    let item = find_item(key).ok_or_else(|| "Item da Dock não encontrado.".to_owned())?;
    let path = item
        .desktop_path
        .ok_or_else(|| "Este aplicativo não tem atalho .desktop para fixar.".to_owned())?;
    let updated = crate::beta_features::toggle_pinned_app(&path)?;
    super::notify_config_changed(&updated);
    Ok(updated)
}

/// Nova ordem da Dock a partir das chaves na ordem em que ficaram após arrastar.
///
/// Devolve `(fixados, abertos não fixados)`: os fixados como caminhos originais
/// do `.desktop` (formato de `dock_pinned_apps`); fixados ausentes de `order`
/// mantêm a posição relativa no fim. Os abertos seguem `order` e depois as
/// chaves antigas de apps que não estão abertos agora (a ordem deles não se perde).
pub fn reordered_lists(
    items: &[DockItem],
    order: &[String],
    previous_unpinned: &[String],
) -> (Vec<String>, Vec<String>) {
    let pinned_path = |item: &DockItem| item.desktop_path.clone().filter(|_| item.pinned);
    let mut pinned: Vec<String> = Vec::new();
    let mut unpinned: Vec<String> = Vec::new();
    for key in order {
        let Some(item) = items.iter().find(|i| i.key == *key) else {
            continue;
        };
        match pinned_path(item) {
            Some(path) if !pinned.contains(&path) => pinned.push(path),
            Some(_) => {}
            None if !item.pinned && !unpinned.contains(&item.key) => {
                unpinned.push(item.key.clone())
            }
            None => {}
        }
    }
    for item in items {
        if let Some(path) = pinned_path(item) {
            if !pinned.contains(&path) {
                pinned.push(path);
            }
        }
    }
    for key in previous_unpinned {
        if !unpinned.contains(key) {
            unpinned.push(key.clone());
        }
    }
    (pinned, unpinned)
}

/// Grava a ordem dos ícones depois de arrastar na Dock.
pub fn reorder_items(order: &[String]) -> Result<BetaFeaturesConfig, String> {
    let config = crate::beta_features::load();
    let items = current_items(&config, false);
    let (pinned, unpinned) = reordered_lists(&items, order, &config.dock_unpinned_order);
    let updated = crate::beta_features::save_dock_order(pinned, unpinned)?;
    super::notify_config_changed(&updated);
    Ok(updated)
}

fn perform(action: MenuAction, key: &str) {
    let result = match action {
        MenuAction::Launch => find_item(key)
            .and_then(|i| i.desktop_path)
            .ok_or_else(|| "Aplicativo sem atalho .desktop.".to_owned())
            .and_then(|path| launch_desktop(&path)),
        MenuAction::TogglePin => toggle_pin(key).map(|_| ()),
        MenuAction::Close => close_item(key),
        MenuAction::App(index) => find_item(key)
            .and_then(|i| i.desktop_path)
            .ok_or_else(|| "Aplicativo sem atalho .desktop.".to_owned())
            .and_then(|path| launch_desktop_action(&path, index)),
    };
    if let Err(err) = result {
        crate::debug::record("custom_dock_menu_action", 0, Err(&err));
    }
}

/// Entrada do menu de contexto entregue ao frontend (renderizado em HTML dentro da
/// própria janela da Dock: um `gtk::Menu` aberto por IPC, sem evento de gatilho,
/// toma grab de ponteiro/teclado que pode não ser solto).
fn action_name(action: MenuAction) -> String {
    match action {
        MenuAction::Launch => "launch".to_owned(),
        MenuAction::TogglePin => "togglePin".to_owned(),
        MenuAction::Close => "close".to_owned(),
        MenuAction::App(index) => format!("app:{index}"),
    }
}

pub fn parse_action(name: &str) -> Option<MenuAction> {
    match name {
        "launch" => Some(MenuAction::Launch),
        "togglePin" => Some(MenuAction::TogglePin),
        "close" => Some(MenuAction::Close),
        _ => name
            .strip_prefix("app:")
            .and_then(|index| index.parse().ok())
            .map(MenuAction::App),
    }
}

/// Grupo visual da entrada: ações do app ficam separadas das da Dock.
fn action_group(action: MenuAction) -> &'static str {
    match action {
        MenuAction::App(_) => "app",
        _ => "dock",
    }
}

pub fn context_menu_entries(key: &str) -> Result<Vec<super::DockMenuEntry>, String> {
    let item = find_item(key).ok_or_else(|| "Item da Dock não encontrado.".to_owned())?;
    Ok(context_menu_model(&item)
        .into_iter()
        .map(|(label, action)| super::DockMenuEntry {
            label,
            action: action_name(action),
            group: action_group(action).to_owned(),
        })
        .collect())
}

pub fn run_menu_action(key: &str, action: &str) -> Result<(), String> {
    let action = parse_action(action).ok_or_else(|| "Ação de menu desconhecida.".to_owned())?;
    // Só ações que o modelo atual do item oferece.
    let item = find_item(key).ok_or_else(|| "Item da Dock não encontrado.".to_owned())?;
    if !context_menu_model(&item).iter().any(|(_, a)| *a == action) {
        return Err("Ação indisponível para este item.".to_owned());
    }
    perform(action, key);
    Ok(())
}

/// Troca a região de entrada (pílula / expandida) conforme o hover do frontend.
pub fn set_input_mode(app: &AppHandle, mode: InputMode) -> Result<(), String> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    if let Ok(mut s) = state().lock() {
        // Com o menu aberto a janela inteira fica ativa até o frontend fechá-lo.
        s.input_mode = if MENU_OPEN.load(Ordering::SeqCst) {
            InputMode::Full
        } else {
            mode
        };
    }
    apply_input_shape(app, &window);
    if mode == InputMode::Expanded {
        spawn_expanded_watch(app.clone());
    }
    Ok(())
}

static EXPANDED_WATCH: AtomicBool = AtomicBool::new(false);

/// O `mouseleave` do webview não chega quando o ponteiro sai por uma região sem
/// entrada: enquanto a região está expandida, o ponteiro é acompanhado aqui e a
/// região volta à pílula assim que ele sai da janela. Sem posição do ponteiro
/// (Wayland) a volta fica por conta do frontend.
fn spawn_expanded_watch(app: AppHandle) {
    if EXPANDED_WATCH.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("pulse-dock-input".to_owned())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(150));
                let Some(window) = app.get_webview_window(LABEL) else {
                    break;
                };
                let expanded = state()
                    .lock()
                    .map(|s| s.input_mode == InputMode::Expanded)
                    .unwrap_or(false);
                if !expanded {
                    break;
                }
                let Some((px, py)) = linux_windows::pointer_position() else {
                    break;
                };
                let (Ok(pos), Ok(size)) = (window.outer_position(), window.outer_size()) else {
                    break;
                };
                let inside = px >= pos.x
                    && py >= pos.y
                    && i64::from(px) < i64::from(pos.x) + i64::from(size.width)
                    && i64::from(py) < i64::from(pos.y) + i64::from(size.height);
                if inside {
                    continue;
                }
                if let Ok(mut s) = state().lock() {
                    if s.input_mode == InputMode::Expanded {
                        s.input_mode = InputMode::Pill;
                    }
                }
                apply_input_shape(&app, &window);
                break;
            }
            EXPANDED_WATCH.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        EXPANDED_WATCH.store(false, Ordering::SeqCst);
    }
}

/// Restringe os cliques à região visível (X11 e Wayland via GDK). Roda no GTK.
fn apply_input_shape(app: &AppHandle, window: &tauri::WebviewWindow) {
    let (layout, pill_width, mode) = match state().lock() {
        Ok(s) => match s.layout {
            Some(layout) => (layout, s.pill_width, s.input_mode),
            None => return,
        },
        Err(_) => return,
    };
    let (x, y, w, h) = input_rect(layout, pill_width, mode);
    let target = window.clone();
    let _ = app.run_on_main_thread(move || {
        use gtk::prelude::*;
        let Ok(gtk_window) = target.gtk_window() else {
            return;
        };
        let rect = gtk::cairo::RectangleInt::new(
            x.floor() as i32,
            y.floor() as i32,
            w.ceil() as i32,
            h.ceil() as i32,
        );
        let region = gtk::cairo::Region::create_rectangle(&rect);
        gtk_window.input_shape_combine_region(Some(&region));
    });
}

/// Estado do painel nativo e da Dock, para o status do Shell.
pub fn platform_note() -> String {
    let mut note = super::linux_topbar::platform_note();
    if let Some(panel) = linux_panel::note() {
        note.push(' ');
        note.push_str(&panel);
    }
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> ScreenRect {
        ScreenRect {
            x,
            y,
            width,
            height,
        }
    }

    fn win(id: u64, class: &str, title: &str, active: bool, minimized: bool) -> TaskWindow {
        TaskWindow {
            id,
            title: title.to_owned(),
            class_instance: class.to_owned(),
            class_name: class.to_owned(),
            pid: None,
            active,
            minimized,
        }
    }

    fn entry(path: &str, name: &str, class: &str) -> DesktopEntry {
        linux_apps::parse_desktop_file(
            path,
            &format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec={class} %U\nIcon={class}\nStartupWMClass={class}\n"
            ),
        )
        .expect("entry")
    }

    fn items(
        windows: &[TaskWindow],
        entries: &[DesktopEntry],
        pinned: &[&str],
        order: &[&str],
    ) -> Vec<DockItem> {
        let pinned: Vec<String> = pinned.iter().map(|s| (*s).to_owned()).collect();
        let order: Vec<String> = order.iter().map(|s| (*s).to_owned()).collect();
        build_items(
            windows,
            entries,
            &|_| None,
            &|path| entries.iter().find(|e| e.path == path).cloned(),
            &pinned,
            &order,
        )
    }

    #[test]
    fn geometry_follows_icon_size_and_magnification() {
        assert_eq!(reserve_height(48), 72.0);
        assert_eq!(window_height(48, false), 100.0);
        assert_eq!(window_height(48, true), 129.0);
    }

    #[test]
    fn dock_is_centered_on_the_bottom_of_the_monitor() {
        let monitor = rect(1920, 0, 2560, 1440);
        assert_eq!(dock_position(monitor, 600, 100), (1920 + 980, 1340));
        // Janela maior que o monitor é limitada a ele.
        assert_eq!(dock_position(rect(0, 0, 800, 600), 2000, 900), (0, 0));
    }

    #[test]
    fn bottom_strut_reserves_only_the_primary_columns() {
        let primary = rect(0, 0, 3440, 1440);
        let values = bottom_strut_partial(primary, &[primary], 72).expect("strut");
        assert_eq!(values, [0, 0, 0, 72, 0, 0, 0, 0, 0, 0, 0, 3439]);
    }

    #[test]
    fn bottom_strut_counts_from_the_bottom_of_the_virtual_screen() {
        let primary = rect(0, 0, 1920, 1080);
        let side = rect(1920, 0, 1920, 1440);
        let values = bottom_strut_partial(primary, &[primary, side], 72).expect("strut");
        // A tela virtual termina em 1440; o monitor primário em 1080.
        assert_eq!(values[3], 360 + 72);
        assert_eq!((values[10], values[11]), (0, 1919));
    }

    #[test]
    fn bottom_strut_is_skipped_when_another_monitor_is_below() {
        let top = rect(0, 0, 1920, 1080);
        let bottom = rect(0, 1080, 1920, 1080);
        assert!(bottom_strut_partial(top, &[top, bottom], 72).is_none());
        assert!(bottom_strut_partial(bottom, &[top, bottom], 72).is_some());
        assert!(bottom_strut_partial(rect(0, 0, 0, 10), &[], 72).is_none());
        assert!(bottom_strut_partial(top, &[top], 0).is_none());
        assert!(bottom_strut_partial(rect(-10, 0, 100, 100), &[], 72).is_none());
    }

    #[test]
    fn input_region_covers_only_the_visible_parts() {
        let layout = Layout {
            width: 400.0,
            height: 140.0,
            reserve: 72.0,
        };
        // Repouso: só a pílula, centralizada, colada na base.
        assert_eq!(
            input_rect(layout, 200.0, InputMode::Pill),
            (100.0, 68.0, 200.0, 72.0)
        );
        // Hover: largura toda e folga da ampliação, sem a faixa do rótulo no topo.
        assert_eq!(
            input_rect(layout, 200.0, InputMode::Expanded),
            (0.0, 28.0, 400.0, 112.0)
        );
        assert_eq!(
            input_rect(layout, 200.0, InputMode::Full),
            (0.0, 0.0, 400.0, 140.0)
        );
        // Pílula maior que a janela é limitada à janela.
        assert_eq!(input_rect(layout, 900.0, InputMode::Pill).2, 400.0);
        // Sem folga (altura == reserva) a região expandida não encolhe abaixo da reserva.
        let flat = Layout {
            width: 300.0,
            height: 72.0,
            reserve: 72.0,
        };
        assert_eq!(
            input_rect(flat, 100.0, InputMode::Expanded),
            (0.0, 0.0, 300.0, 72.0)
        );
    }

    #[test]
    fn menu_actions_round_trip_and_reject_unknown() {
        for action in [
            MenuAction::Launch,
            MenuAction::TogglePin,
            MenuAction::Close,
            MenuAction::App(0),
            MenuAction::App(7),
        ] {
            assert_eq!(parse_action(&action_name(action)), Some(action));
        }
        assert_eq!(parse_action("rm -rf"), None);
        assert_eq!(InputMode::parse("expanded"), Some(InputMode::Expanded));
        assert_eq!(InputMode::parse("x"), None);
    }

    #[test]
    fn pinned_items_come_first_then_running_by_age() {
        let files = entry("/a/files.desktop", "Arquivos", "files");
        let term = entry("/a/term.desktop", "Terminal", "term");
        let entries = vec![files.clone(), term.clone()];
        let windows = vec![
            win(30, "term", "bash", false, false),
            win(10, "mystery", "x", false, false),
            win(20, "files", "Home", true, false),
        ];
        let list = items(
            &windows,
            &entries,
            &["/a/term.desktop", "/a/ausente.desktop"],
            &[],
        );
        let names: Vec<&str> = list.iter().map(|i| i.name.as_str()).collect();
        // Fixados: Terminal (aberto) e o ausente (pelo nome do arquivo); depois por idade.
        assert_eq!(names, vec!["Terminal", "ausente", "mystery", "Arquivos"]);
        assert!(list[0].pinned && list[0].running);
        assert!(list[1].pinned && !list[1].running);
        assert!(!list[2].pinned && list[2].running);
        assert_eq!(list[3].desktop_path.as_deref(), Some("/a/files.desktop"));
        assert!(list[3].active);
    }

    #[test]
    fn windows_of_the_same_app_are_grouped_and_titled() {
        let files = entry("/a/files.desktop", "Arquivos", "files");
        let windows = vec![
            win(1, "files", "Home", false, false),
            win(2, "files", "Downloads", true, false),
        ];
        let list = items(&windows, std::slice::from_ref(&files), &[], &[]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].window_count, 2);
        assert_eq!(list[0].window_ids, vec![1, 2]);
        assert_eq!(list[0].title, "Arquivos");
        assert_eq!(list[0].icon_id.as_deref(), Some("files"));

        let single = items(&windows[..1], std::slice::from_ref(&files), &[], &[]);
        assert_eq!(single[0].title, "Home");
    }

    #[test]
    fn unpinned_order_overrides_age_and_unknown_apps_use_class_icon() {
        let windows = vec![
            win(1, "alpha", "a", false, false),
            win(2, "beta", "b", false, false),
        ];
        let list = items(&windows, &[], &[], &["class:beta"]);
        assert_eq!(list[0].key, "class:beta");
        assert_eq!(list[1].key, "class:alpha");
        assert_eq!(list[0].icon_id.as_deref(), Some("class:beta"));
        assert!(list[0].desktop_path.is_none());
    }

    #[test]
    fn dragged_order_rewrites_pinned_paths_and_running_keys() {
        let firefox = entry("/apps/Firefox.desktop", "Firefox", "firefox");
        let code = entry("/apps/Code.desktop", "Code", "code");
        let windows = vec![
            win(1, "alpha", "a", false, false),
            win(2, "beta", "b", false, false),
        ];
        let list = items(
            &windows,
            &[firefox, code],
            &["/apps/Firefox.desktop", "/apps/Code.desktop"],
            &[],
        );
        let order: Vec<String> = [
            "/apps/code.desktop",
            "class:beta",
            "/apps/firefox.desktop",
            "class:alpha",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let previous = vec!["class:gone".to_owned(), "class:alpha".to_owned()];
        let (pinned, unpinned) = reordered_lists(&list, &order, &previous);
        // Fixados mantêm o caminho original (com maiúsculas), na ordem arrastada.
        assert_eq!(pinned, vec!["/apps/Code.desktop", "/apps/Firefox.desktop"]);
        // Apps fechados guardam a posição antiga depois dos abertos.
        assert_eq!(unpinned, vec!["class:beta", "class:alpha", "class:gone"]);
    }

    #[test]
    fn dragged_order_keeps_pinned_items_left_out_and_ignores_unknown_keys() {
        let firefox = entry("/apps/firefox.desktop", "Firefox", "firefox");
        let code = entry("/apps/code.desktop", "Code", "code");
        let list = items(
            &[],
            &[firefox, code],
            &["/apps/firefox.desktop", "/apps/code.desktop"],
            &[],
        );
        let order = vec!["/apps/code.desktop".to_owned(), "class:nope".to_owned()];
        let (pinned, unpinned) = reordered_lists(&list, &order, &[]);
        assert_eq!(pinned, vec!["/apps/code.desktop", "/apps/firefox.desktop"]);
        assert!(unpinned.is_empty());
    }

    #[test]
    fn minimized_flag_requires_every_window_minimized() {
        let files = entry("/a/files.desktop", "Arquivos", "files");
        let windows = vec![
            win(1, "files", "a", false, true),
            win(2, "files", "b", false, false),
        ];
        let list = items(&windows, std::slice::from_ref(&files), &[], &[]);
        assert!(!list[0].minimized);
        let all = items(&windows[..1], std::slice::from_ref(&files), &[], &[]);
        assert!(all[0].minimized && !all[0].active);
    }

    #[test]
    fn click_launches_toggles_and_cycles() {
        assert_eq!(click_action(&[]), ClickAction::Launch);
        assert_eq!(click_action(&[(5, false, false)]), ClickAction::Activate(5));
        assert_eq!(click_action(&[(5, true, false)]), ClickAction::Minimize(5));
        assert_eq!(click_action(&[(5, true, true)]), ClickAction::Activate(5));
        let many = [(1, false, false), (2, true, false), (3, false, false)];
        assert_eq!(click_action(&many), ClickAction::Activate(3));
        let wrap = [(1, false, false), (2, false, false), (3, true, false)];
        assert_eq!(click_action(&wrap), ClickAction::Activate(1));
        let none_active = [(1, false, false), (2, false, false)];
        assert_eq!(click_action(&none_active), ClickAction::Activate(1));
    }

    #[test]
    fn context_menu_depends_on_state() {
        let files = entry("/a/files.desktop", "Arquivos", "files");
        let windows = vec![
            win(1, "files", "a", false, false),
            win(2, "files", "b", false, false),
        ];
        let running = items(&windows, std::slice::from_ref(&files), &[], &[]);
        let menu = context_menu_model(&running[0]);
        assert_eq!(
            menu,
            vec![
                ("Nova janela".to_owned(), MenuAction::Launch),
                ("Fixar na Dock".to_owned(), MenuAction::TogglePin),
                ("Fechar todas as janelas".to_owned(), MenuAction::Close),
            ]
        );
        let pinned = items(
            &[],
            std::slice::from_ref(&files),
            &["/a/files.desktop"],
            &[],
        );
        let menu = context_menu_model(&pinned[0]);
        assert_eq!(menu[0].0, "Abrir");
        assert_eq!(menu[1].0, "Desafixar da Dock");
        assert_eq!(menu.len(), 2);
        // Janela sem .desktop só pode ser fechada.
        let unknown = items(&windows[..1], &[], &[], &[]);
        assert_eq!(
            context_menu_model(&unknown[0]),
            vec![("Fechar janela".to_owned(), MenuAction::Close)]
        );
    }

    #[test]
    fn native_actions_come_first_without_repeating_new_window() {
        let chrome = linux_apps::parse_desktop_file(
            "/a/chrome.desktop",
            "[Desktop Entry]\nType=Application\nName=Chrome\nExec=chrome %U\nStartupWMClass=chrome\n\
             Actions=new-window;incognito;\n\
             [Desktop Action new-window]\nName[pt_BR]=Nova janela\nName=New Window\nExec=chrome\n\
             [Desktop Action incognito]\nName=Nova janela anônima\nExec=chrome --incognito\n",
        )
        .expect("entry");
        let windows = vec![win(1, "chrome", "a", false, false)];
        let running = items(&windows, std::slice::from_ref(&chrome), &[], &[]);
        assert_eq!(
            context_menu_model(&running[0]),
            vec![
                ("Nova janela anônima".to_owned(), MenuAction::App(1)),
                ("Nova janela".to_owned(), MenuAction::Launch),
                ("Fixar na Dock".to_owned(), MenuAction::TogglePin),
                ("Fechar janela".to_owned(), MenuAction::Close),
            ]
        );
        assert_eq!(parse_action("app:x"), None);
    }

    #[test]
    fn autohide_shows_at_the_edge_and_hides_after_the_delay() {
        let monitor = rect(0, 0, 1920, 1080);
        let dock = rect(700, 980, 520, 100);
        let t0 = Instant::now();
        let mut machine = AutoHide::new(false);
        // Longe da borda: nada.
        assert_eq!(machine.step((100, 500), monitor, dock, t0, false), None);
        // Encostou na borda inferior: mostra.
        assert_eq!(
            machine.step((100, 1079), monitor, dock, t0, false),
            Some(true)
        );
        // Dentro da Dock: segue visível, mesmo depois de muito tempo.
        let later = t0 + Duration::from_secs(5);
        assert_eq!(machine.step((800, 1000), monitor, dock, later, false), None);
        // Saiu: espera o atraso.
        assert_eq!(machine.step((100, 500), monitor, dock, later, false), None);
        let almost = later + Duration::from_millis(500);
        assert_eq!(machine.step((100, 500), monitor, dock, almost, false), None);
        let done = later + Duration::from_millis(650);
        assert_eq!(
            machine.step((100, 500), monitor, dock, done, false),
            Some(false)
        );
        assert!(!machine.visible);
    }

    #[test]
    fn visible_band_drops_the_transparent_label_strip() {
        let dock = rect(700, 980, 520, 100);
        let band = visible_band(dock, 28);
        assert_eq!((band.y, band.height), (1008, 72));
        // Com a Dock aberta, o cursor sobre a faixa do rótulo conta como fora.
        let monitor = rect(0, 0, 1920, 1080);
        let t0 = Instant::now();
        let mut machine = AutoHide::new(true);
        assert_eq!(machine.step((800, 990), monitor, band, t0, false), None);
        assert_eq!(
            machine.step((800, 990), monitor, band, t0 + AUTOHIDE_DELAY, false),
            Some(false)
        );
        // Rótulo maior que a janela: sobra ao menos 1px.
        assert_eq!(visible_band(rect(0, 0, 10, 20), 50).height, 1);
    }

    #[test]
    fn autohide_is_held_while_the_menu_is_open_and_resets_on_return() {
        let monitor = rect(0, 0, 1920, 1080);
        let dock = rect(700, 980, 520, 100);
        let t0 = Instant::now();
        let mut machine = AutoHide::new(true);
        assert_eq!(machine.step((10, 10), monitor, dock, t0, true), None);
        assert_eq!(
            machine.step((10, 10), monitor, dock, t0 + Duration::from_secs(3), true),
            None
        );
        // Voltar à Dock zera a contagem.
        assert_eq!(machine.step((800, 1000), monitor, dock, t0, false), None);
        assert_eq!(
            machine.step(
                (10, 10),
                monitor,
                dock,
                t0 + Duration::from_millis(400),
                false
            ),
            None
        );
        assert_eq!(
            machine.step(
                (10, 10),
                monitor,
                dock,
                t0 + Duration::from_millis(900),
                false
            ),
            None
        );
        assert_eq!(
            machine.step(
                (10, 10),
                monitor,
                dock,
                t0 + Duration::from_millis(1100),
                false
            ),
            Some(false)
        );
    }

    #[test]
    fn candidates_list_running_first_and_mark_pinned() {
        let files = entry("/a/files.desktop", "Arquivos", "files");
        let term = entry("/a/term.desktop", "Terminal", "term");
        let hidden = linux_apps::parse_desktop_file(
            "/a/hidden.desktop",
            "[Desktop Entry]\nType=Application\nName=Oculto\nExec=h\nNoDisplay=true\n",
        )
        .expect("hidden");
        let entries = vec![files.clone(), term.clone(), hidden];
        let windows = vec![win(1, "term", "bash", false, false)];
        let running = items(&windows, &entries, &[], &[]);
        let list = build_candidates(&running, &entries, &["/a/files.desktop".to_owned()]);
        let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Arquivos", "Terminal"]);
        assert!(list[0].is_pinned && !list[0].is_running);
        assert!(!list[1].is_pinned && list[1].is_running);
    }
}
