//! Barra Superior do Pulse Shell no Linux (Beta).
//!
//! No Windows a barra é Win32 + Direct2D; aqui ela é uma janela webview própria
//! (`shell-topbar`), sem decoração, renderizada em React (`ShellTopBar.tsx`),
//! com a largura do monitor primário e ~32px lógicos de altura.
//!
//! - **X11** (KDE Plasma, Xfce, Cinnamon…): a janela vira `_NET_WM_WINDOW_TYPE_DOCK`
//!   (sem taskbar/alt-tab, acima das janelas comuns) e reserva o topo da tela com
//!   `_NET_WM_STRUT` + `_NET_WM_STRUT_PARTIAL`, então janelas maximizadas param
//!   abaixo dela. Ao desligar, o strut é removido antes de destruir a janela.
//! - **Wayland**: não existe protocolo padrão para um cliente reservar área nem
//!   escolher a própria posição (o `wlr-layer-shell` não é exposto pelo WebKitGTK
//!   do Tauri e o GNOME nem o implementa). A barra degrada para uma janela
//!   sempre-no-topo sem reserva; o compositor decide onde ela aparece.
//!
//! A Dock inferior está em `linux_dock`; a bandeja de outros apps continua
//! exclusiva do Windows.

use super::shell_widgets::{
    sample_cached_quotas, summarize_peripherals, PeripheralSummary, QuotaAlertSummary,
};
use crate::beta_features::BetaFeaturesConfig;
use serde::Serialize;
use std::{
    ffi::c_ulong,
    path::Path,
    sync::{mpsc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

pub const LABEL: &str = "shell-topbar";
pub const BAR_HEIGHT_LOGICAL: f64 = 32.0;
pub const ENGINE_X11: &str = "WebKitGTK + X11 (_NET_WM_STRUT)";
pub const ENGINE_WAYLAND: &str = "WebKitGTK (Wayland, sem reserva de área)";
pub const ENGINE_PENDING: &str = "WebKitGTK";
pub const LINUX_SCOPE_NOTE: &str = "No Linux o Pulse Shell oferece a Barra Superior e a Dock \
inferior. Os ícones de outros apps (bandeja) continuam exclusivos do Windows; ocultar a barra \
nativa significa ocultar o painel do KDE Plasma (só funciona no KDE).";
const WAYLAND_NOTE: &str = "Sessão Wayland: o compositor não permite que a barra e a Dock \
reservem área nem escolham a própria posição, então janelas maximizadas podem ficar por baixo \
delas, e a Dock não enxerga janelas de outros apps (só os fixados). Numa sessão X11 a área é \
reservada.";
const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(3);
const VOLUME_TTL: Duration = Duration::from_secs(5);
const PERIPHERAL_TTL: Duration = Duration::from_secs(15);

/// Widgets da Barra Superior que o Linux desenha. `tray` é o host
/// StatusNotifierItem (`linux_tray`), que só lê os itens do watcher do Plasma.
pub const LINUX_TOP_BAR_WIDGETS: [&str; 12] = [
    "media",
    "cpu",
    "ram",
    "gpu",
    "network",
    "peripherals",
    "quotas",
    "tray",
    "volume",
    "brightness",
    "battery",
    "clock",
];

/// Filtra os widgets salvos para os que existem no Linux, mantendo a ordem.
pub fn linux_widgets(configured: &[String]) -> Vec<String> {
    configured
        .iter()
        .filter(|id| LINUX_TOP_BAR_WIDGETS.contains(&id.as_str()))
        .cloned()
        .collect()
}

/// Retângulo em pixels físicos (coordenadas da tela virtual do X11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    pub(super) fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    pub(super) fn overlaps_horizontally(&self, other: &ScreenRect) -> bool {
        i64::from(self.x) < other.right() && i64::from(other.x) < self.right()
    }
}

/// Altura física da barra para a escala do monitor (mínimo 1px).
pub fn bar_height_physical(scale: f64) -> u32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    ((BAR_HEIGHT_LOGICAL * scale).round() as u32).max(1)
}

/// Geometria da barra: topo do monitor, largura total.
pub fn bar_geometry(monitor: ScreenRect, scale: f64) -> ScreenRect {
    ScreenRect {
        x: monitor.x,
        y: monitor.y,
        width: monitor.width,
        height: bar_height_physical(scale).min(monitor.height.max(1)),
    }
}

/// Valores de `_NET_WM_STRUT_PARTIAL` para uma barra no topo do monitor:
/// `left, right, top, bottom, left_start_y, left_end_y, right_start_y,
/// right_end_y, top_start_x, top_end_x, bottom_start_x, bottom_end_x`.
///
/// O `top` é medido a partir da borda superior da tela virtual (não do
/// monitor), por isso soma `monitor.y`. Retorna `None` quando outro monitor fica
/// acima deste na mesma faixa horizontal: o strut do topo cobriria aquele
/// monitor inteiro, então é melhor não reservar nada.
pub fn top_strut_partial(
    monitor: ScreenRect,
    others: &[ScreenRect],
    bar_height: u32,
) -> Option<[c_ulong; 12]> {
    if monitor.width == 0 || bar_height == 0 || monitor.y < 0 || monitor.x < 0 {
        return None;
    }
    let blocked = others.iter().any(|other| {
        *other != monitor && other.y < monitor.y && other.overlaps_horizontally(&monitor)
    });
    if blocked {
        return None;
    }
    let top = i64::from(monitor.y) + i64::from(bar_height);
    let start_x = i64::from(monitor.x);
    let end_x = monitor.right() - 1;
    let mut values = [0 as c_ulong; 12];
    values[2] = top as c_ulong;
    values[8] = start_x as c_ulong;
    values[9] = end_x as c_ulong;
    Some(values)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayBackend {
    X11,
    Wayland,
    Unknown,
}

/// Classifica o `GdkDisplay` pelo nome do tipo (`GdkX11Display`, `GdkWaylandDisplay`).
pub fn backend_from_display_type(type_name: &str) -> DisplayBackend {
    if type_name.contains("X11") {
        DisplayBackend::X11
    } else if type_name.contains("Wayland") {
        DisplayBackend::Wayland
    } else {
        DisplayBackend::Unknown
    }
}

struct BarState {
    backend: DisplayBackend,
    strut_reserved: bool,
    last_error: Option<String>,
}

fn bar_state() -> &'static Mutex<BarState> {
    static STATE: OnceLock<Mutex<BarState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(BarState {
            backend: DisplayBackend::Unknown,
            strut_reserved: false,
            last_error: None,
        })
    })
}

fn record_error(message: Option<String>) {
    if let Ok(mut state) = bar_state().lock() {
        state.last_error = message;
    }
}

pub fn is_running(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some()
}

pub fn engine_label() -> &'static str {
    match bar_state().lock().map(|s| s.backend) {
        Ok(DisplayBackend::X11) => ENGINE_X11,
        Ok(DisplayBackend::Wayland) => ENGINE_WAYLAND,
        _ => ENGINE_PENDING,
    }
}

/// Nota exibida no status: escopo do Linux e, no Wayland, a limitação de área.
pub fn platform_note() -> String {
    let wayland = bar_state()
        .lock()
        .map(|s| s.backend == DisplayBackend::Wayland)
        .unwrap_or(false);
    if wayland {
        format!("{LINUX_SCOPE_NOTE} {WAYLAND_NOTE}")
    } else {
        LINUX_SCOPE_NOTE.to_owned()
    }
}

pub fn last_error() -> Option<String> {
    bar_state().lock().ok().and_then(|s| s.last_error.clone())
}

pub fn strut_reserved() -> bool {
    bar_state()
        .lock()
        .map(|s| s.strut_reserved)
        .unwrap_or(false)
}

/// Liga, reposiciona ou desliga a barra conforme `custom_dock`. Nunca chame na
/// thread principal do GTK: espera o despacho nela por até 3s.
pub fn apply_config(app: &AppHandle, config: &BetaFeaturesConfig) -> Result<(), String> {
    if !config.custom_dock {
        stop(app);
        return Ok(());
    }
    let result = start_or_refresh(app);
    record_error(result.as_ref().err().cloned());
    result
}

pub(super) fn monitor_rect(monitor: &tauri::Monitor) -> ScreenRect {
    let position = monitor.position();
    let size = monitor.size();
    ScreenRect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    }
}

fn start_or_refresh(app: &AppHandle) -> Result<(), String> {
    let monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| {
            app.available_monitors()
                .ok()
                .and_then(|list| list.into_iter().next())
        })
        .ok_or_else(|| "Nenhum monitor disponível para posicionar a Barra Superior.".to_owned())?;
    let scale = monitor.scale_factor();
    let primary = monitor_rect(&monitor);
    let others: Vec<ScreenRect> = app
        .available_monitors()
        .map(|list| list.iter().map(monitor_rect).collect())
        .unwrap_or_default();
    let geometry = bar_geometry(primary, scale);
    let strut = top_strut_partial(primary, &others, geometry.height);

    let window = ensure_window(app)?;
    let _ = window.set_size(tauri::Size::Physical(tauri::PhysicalSize::new(
        geometry.width,
        geometry.height,
    )));
    let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
        geometry.x, geometry.y,
    )));

    let backend = run_on_main_thread_blocking(app, {
        let window = window.clone();
        move || configure_native_window(&window, strut)
    })??;
    if let Ok(mut state) = bar_state().lock() {
        state.backend = backend;
        state.strut_reserved = backend == DisplayBackend::X11 && strut.is_some();
    }

    window
        .show()
        .map_err(|err| format!("Não foi possível exibir a Barra Superior: {err}"))?;
    // O gerenciador de janelas pode ignorar a posição pedida antes do map.
    let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
        geometry.x, geometry.y,
    )));
    Ok(())
}

fn ensure_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    crate::webview_memory::apply_shared_browser_args(
        tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("index.html".into()))
            .title("Pulse — Barra Superior")
            .inner_size(800.0, BAR_HEIGHT_LOGICAL)
            .decorations(false)
            // `resizable(false)` no GTK fixa min = max no tamanho natural do
            // WebKitWebView (200px de altura). Janela DOCK sem decoração não
            // tem alça de redimensionar, então o tamanho fica sob controle nosso.
            .resizable(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible_on_all_workspaces(true)
            .focused(false)
            .visible(false)
            .shadow(false),
    )
    .build()
    .map_err(|err| format!("Não foi possível criar a janela da Barra Superior: {err}"))
}

/// Executa `task` na thread principal do GTK e espera o resultado. Já estando
/// nela (ex.: `RunEvent::Exit`), executa direto: despachar e esperar travaria.
pub(super) fn run_on_main_thread_blocking<T: Send + 'static>(
    app: &AppHandle,
    task: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    if gtk::is_initialized_main_thread() {
        return Ok(task());
    }
    let (sender, receiver) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = sender.send(task());
    })
    .map_err(|err| format!("Falha ao despachar para a thread da interface: {err}"))?;
    receiver.recv_timeout(MAIN_THREAD_TIMEOUT).map_err(|_| {
        "A thread da interface não respondeu ao configurar a Barra Superior.".to_owned()
    })
}

/// Tipo DOCK + strut (X11). Roda na thread principal do GTK.
fn configure_native_window(
    window: &tauri::WebviewWindow,
    strut: Option<[c_ulong; 12]>,
) -> Result<DisplayBackend, String> {
    use gtk::prelude::*;

    let gtk_window = window
        .gtk_window()
        .map_err(|err| format!("Janela GTK da Barra Superior indisponível: {err}"))?;
    let backend =
        backend_from_display_type(gtk::prelude::WidgetExt::display(&gtk_window).type_().name());

    gtk_window.set_skip_taskbar_hint(true);
    gtk_window.set_skip_pager_hint(true);
    gtk_window.set_keep_above(true);
    // A barra nunca rouba o foco do app em uso; os popups pedem foco sozinhos.
    gtk_window.set_accept_focus(false);
    gtk_window.set_focus_on_map(false);

    if backend != DisplayBackend::X11 {
        return Ok(backend);
    }
    // O tipo precisa estar definido antes do map; depois dele o WM ignora.
    if !gtk_window.is_visible() {
        gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Dock);
    }
    gtk_window.realize();
    let Some(gdk_window) = gtk_window.window() else {
        return Err("Janela X11 da Barra Superior não foi realizada.".to_owned());
    };
    match strut {
        Some(values) => {
            let cardinal = gtk::gdk::Atom::intern("CARDINAL");
            gtk::gdk::property_change(
                &gdk_window,
                &gtk::gdk::Atom::intern("_NET_WM_STRUT_PARTIAL"),
                &cardinal,
                32,
                gtk::gdk::PropMode::Replace,
                gtk::gdk::ChangeData::ULongs(&values),
            );
            // Gerenciadores antigos só conhecem o `_NET_WM_STRUT` de 4 valores.
            gtk::gdk::property_change(
                &gdk_window,
                &gtk::gdk::Atom::intern("_NET_WM_STRUT"),
                &cardinal,
                32,
                gtk::gdk::PropMode::Replace,
                gtk::gdk::ChangeData::ULongs(&values[..4]),
            );
        }
        None => clear_strut(&gdk_window),
    }
    Ok(backend)
}

pub(super) fn clear_strut(gdk_window: &gtk::gdk::Window) {
    gtk::gdk::property_delete(gdk_window, &gtk::gdk::Atom::intern("_NET_WM_STRUT_PARTIAL"));
    gtk::gdk::property_delete(gdk_window, &gtk::gdk::Atom::intern("_NET_WM_STRUT"));
}

/// Remove a reserva de área e destrói a janela da barra.
pub fn stop(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let reserved = strut_reserved();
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
    if let Ok(mut state) = bar_state().lock() {
        state.strut_reserved = false;
        state.last_error = None;
    }
}

/// Posição física do popup ancorado na barra (`anchor_x` em px CSS da barra).
pub fn popup_anchor(
    app: &AppHandle,
    anchor_x: f64,
) -> Option<(i32, i32, super::PopupMonitor, f32)> {
    let window = app.get_webview_window(LABEL)?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let origin = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| monitor_rect(&m))
        .unwrap_or(ScreenRect {
            x: origin.x,
            y: origin.y,
            width: size.width,
            height: size.height.max(800),
        });
    let anchor = if anchor_x.is_finite() { anchor_x } else { 0.0 };
    let center_x = origin.x + (anchor * scale).round() as i32;
    let bar_bottom = origin.y + size.height as i32;
    Some((
        center_x,
        bar_bottom,
        super::PopupMonitor {
            left: monitor.x,
            top: monitor.y,
            right: monitor.x + monitor.width as i32,
            bottom: monitor.y + monitor.height as i32,
        },
        scale as f32,
    ))
}

// ---------------------------------------------------------------------------
// Telemetria dos widgets
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryReading {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellTopbarSnapshot {
    pub supported: bool,
    /// Widgets que esta plataforma desenha, na ordem configurada.
    pub widgets: Vec<String>,
    pub cpu_percent: Option<f64>,
    pub ram_percent: Option<f64>,
    pub ram_detail: Option<String>,
    pub gpu_percent: Option<f64>,
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
    pub volume_percent: Option<u8>,
    pub volume_muted: Option<bool>,
    pub volume_unavailable_reason: Option<String>,
    pub battery: Option<BatteryReading>,
    /// Tipo da interface da rota padrão: `wifi`, `ethernet`, `other` ou `offline`.
    pub net_kind: Option<String>,
    pub net_interface: Option<String>,
    /// Brilho da tela interna ligada (ausente em desktop ou com a tampa fechada).
    pub brightness_percent: Option<f64>,
    pub peripheral_enabled: bool,
    pub peripherals: Vec<PeripheralSummary>,
    pub quotas: Vec<QuotaAlertSummary>,
    pub media: Option<super::shell_media::ShellMediaSummary>,
    pub theme: String,
}

#[derive(Clone)]
struct VolumeReading {
    percent: Option<u8>,
    muted: Option<bool>,
    unavailable_reason: Option<String>,
}

struct Sampler {
    system: sysinfo::System,
    cpu_primed: bool,
    networks: Option<sysinfo::Networks>,
    net_prev: Option<(Instant, u64, u64)>,
    volume: Option<(Instant, VolumeReading)>,
    peripherals: Option<(Instant, Vec<String>, Vec<PeripheralSummary>)>,
}

fn sampler() -> &'static Mutex<Sampler> {
    static SAMPLER: OnceLock<Mutex<Sampler>> = OnceLock::new();
    SAMPLER.get_or_init(|| {
        Mutex::new(Sampler {
            system: sysinfo::System::new(),
            cpu_primed: false,
            networks: None,
            net_prev: None,
            volume: None,
            peripherals: None,
        })
    })
}

/// Percentual de uso a partir de total/disponível, sem inventar zero.
pub fn ram_usage(total_bytes: u64, available_bytes: u64) -> Option<(f64, String)> {
    if total_bytes == 0 || available_bytes > total_bytes {
        return None;
    }
    let gib = 1024.0 * 1024.0 * 1024.0;
    let total = total_bytes as f64 / gib;
    let used = (total_bytes - available_bytes) as f64 / gib;
    let pct = ((used / total) * 100.0).clamp(0.0, 100.0);
    Some((pct, format!("RAM: {used:.1} / {total:.1} GB")))
}

/// Taxa em bytes/s entre duas leituras acumuladas. `None` sem intervalo útil
/// ou quando o contador reiniciou (interface recriada).
pub fn byte_rate(previous: u64, current: u64, elapsed: Duration) -> Option<f64> {
    let secs = elapsed.as_secs_f64();
    if secs < 0.2 || current < previous {
        return None;
    }
    Some((current - previous) as f64 / secs)
}

/// Tipo e nome da interface por onde sai o tráfego (rota padrão), lido do
/// `/proc` e `/sys` para não chamar o NetworkManager a cada 2 s.
fn primary_link() -> (&'static str, Option<String>) {
    let Some(iface) = std::fs::read_to_string("/proc/net/route")
        .ok()
        .and_then(|table| super::linux_controls::primary_interface(&table))
    else {
        return ("offline", None);
    };
    let base = Path::new("/sys/class/net").join(&iface);
    let link_type = std::fs::read_to_string(base.join("type")).unwrap_or_default();
    let kind = link_kind(
        base.join("wireless").exists() || base.join("phy80211").exists(),
        link_type.trim(),
        base.join("device").exists(),
    );
    (kind, Some(iface))
}

/// `ARPHRD_ETHER` (1) com dispositivo físico e sem rádio é cabo.
pub fn link_kind(wireless: bool, link_type: &str, physical: bool) -> &'static str {
    if wireless {
        "wifi"
    } else if link_type == "1" && physical {
        "ethernet"
    } else {
        "other"
    }
}

/// Lê a bateria do notebook em `/sys/class/power_supply/BAT*`.
fn read_notebook_battery() -> Option<BatteryReading> {
    let entries = std::fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        // Baterias de periféricos (scope=Device) já aparecem no widget próprio.
        let scope = std::fs::read_to_string(path.join("scope")).unwrap_or_default();
        if scope.trim().eq_ignore_ascii_case("device") {
            continue;
        }
        if let Some(reading) = parse_battery_dir(&path) {
            return Some(reading);
        }
    }
    None
}

fn parse_battery_dir(path: &Path) -> Option<BatteryReading> {
    let capacity = std::fs::read_to_string(path.join("capacity")).ok()?;
    let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
    parse_battery(&capacity, &status)
}

/// Interpreta `capacity`/`status` do sysfs. Fora de 0..=100 é descartado.
pub fn parse_battery(capacity: &str, status: &str) -> Option<BatteryReading> {
    let percent: u8 = capacity.trim().parse().ok()?;
    if percent > 100 {
        return None;
    }
    let status = status.trim().to_ascii_lowercase();
    Some(BatteryReading {
        percent,
        charging: status == "charging" || status == "full",
    })
}

fn read_volume() -> VolumeReading {
    let mixer = crate::audio::get_audio_mixer(None);
    VolumeReading {
        percent: mixer
            .master_volume
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as u8),
        muted: mixer.master_muted,
        unavailable_reason: mixer.unavailable_reason,
    }
}

fn sample_gpu_percent() -> Option<f64> {
    let hardware = crate::hardware_telemetry::collect_hardware_telemetry_sync();
    if let Some(pct) = hardware.gpu.usage_percent.filter(|v| v.is_finite()) {
        return Some(pct.clamp(0.0, 100.0));
    }
    crate::process_usage::gpu_usage()
        .map(|usage| usage.total_percent.clamp(0.0, 100.0))
        .filter(|v| v.is_finite())
}

/// Coleta só o que os widgets ativos usam. Leituras ausentes ficam `None`.
pub fn collect_snapshot(force_volume: bool, force_peripherals: bool) -> ShellTopbarSnapshot {
    let config = crate::beta_features::load();
    let widgets = linux_widgets(&config.top_bar_widgets);
    let wants = |id: &str| widgets.iter().any(|w| w == id);
    let peripheral_enabled = config.peripheral_battery;

    let mut snapshot = ShellTopbarSnapshot {
        supported: true,
        peripheral_enabled,
        theme: config.dock_theme.clone(),
        ..Default::default()
    };

    let mut guard = match sampler().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let state = &mut *guard;

    if wants("cpu") {
        state.system.refresh_cpu_usage();
        // A primeira leitura do sysinfo não tem intervalo de referência (0%).
        if state.cpu_primed {
            let value = f64::from(state.system.global_cpu_usage());
            snapshot.cpu_percent = value.is_finite().then(|| value.clamp(0.0, 100.0));
        }
        state.cpu_primed = true;
    } else {
        state.cpu_primed = false;
    }

    if wants("ram") {
        state.system.refresh_memory();
        if let Some((pct, detail)) =
            ram_usage(state.system.total_memory(), state.system.available_memory())
        {
            snapshot.ram_percent = Some(pct);
            snapshot.ram_detail = Some(detail);
        }
    }

    if wants("gpu") {
        snapshot.gpu_percent = sample_gpu_percent();
    }

    if wants("network") {
        let networks = state
            .networks
            .get_or_insert_with(sysinfo::Networks::new_with_refreshed_list);
        networks.refresh(true);
        let (rx, tx) = networks
            .iter()
            .filter(|(name, _)| name.as_str() != "lo")
            .fold((0u64, 0u64), |(rx, tx), (_, data)| {
                (
                    rx.saturating_add(data.total_received()),
                    tx.saturating_add(data.total_transmitted()),
                )
            });
        let now = Instant::now();
        if let Some((at, prev_rx, prev_tx)) = state.net_prev {
            let elapsed = now.duration_since(at);
            snapshot.net_rx_bps = byte_rate(prev_rx, rx, elapsed);
            snapshot.net_tx_bps = byte_rate(prev_tx, tx, elapsed);
        }
        state.net_prev = Some((now, rx, tx));
        let (kind, iface) = primary_link();
        snapshot.net_kind = Some(kind.to_owned());
        snapshot.net_interface = iface;
    } else {
        state.networks = None;
        state.net_prev = None;
    }

    if wants("volume") {
        let fresh = state
            .volume
            .as_ref()
            .filter(|(at, _)| !force_volume && at.elapsed() < VOLUME_TTL)
            .map(|(_, reading)| reading.clone());
        let reading = fresh.unwrap_or_else(|| {
            let reading = read_volume();
            state.volume = Some((Instant::now(), reading.clone()));
            reading
        });
        snapshot.volume_percent = reading.percent;
        snapshot.volume_muted = reading.muted;
        snapshot.volume_unavailable_reason = reading.unavailable_reason;
    } else {
        state.volume = None;
    }

    if peripheral_enabled && wants("peripherals") {
        let selected = config.top_bar_peripheral_devices.clone();
        let fresh = state
            .peripherals
            .as_ref()
            .filter(|(at, key, _)| {
                !force_peripherals && *key == selected && at.elapsed() < PERIPHERAL_TTL
            })
            .map(|(_, _, list)| list.clone());
        snapshot.peripherals = fresh.unwrap_or_else(|| {
            let devices = tauri::async_runtime::block_on(
                crate::peripheral_battery::get_peripheral_batteries(),
            );
            let list = summarize_peripherals(&devices.devices, &selected);
            state.peripherals = Some((Instant::now(), selected, list.clone()));
            list
        });
    } else {
        state.peripherals = None;
    }
    drop(guard);

    if wants("quotas") {
        snapshot.quotas = sample_cached_quotas(
            &config.top_bar_quota_windows,
            &config.top_bar_quota_providers,
        );
    }
    if wants("media") {
        snapshot.media = super::shell_media::sample_playing_summary();
    }
    snapshot.battery = read_notebook_battery();
    snapshot.brightness_percent = super::linux_controls::find_backlight()
        .and_then(|b| super::linux_controls::brightness_percent(b.current, b.max));
    snapshot.widgets = widgets;
    snapshot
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

    #[test]
    fn bar_height_follows_scale_and_rejects_invalid_scale() {
        assert_eq!(bar_height_physical(1.0), 32);
        assert_eq!(bar_height_physical(1.5), 48);
        assert_eq!(bar_height_physical(2.0), 64);
        assert_eq!(bar_height_physical(0.0), 32);
        assert_eq!(bar_height_physical(f64::NAN), 32);
    }

    #[test]
    fn bar_geometry_spans_monitor_top() {
        let monitor = rect(1920, 0, 2560, 1440);
        assert_eq!(bar_geometry(monitor, 1.25), rect(1920, 0, 2560, 40));
    }

    #[test]
    fn strut_reserves_only_the_primary_monitor_columns() {
        let primary = rect(0, 0, 1920, 1080);
        let side = rect(1920, 0, 2560, 1440);
        let values = top_strut_partial(primary, &[primary, side], 32).expect("strut");
        assert_eq!(values, [0, 0, 32, 0, 0, 0, 0, 0, 0, 1919, 0, 0]);

        let right = top_strut_partial(side, &[primary, side], 40).expect("strut");
        assert_eq!(right[2], 40);
        assert_eq!((right[8], right[9]), (1920, 4479));
    }

    #[test]
    fn strut_adds_monitor_offset_from_top_of_screen() {
        let lower = rect(0, 200, 1920, 1080);
        let side = rect(1920, 0, 1080, 1920);
        let values = top_strut_partial(lower, &[lower, side], 32).expect("strut");
        assert_eq!(values[2], 232);
    }

    #[test]
    fn strut_is_skipped_when_another_monitor_sits_above() {
        let top = rect(0, 0, 1920, 1080);
        let bottom = rect(0, 1080, 1920, 1080);
        assert!(top_strut_partial(bottom, &[top, bottom], 32).is_none());
        assert!(top_strut_partial(top, &[top, bottom], 32).is_some());
    }

    #[test]
    fn strut_rejects_degenerate_geometry() {
        assert!(top_strut_partial(rect(0, 0, 0, 1080), &[], 32).is_none());
        assert!(top_strut_partial(rect(0, 0, 1920, 1080), &[], 0).is_none());
        assert!(top_strut_partial(rect(-1920, 0, 1920, 1080), &[], 32).is_none());
    }

    #[test]
    fn backend_is_detected_from_gdk_display_type() {
        assert_eq!(
            backend_from_display_type("GdkX11Display"),
            DisplayBackend::X11
        );
        assert_eq!(
            backend_from_display_type("GdkWaylandDisplay"),
            DisplayBackend::Wayland
        );
        assert_eq!(
            backend_from_display_type("GdkBroadwayDisplay"),
            DisplayBackend::Unknown
        );
    }

    #[test]
    fn linux_widgets_keep_tray_drop_unknown_and_keep_order() {
        let configured: Vec<String> = ["clock", "tray", "cpu", "volume", "unknown"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            linux_widgets(&configured),
            vec!["clock", "tray", "cpu", "volume"]
        );
    }

    #[test]
    fn ram_usage_never_invents_values() {
        assert!(ram_usage(0, 0).is_none());
        assert!(ram_usage(100, 200).is_none());
        let gib = 1024 * 1024 * 1024;
        let (pct, detail) = ram_usage(16 * gib, 4 * gib).expect("ram");
        assert!((pct - 75.0).abs() < 1e-9);
        assert_eq!(detail, "RAM: 12.0 / 16.0 GB");
    }

    #[test]
    fn byte_rate_requires_interval_and_monotonic_counter() {
        assert_eq!(byte_rate(0, 2048, Duration::from_secs(2)), Some(1024.0));
        assert_eq!(byte_rate(10, 5, Duration::from_secs(2)), None);
        assert_eq!(byte_rate(0, 100, Duration::from_millis(50)), None);
    }

    #[test]
    fn link_kind_tells_wifi_from_cable() {
        assert_eq!(link_kind(true, "1", true), "wifi");
        assert_eq!(link_kind(false, "1", true), "ethernet");
        assert_eq!(link_kind(false, "1", false), "other");
        assert_eq!(link_kind(false, "65534", false), "other");
    }

    #[test]
    fn battery_parsing_accepts_only_real_percentages() {
        let reading = parse_battery("57\n", "Discharging\n").expect("battery");
        assert_eq!(reading.percent, 57);
        assert!(!reading.charging);
        assert!(parse_battery("100", "Full").expect("full").charging);
        assert!(parse_battery("140", "Charging").is_none());
        assert!(parse_battery("", "Charging").is_none());
    }
}
