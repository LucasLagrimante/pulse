//! Pulse Shell nativo em Win32 + Direct2D (Beta):
//! Barra Superior estilo macOS + Dock inferior + Reserva de WorkArea (`SHAppBarMessage`) +
//! System Tray Proxy + Watchdog reversível da barra nativa do Windows.
//!
//! No Linux a Barra Superior (`linux_topbar`) e a Dock (`linux_dock`) são janelas
//! webview; "ocultar a barra nativa" é ocultar o painel do KDE Plasma
//! (`linux_panel`), de forma reversível.

use crate::beta_features::BetaFeaturesConfig;
use serde::Serialize;
use std::sync::{Mutex, OnceLock};
#[cfg(any(windows, target_os = "linux"))]
use tauri::Manager;
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
pub mod appbar;
pub mod dock_widgets;
#[cfg(windows)]
pub mod dock_window;
#[cfg(windows)]
pub mod icons;
#[cfg(target_os = "linux")]
pub mod linux_apps;
#[cfg(target_os = "linux")]
pub mod linux_controls;
#[cfg(target_os = "linux")]
mod linux_display;
#[cfg(target_os = "linux")]
pub mod linux_dock;
#[cfg(target_os = "linux")]
pub mod linux_menu;
#[cfg(target_os = "linux")]
pub mod linux_panel;
#[cfg(target_os = "linux")]
pub mod linux_topbar;
#[cfg(target_os = "linux")]
pub mod linux_tray;
#[cfg(target_os = "linux")]
pub mod linux_windows;
#[cfg(windows)]
pub mod power;
#[cfg(windows)]
pub mod shell_log;
pub mod shell_media;
#[cfg(any(windows, target_os = "linux"))]
pub mod shell_widgets;
#[cfg(windows)]
pub mod telemetry_feed;
#[cfg(windows)]
pub mod topbar;
#[cfg(windows)]
pub mod topbar_icons;
#[cfg(windows)]
pub mod tray_proxy;
#[cfg(windows)]
pub mod watchdog;
#[cfg(windows)]
mod windows;
pub mod windows_network;

pub const DOCK_WATCHDOG_ARG: &str = "--dock-watchdog";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockStatus {
    pub supported: bool,
    pub running: bool,
    pub native_taskbar_hidden: bool,
    pub watchdog_active: bool,
    pub item_count: usize,
    pub engine: &'static str,
    pub unavailable_reason: Option<String>,
    pub last_error: Option<String>,
    /// `false` onde a Dock não existe: a UI esconde as opções dela.
    pub dock_available: bool,
    /// Escopo e limitações da plataforma atual (ex.: Wayland sem reserva de área).
    pub platform_note: Option<String>,
}

/// Entrada do menu de contexto da Dock (Linux), renderizada em HTML pelo frontend.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockMenuEntry {
    pub label: String,
    pub action: String,
    /// `app` (ações nativas do `.desktop`) ou `dock` (abrir, fixar, fechar).
    pub group: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockAppCandidate {
    pub name: String,
    pub exe_path: String,
    pub is_pinned: bool,
    pub is_running: bool,
}

static APP_HANDLE: OnceLock<Mutex<Option<AppHandle>>> = OnceLock::new();

fn app_handle_slot() -> &'static Mutex<Option<AppHandle>> {
    APP_HANDLE.get_or_init(|| Mutex::new(None))
}

fn clone_app_handle() -> Option<AppHandle> {
    app_handle_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().cloned())
}

pub fn is_supported() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

/// Se o binário foi iniciado no modo sentinela (`--dock-watchdog <pid>`),
/// executa o watchdog e retorna `true` para encerrar antes de abrir a GUI.
pub fn run_watchdog_if_requested() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let Some(pos) = args.iter().position(|arg| arg == DOCK_WATCHDOG_ARG) else {
        return false;
    };
    let Some(pid) = args.get(pos + 1).and_then(|raw| raw.parse::<u32>().ok()) else {
        return true;
    };
    #[cfg(windows)]
    {
        watchdog::run_watchdog_loop(pid, &args[pos + 2..]);
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
    true
}

pub fn init(app: AppHandle) {
    if let Ok(mut slot) = app_handle_slot().lock() {
        *slot = Some(app);
    }

    // Proteção contra loop de travamento: se a sessão anterior morreu antes de
    // concluir a inicialização do Pulse Shell, desativa automaticamente e devolve
    // a barra do Windows sem bloquear a thread principal do Tauri.
    #[cfg(windows)]
    if shell_log::consume_interrupted_startup().is_some() {
        if let Ok(updated) = crate::beta_features::disable_custom_dock_flag() {
            notify_config_changed(&updated);
        }
        let _ = std::thread::Builder::new()
            .name("pulse-shell-recover".to_owned())
            .spawn(windows::recover_orphaned_session_if_needed);
        return;
    }

    let config = crate::beta_features::load();
    if config.custom_dock && is_supported() {
        // Inicia em thread dedicada após a janela principal do Tauri subir o loop
        // de mensagens (evita deadlock com WM_SETTINGCHANGE / ABM_SETPOS no boot).
        let _ = std::thread::Builder::new()
            .name("pulse-shell-init".to_owned())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(350));
                // Linux: a Dock e a Barra Superior só aparecem depois da splash
                // (boot_complete), senão piscam por cima da abertura. O limite
                // evita esperar para sempre se a splash não for encerrada.
                #[cfg(target_os = "linux")]
                {
                    let deadline = std::time::Instant::now()
                        + std::time::Duration::from_millis(crate::splash::WATCHDOG_MS + 1_000);
                    while crate::splash::is_expected() && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                if let Err(err) = apply_config(&config) {
                    crate::debug::record("custom_dock_init", 0, Err(&err));
                }
                // Autostart: o KScreen e o plasmashell ainda podem estar assentando.
                #[cfg(target_os = "linux")]
                linux_display::schedule_boot_rechecks();
            });
    } else {
        #[cfg(windows)]
        {
            let _ = std::thread::Builder::new()
                .name("pulse-shell-recover".to_owned())
                .spawn(windows::recover_orphaned_session_if_needed);
        }
        // Linux: um ocultamento do painel do Plasma que sobrou de uma queda é desfeito.
        #[cfg(target_os = "linux")]
        {
            let _ = std::thread::Builder::new()
                .name("pulse-shell-recover".to_owned())
                .spawn(|| linux_panel::recover_pending_if_disabled(false));
        }
    }
}

pub fn notify_config_changed(config: &BetaFeaturesConfig) {
    if let Some(app) = clone_app_handle() {
        let _ = app.emit("pulse://beta-features-changed", config);
    }
}

pub fn open_main_window() {
    if let Some(app) = clone_app_handle() {
        tauri::async_runtime::spawn(async move {
            let _ = crate::tray::show_main_window(app);
        });
    }
}

/// Encerra o Pulse a partir da Barra Superior. Roda fora da thread da barra:
/// `shutdown` derruba as janelas do Shell e não pode esperar a própria thread.
pub fn exit_pulse_from_shell() {
    if let Some(app) = clone_app_handle() {
        tauri::async_runtime::spawn(async move {
            crate::tray::exit_app(app);
        });
    }
}

pub fn open_main_module(module: &str) {
    if let Some(app) = clone_app_handle() {
        let target = module.to_owned();
        tauri::async_runtime::spawn(async move {
            let _ = crate::tray::show_main_module(app, target);
        });
    }
}

pub fn open_beta_settings_in_main() {
    open_main_module("Recursos Beta");
}

/// Abre ou foca a janela standalone do Explorador de Arquivos do Pulse (`"files"`),
/// substituindo o Windows Explorer sem precisar abrir a janela principal inteira.
pub fn open_standalone_files_window() {
    if let Some(app) = clone_app_handle() {
        tauri::async_runtime::spawn(async move {
            let _ = crate::tray::show_files_window_sync(app, None);
        });
    }
}

/// Revela a Dock quando o Pulse Runner é acionado pela tecla Windows.
/// No-op fora do Windows ou quando o Pulse Shell está desligado.
pub fn reveal_dock_from_shortcut() {
    #[cfg(windows)]
    {
        if is_supported() {
            dock_window::reveal_from_shortcut();
        }
    }
}

/// Mantém a Dock visível enquanto o Pulse Runner estiver aberto (inclusive em
/// tela cheia), liberando-a quando ele fecha.
pub fn set_dock_hold(hold: bool) {
    #[cfg(windows)]
    {
        if is_supported() {
            dock_window::hold_from_shortcut(hold);
        }
    }
}

/// Abre o Pulse Runner (atalho a partir da Barra Superior).
pub fn open_launcher_from_shell() {
    if let Some(app) = clone_app_handle() {
        tauri::async_runtime::spawn(async move {
            crate::launcher::toggle_launcher_window(&app);
        });
    }
}

#[cfg(windows)]
pub fn trigger_emergency_restore_from_shell() {
    std::thread::spawn(|| {
        windows::restore_taskbar_and_stop();
        if let Ok(updated) = crate::beta_features::disable_custom_dock_flag() {
            notify_config_changed(&updated);
        }
        crate::debug::record("custom_dock_restore_taskbar", 0, Ok(()));
    });
}

/// Retângulo do monitor em pixels físicos, independente da API do SO.
#[cfg(any(windows, target_os = "linux"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupMonitor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(windows)]
impl From<::windows::Win32::Foundation::RECT> for PopupMonitor {
    fn from(rect: ::windows::Win32::Foundation::RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

#[cfg(windows)]
pub fn toggle_quick_panel_at(
    anchor_center_x: i32,
    bar_bottom_y: i32,
    monitor: ::windows::Win32::Foundation::RECT,
    scale: f32,
) {
    toggle_shell_popup_at("full", anchor_center_x, bar_bottom_y, monitor, scale);
}

#[cfg(any(windows, target_os = "linux"))]
const POPUP_MARGIN_LOGICAL: f64 = 8.0;

#[cfg(any(windows, target_os = "linux"))]
fn popup_mode_slot() -> &'static Mutex<String> {
    static LAST_POPUP_MODE: OnceLock<Mutex<String>> = OnceLock::new();
    LAST_POPUP_MODE.get_or_init(|| Mutex::new(String::new()))
}

/// Modo do último popup pedido (`full` = Painel rápido; vazio = nenhum ainda).
#[cfg(any(windows, target_os = "linux"))]
fn current_popup_mode() -> String {
    popup_mode_slot()
        .lock()
        .map(|mode| mode.clone())
        .unwrap_or_default()
}

/// Grava o modo do popup que vai abrir. O ícone da bandeja abre o Painel
/// rápido (`full`), então ele também grava aqui: o front lê o modo por
/// comando e não pode receber o modo anterior (de um widget da Dock/Barra).
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn set_popup_mode(mode: &str) {
    if let Ok(mut slot) = popup_mode_slot().lock() {
        *slot = mode.to_owned();
    }
}

/// Modo vigente do popup do Shell / Painel rápido. O front consulta ao montar
/// e ao voltar ao primeiro plano: o evento `pulse://flyout-mode` sai antes do
/// `show()` e se perde quando o WebView2 da bandeja ainda está subindo ou
/// voltando do `TrySuspend`; sem esta leitura o painel caía no modo padrão.
#[tauri::command]
pub fn get_shell_popup_mode() -> String {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let mode = current_popup_mode();
        if mode.is_empty() {
            "full".to_owned()
        } else {
            mode
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        "full".to_owned()
    }
}

/// Âncora do último popup aberto pelo Shell (Barra Superior ou Dock), usada por
/// `resize_tray_flyout` para manter o popup acima da Dock (ou abaixo da barra)
/// quando o conteúdo muda de altura após a abertura.
#[cfg(any(windows, target_os = "linux"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PopupAnchor {
    pub edge: PopupEdge,
    pub monitor: PopupMonitor,
}

#[cfg(any(windows, target_os = "linux"))]
fn popup_anchor_slot() -> &'static Mutex<Option<PopupAnchor>> {
    static LAST_POPUP_ANCHOR: OnceLock<Mutex<Option<PopupAnchor>>> = OnceLock::new();
    LAST_POPUP_ANCHOR.get_or_init(|| Mutex::new(None))
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn current_popup_anchor() -> Option<PopupAnchor> {
    popup_anchor_slot().lock().ok().and_then(|g| *g)
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn clear_popup_anchor() {
    if let Ok(mut g) = popup_anchor_slot().lock() {
        *g = None;
    }
}

/// Fecha o popup da Barra Superior, se estiver aberto. Usado pelo duplo clique
/// nos widgets de recurso, que abre o Desempenho no lugar do painel.
#[cfg(any(windows, target_os = "linux"))]
pub fn hide_shell_popup() {
    clear_popup_anchor();
    if let Some(app) = clone_app_handle() {
        tauri::async_runtime::spawn(async move {
            if let Some(flyout) = app.get_webview_window("tray-flyout") {
                if flyout.is_visible().unwrap_or(false) {
                    let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", false);
                    let _ = flyout.hide();
                    crate::webview_memory::on_window_hidden(&flyout);
                }
            }
            if let Ok(mut mode) = popup_mode_slot().lock() {
                mode.clear();
            }
        });
    }
}

/// Abre (ou fecha se já estiver no mesmo modo) o popup modular da Barra Superior
/// reutilizando a única instância WebView2 (`tray-flyout`) para manter RAM mínima (< 80 MB).
#[cfg(windows)]
pub fn toggle_shell_popup_at(
    mode: &'static str,
    anchor_center_x: i32,
    bar_bottom_y: i32,
    monitor: ::windows::Win32::Foundation::RECT,
    scale: f32,
) {
    toggle_shell_popup(
        mode,
        anchor_center_x,
        PopupEdge::Below(bar_bottom_y),
        monitor.into(),
        scale,
    );
}

/// Variante da Dock: o popup abre **acima** de `anchor_top_y` (topo da pílula).
#[cfg(windows)]
pub fn toggle_shell_popup_above(
    mode: &'static str,
    anchor_center_x: i32,
    anchor_top_y: i32,
    monitor: ::windows::Win32::Foundation::RECT,
    scale: f32,
) {
    toggle_shell_popup(
        mode,
        anchor_center_x,
        PopupEdge::Above(anchor_top_y),
        monitor.into(),
        scale,
    );
}

/// Borda da âncora do popup: abaixo da Barra Superior ou acima da Dock.
#[cfg(any(windows, target_os = "linux"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PopupEdge {
    Below(i32),
    Above(i32),
}

/// Posição vertical do popup, sempre inteiro dentro do monitor.
#[cfg(any(windows, target_os = "linux"))]
fn popup_y(edge: PopupEdge, flyout_h: i32, margin: i32, monitor: PopupMonitor) -> i32 {
    match edge {
        PopupEdge::Below(bar_bottom_y) => {
            let max_y = (monitor.bottom - flyout_h - margin).max(bar_bottom_y + margin);
            (bar_bottom_y + margin).min(max_y)
        }
        PopupEdge::Above(top_y) => (top_y - margin - flyout_h).max(monitor.top + margin),
    }
}

/// Posição vertical (px físicos) para um popup ancorado em `anchor` com altura `logical_h`.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn popup_y_for_anchor(anchor: PopupAnchor, logical_h: f64, scale: f64) -> i32 {
    let margin = (POPUP_MARGIN_LOGICAL * scale).round() as i32;
    let flyout_h = (logical_h * scale).round() as i32;
    popup_y(anchor.edge, flyout_h, margin, anchor.monitor)
}

/// Altura lógica máxima disponível entre a borda da âncora e o limite do monitor,
/// evitando que o popup cresça sobre a Dock ou saia da tela.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn popup_max_logical_height(anchor: PopupAnchor, scale: f64) -> f64 {
    let margin = (POPUP_MARGIN_LOGICAL * scale).round() as i32;
    let available_phys = match anchor.edge {
        PopupEdge::Above(top_y) => top_y - anchor.monitor.top - margin * 2,
        PopupEdge::Below(bar_bottom_y) => anchor.monitor.bottom - bar_bottom_y - margin * 2,
    };
    (f64::from(available_phys) / scale).clamp(240.0, 740.0)
}

/// Modos aceitos pelo popup do Shell (`TrayFlyout` ouve `pulse://flyout-mode`).
#[cfg(any(windows, target_os = "linux"))]
pub fn popup_mode(raw: &str) -> Option<&'static str> {
    const MODES: &[&str] = &[
        "full",
        "audio",
        "media",
        "quotas",
        "clock",
        "peripherals",
        "cpu",
        "ram",
        "gpu",
        "network",
        "brightness",
        "transcripts",
        "github",
    ];
    MODES.iter().copied().find(|mode| *mode == raw)
}

#[cfg(any(windows, target_os = "linux"))]
fn toggle_shell_popup(
    mode: &'static str,
    anchor_center_x: i32,
    edge: PopupEdge,
    monitor: PopupMonitor,
    scale: f32,
) {
    let mode_slot = popup_mode_slot();

    let Some(app) = clone_app_handle() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let Some(flyout) = app.get_webview_window("tray-flyout") else {
            return;
        };
        let was_visible = flyout.is_visible().unwrap_or(false);
        let same_mode = mode_slot
            .lock()
            .map(|g| g.as_str() == mode)
            .unwrap_or(false);

        if was_visible && same_mode {
            clear_popup_anchor();
            let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", false);
            let _ = flyout.hide();
            crate::webview_memory::on_window_hidden(&flyout);
            return;
        }
        if let Ok(mut g) = mode_slot.lock() {
            *g = mode.to_owned();
        }
        if let Ok(mut g) = popup_anchor_slot().lock() {
            *g = Some(PopupAnchor { edge, monitor });
        }

        let (logical_w, logical_h) = match mode {
            "audio" => (360.0, 380.0),
            "media" => (360.0, 320.0),
            "quotas" => (360.0, 350.0),
            "clock" => (340.0, 540.0),
            "peripherals" => (360.0, 320.0),
            // Painéis por recurso: 10 linhas + cabeçalho e rodapé.
            "cpu" | "ram" | "gpu" | "network" => (400.0, 560.0),
            // Listas roláveis: ditados e reuniões; PRs, revisões e CI.
            "transcripts" | "github" => (400.0, 560.0),
            _ => (390.0, 620.0),
        };
        let _ = flyout.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
            logical_w, logical_h,
        )));

        let s = if scale.is_finite() && scale > 0.0 {
            f64::from(scale)
        } else {
            1.0
        };
        let flyout_w = (logical_w * s).round() as i32;
        let margin = (POPUP_MARGIN_LOGICAL * s).round() as i32;
        let min_x = monitor.left + margin;
        let max_x = (monitor.right - flyout_w - margin).max(min_x);
        let pos_x = (anchor_center_x - flyout_w / 2).clamp(min_x, max_x);
        let pos_y = popup_y_for_anchor(PopupAnchor { edge, monitor }, logical_h, s);

        crate::webview_memory::on_window_shown(&flyout);
        let _ = app.emit_to("tray-flyout", "pulse://flyout-mode", mode);
        // O tamanho muda por modo: recorta de novo antes de mostrar.
        crate::window_shape::apply_rounded(&flyout, 20.0);
        let _ = flyout.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
            pos_x, pos_y,
        )));
        let _ = flyout.show();
        let _ = flyout.set_focus();
        let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", true);
        crate::debug::record_message(
            "shell_popup",
            0,
            "ok",
            &format!("modo={mode} reexibicao={was_visible}"),
        );
    });
}

pub fn apply_config(config: &BetaFeaturesConfig) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::apply_config(config)
    }
    #[cfg(target_os = "linux")]
    {
        match clone_app_handle() {
            Some(app) => apply_linux_shell(&app, config),
            None if config.custom_dock => {
                Err("O Pulse ainda não terminou de iniciar o Pulse Shell.".to_owned())
            }
            None => Ok(()),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        if config.custom_dock {
            Err(
                "A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11."
                    .to_owned(),
            )
        } else {
            Ok(())
        }
    }
}

/// Linux: Barra Superior, depois Dock e por fim o painel do Plasma. Só a falha da
/// Barra devolve erro (o chamador desliga o Shell); Dock e painel registram o
/// problema no status sem derrubar a barra que já funciona.
#[cfg(target_os = "linux")]
fn apply_linux_shell(app: &AppHandle, config: &BetaFeaturesConfig) -> Result<(), String> {
    linux_topbar::apply_config(app, config)?;
    if config.custom_dock {
        // Troca de monitor/resolução reaplica a geometria (o `WM_DISPLAYCHANGE` do Windows).
        linux_display::watch(app);
    }
    if let Err(err) = linux_dock::apply_config(app, config) {
        crate::debug::record("custom_dock_dock", 0, Err(&err));
    }
    if config.custom_dock && config.dock_hide_native_taskbar {
        if let Err(err) = linux_panel::hide_native_panel() {
            crate::debug::record("custom_dock_panel_hide", 0, Err(&err));
        }
    } else if let Err(err) = linux_panel::restore_native_panel() {
        crate::debug::record("custom_dock_panel_restore", 0, Err(&err));
    }
    Ok(())
}

pub fn shutdown() {
    #[cfg(windows)]
    {
        windows::shutdown();
    }
    #[cfg(target_os = "linux")]
    {
        // O painel volta primeiro: se algo travar adiante, o desktop já está inteiro.
        if let Err(err) = linux_panel::restore_native_panel() {
            crate::debug::record("custom_dock_panel_restore", 0, Err(&err));
        }
        if let Some(app) = clone_app_handle() {
            linux_dock::stop(&app);
            linux_topbar::stop(&app);
        }
    }
}

pub fn status() -> DockStatus {
    #[cfg(windows)]
    {
        windows::status()
    }
    #[cfg(target_os = "linux")]
    {
        DockStatus {
            supported: true,
            running: clone_app_handle().is_some_and(|app| linux_topbar::is_running(&app)),
            native_taskbar_hidden: linux_panel::is_hidden(),
            watchdog_active: false,
            item_count: linux_dock::item_count(),
            engine: linux_topbar::engine_label(),
            unavailable_reason: None,
            last_error: linux_topbar::last_error().or_else(linux_dock::last_error),
            dock_available: true,
            platform_note: Some(linux_dock::platform_note()),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        DockStatus {
            supported: false,
            running: false,
            native_taskbar_hidden: false,
            watchdog_active: false,
            item_count: 0,
            engine: "Win32 + Direct2D (Shell)",
            unavailable_reason: Some(
                "A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11."
                    .to_owned(),
            ),
            last_error: None,
            dock_available: false,
            platform_note: None,
        }
    }
}

#[tauri::command]
pub fn get_dock_status() -> DockStatus {
    status()
}

#[tauri::command]
pub async fn restore_windows_taskbar(app: AppHandle) -> Result<DockStatus, String> {
    #[cfg(windows)]
    {
        let _ = tauri::async_runtime::spawn_blocking(windows::restore_taskbar_and_stop).await;
    }
    #[cfg(target_os = "linux")]
    let panel_error = {
        let _ = tauri::async_runtime::spawn_blocking(shutdown).await;
        // `shutdown` engole o erro; repete para devolver o motivo à interface.
        tauri::async_runtime::spawn_blocking(linux_panel::restore_native_panel)
            .await
            .ok()
            .and_then(Result::err)
    };
    let updated = crate::beta_features::disable_custom_dock_flag()?;
    let _ = app.emit("pulse://beta-features-changed", &updated);
    crate::debug::record("custom_dock_restore_taskbar", 0, Ok(()));
    #[cfg(target_os = "linux")]
    if let Some(err) = panel_error {
        return Err(err);
    }
    Ok(status())
}

#[tauri::command]
pub async fn list_dock_candidates() -> Result<Vec<DockAppCandidate>, String> {
    // Um panic no worker não pode virar `[]`: a aba da Dock mostraria "nenhum
    // aplicativo" como se a varredura tivesse concluído sem nada.
    let started = std::time::Instant::now();
    #[cfg(windows)]
    let result = tauri::async_runtime::spawn_blocking(windows::list_candidates)
        .await
        .map_err(|cause| format!("Não foi possível listar os aplicativos da Dock: {cause}"));
    #[cfg(target_os = "linux")]
    let result = tauri::async_runtime::spawn_blocking(linux_dock::list_candidates)
        .await
        .map_err(|cause| format!("Não foi possível listar os aplicativos da Dock: {cause}"));
    #[cfg(not(any(windows, target_os = "linux")))]
    let result: Result<Vec<DockAppCandidate>, String> = Ok(Vec::new());
    if result.is_err() {
        crate::debug::record_result(
            "dock_list_candidates",
            started.elapsed().as_millis(),
            &result,
            "Não foi possível listar os aplicativos da Dock",
        );
    }
    result
}

/// Telemetria dos widgets da Barra Superior webview (Linux). Em outras
/// plataformas devolve `supported: false`: a barra do Windows lê o feed nativo.
#[tauri::command]
pub async fn get_shell_topbar_snapshot(
    force_volume: Option<bool>,
    force_peripherals: Option<bool>,
) -> Result<ShellTopbarSnapshotPayload, String> {
    #[cfg(target_os = "linux")]
    {
        let started = std::time::Instant::now();
        let force_volume = force_volume.unwrap_or(false);
        let force_peripherals = force_peripherals.unwrap_or(false);
        let result = tauri::async_runtime::spawn_blocking(move || {
            linux_topbar::collect_snapshot(force_volume, force_peripherals)
        })
        .await
        .map_err(|cause| format!("A leitura da Barra Superior falhou: {cause}"));
        if result.is_err() {
            crate::debug::record_result(
                "shell_topbar_snapshot",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível ler a Barra Superior",
            );
        }
        result
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (force_volume, force_peripherals);
        Ok(ShellTopbarSnapshotPayload::default())
    }
}

#[cfg(target_os = "linux")]
pub type ShellTopbarSnapshotPayload = linux_topbar::ShellTopbarSnapshot;

#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellTopbarSnapshotPayload {
    pub supported: bool,
}

/// Abre (ou fecha, se já estiver no mesmo modo) o popup de um widget da Barra
/// Superior webview, ancorado em `anchor_x` (px CSS a partir da borda esquerda).
#[tauri::command]
pub fn shell_topbar_toggle_popup(mode: String, anchor_x: f64) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let mode = popup_mode(mode.trim()).ok_or_else(|| format!("Popup desconhecido: {mode}"))?;
        let app = clone_app_handle().ok_or_else(|| "Pulse ainda iniciando.".to_owned())?;
        let (center_x, bar_bottom, monitor, scale) = linux_topbar::popup_anchor(&app, anchor_x)
            .ok_or_else(|| "A Barra Superior não está aberta.".to_owned())?;
        toggle_shell_popup(mode, center_x, PopupEdge::Below(bar_bottom), monitor, scale);
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (mode, anchor_x);
        Err("Os popups da Barra Superior webview existem só no Linux.".to_owned())
    }
}

/// Fecha o popup aberto pela Barra Superior (duplo clique abre o Desempenho).
#[tauri::command]
pub fn shell_topbar_hide_popup() {
    #[cfg(any(windows, target_os = "linux"))]
    hide_shell_popup();
}

#[cfg(target_os = "linux")]
pub type ShellDockSnapshotPayload = linux_dock::ShellDockSnapshot;

#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellDockSnapshotPayload {
    pub supported: bool,
}

/// Itens da Dock webview (Linux): janelas abertas agrupadas por app + fixados.
#[tauri::command]
pub async fn get_shell_dock_snapshot() -> Result<ShellDockSnapshotPayload, String> {
    #[cfg(target_os = "linux")]
    {
        let started = std::time::Instant::now();
        let result = tauri::async_runtime::spawn_blocking(linux_dock::collect_snapshot)
            .await
            .map_err(|cause| format!("A leitura da Dock falhou: {cause}"));
        if result.is_err() {
            crate::debug::record_result(
                "shell_dock_snapshot",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível ler a Dock",
            );
        }
        result
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(ShellDockSnapshotPayload::default())
    }
}

/// Ícones (data URL PNG/SVG) por identificador; `null` quando não há ícone.
#[tauri::command]
pub async fn get_shell_dock_icons(
    ids: Vec<String>,
) -> Result<std::collections::HashMap<String, Option<String>>, String> {
    #[cfg(target_os = "linux")]
    {
        let started = std::time::Instant::now();
        let result = tauri::async_runtime::spawn_blocking(move || linux_dock::icons_for(ids))
            .await
            .map_err(|cause| format!("A leitura dos ícones da Dock falhou: {cause}"));
        if result.is_err() {
            crate::debug::record_result(
                "shell_dock_icons",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível ler os ícones da Dock",
            );
        }
        result
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = ids;
        Ok(std::collections::HashMap::new())
    }
}

/// Clique num ícone da Dock: abre, ativa, cicla ou minimiza.
#[tauri::command]
pub async fn shell_dock_activate(key: String) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || linux_dock::activate_item(&key))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = key;
        Err("A Dock webview existe só no Linux.".to_owned())
    }
}

/// Entradas do menu de contexto de um ícone da Dock (renderizado em HTML).
#[tauri::command]
pub async fn shell_dock_context_menu(key: String) -> Result<Vec<DockMenuEntry>, String> {
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || linux_dock::context_menu_entries(&key))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = key;
        Err("A Dock webview existe só no Linux.".to_owned())
    }
}

/// Executa uma entrada do menu de contexto (`launch`, `togglePin`, `close`).
#[tauri::command]
pub async fn shell_dock_menu_action(key: String, action: String) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || linux_dock::run_menu_action(&key, &action))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (key, action);
        Err("A Dock webview existe só no Linux.".to_owned())
    }
}

/// Nova ordem dos ícones após arrastar na Dock (chaves dos itens, da esquerda para a direita).
#[tauri::command]
pub async fn shell_dock_reorder(keys: Vec<String>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let started = std::time::Instant::now();
        let result = tauri::async_runtime::spawn_blocking(move || linux_dock::reorder_items(&keys))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map(|_| ()));
        if result.is_err() {
            crate::debug::record_result(
                "shell_dock_reorder",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível salvar a ordem da Dock",
            );
        }
        result
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = keys;
        Err("A Dock webview existe só no Linux.".to_owned())
    }
}

/// Região da janela da Dock que recebe cliques: `pill`, `expanded` ou `full`.
#[tauri::command]
pub async fn shell_dock_set_input(mode: String) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let app = clone_app_handle().ok_or_else(|| "Pulse ainda iniciando.".to_owned())?;
        let mode = linux_dock::InputMode::parse(&mode)
            .ok_or_else(|| "Modo de entrada inválido.".to_owned())?;
        linux_dock::set_input_mode(&app, mode)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = mode;
        Err("A Dock webview existe só no Linux.".to_owned())
    }
}

/// Tamanho do conteúdo da Dock (px CSS); a janela acompanha e fica centralizada.
#[tauri::command]
pub async fn shell_dock_set_layout(
    width: f64,
    height: f64,
    reserve: f64,
    pill_width: f64,
    menu_open: bool,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let app = clone_app_handle().ok_or_else(|| "Pulse ainda iniciando.".to_owned())?;
        tauri::async_runtime::spawn_blocking(move || {
            linux_dock::set_layout(&app, width, height, reserve, pill_width, menu_open)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (width, height, reserve, pill_width, menu_open);
        Err("A Dock webview existe só no Linux.".to_owned())
    }
}

/// Itens da bandeja do sistema (StatusNotifierItem) para a Barra Superior (Linux).
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShellTrayPayload {
    pub supported: bool,
    pub items: Vec<ShellTrayItem>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellTrayItem {
    pub key: String,
    pub title: String,
    pub icon: Option<String>,
    pub needs_attention: bool,
    pub is_menu: bool,
}

#[tauri::command]
pub async fn get_shell_tray_items() -> Result<ShellTrayPayload, String> {
    #[cfg(target_os = "linux")]
    {
        let started = std::time::Instant::now();
        let result = tauri::async_runtime::spawn_blocking(|| {
            let (items, error) = linux_tray::snapshot();
            ShellTrayPayload {
                supported: true,
                items: items
                    .into_iter()
                    .map(|i| ShellTrayItem {
                        key: i.key,
                        title: i.title,
                        icon: i.icon,
                        needs_attention: i.needs_attention,
                        is_menu: i.is_menu,
                    })
                    .collect(),
                error,
            }
        })
        .await
        .map_err(|cause| format!("A leitura da bandeja do sistema falhou: {cause}"));
        if result.is_err() {
            crate::debug::record_result(
                "shell_tray_items",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível ler a bandeja do sistema",
            );
        }
        result
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(ShellTrayPayload::default())
    }
}

/// Clique num ícone da bandeja: `primary`, `secondary` ou `middle`.
/// Traz ao primeiro plano a janela de título `title` deste processo (X11).
#[cfg(target_os = "linux")]
pub fn raise_own_window(title: &str) {
    let pid = std::process::id();
    if let Ok(windows) = linux_windows::list_task_windows() {
        if let Some(window) = windows
            .iter()
            .find(|w| w.pid == Some(pid) && w.title == title)
        {
            let _ = linux_windows::activate(window.id);
        }
    }
}

/// Itens do menu do botão Pulse no Linux, na mesma ordem do menu Win32
/// (`topbar.rs::open_pulse_menu`). `0` é separador.
#[cfg(target_os = "linux")]
pub mod brand_menu {
    pub const OPEN_PULSE: i32 = 1;
    pub const OPEN_PERF: i32 = 2;
    pub const OPEN_FILES: i32 = 3;
    pub const OPEN_STORAGE: i32 = 4;
    pub const OPEN_QUOTAS: i32 = 5;
    pub const OPEN_BETA: i32 = 6;
    pub const LOCK: i32 = 10;
    pub const SLEEP: i32 = 11;
    pub const RESTART: i32 = 12;
    pub const SHUTDOWN: i32 = 13;
    pub const LOGOUT: i32 = 14;
    pub const RESTORE_PANEL: i32 = 20;
    pub const EXIT: i32 = 21;

    pub fn model(restore_label: &str) -> Vec<(i32, String)> {
        [
            (OPEN_PULSE, "Abrir Pulse"),
            (OPEN_PERF, "Desempenho"),
            (OPEN_FILES, "Arquivos"),
            (OPEN_STORAGE, "Armazenamento"),
            (OPEN_QUOTAS, "Assinaturas de IA"),
            (OPEN_BETA, "Recursos Beta"),
            (0, ""),
            (LOCK, "Bloquear tela"),
            (SLEEP, "Suspender"),
            (RESTART, "Reiniciar…"),
            (SHUTDOWN, "Desligar…"),
            (LOGOUT, "Encerrar sessão…"),
            (0, ""),
            (RESTORE_PANEL, restore_label),
            (EXIT, "Sair do Pulse"),
        ]
        .into_iter()
        .map(|(id, label)| (id, label.to_owned()))
        .collect()
    }
}

/// Desliga o Pulse Shell e devolve o painel nativo (mesmo caminho do botão da
/// tela Recursos Beta). Roda fora do thread do GTK: `shutdown` fecha a barra.
#[cfg(target_os = "linux")]
fn restore_native_panel_from_shell() {
    std::thread::spawn(|| {
        shutdown();
        match crate::beta_features::disable_custom_dock_flag() {
            Ok(updated) => notify_config_changed(&updated),
            Err(err) => crate::debug::record("custom_dock_restore_taskbar", 0, Err(&err)),
        }
        crate::debug::record("custom_dock_restore_taskbar", 0, Ok(()));
    });
}

#[cfg(target_os = "linux")]
fn run_power_action(action: linux_controls::PowerAction) {
    std::thread::spawn(move || {
        let result = linux_controls::power(action);
        crate::debug::record(
            "custom_dock_power_action",
            0,
            result.as_ref().map(|_| ()).map_err(String::as_str),
        );
    });
}

/// Menu do botão Pulse da barra (clique direito): mesmas opções do Windows.
#[tauri::command]
pub async fn shell_brand_menu(anchor_x: f64) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use linux_controls::PowerAction;
        use linux_tray::MenuEntry;
        let entries = brand_menu::model(linux_controls::native_panel_label())
            .into_iter()
            .map(|(id, label)| MenuEntry {
                id,
                separator: id == 0,
                label,
                enabled: true,
                check: None,
                children: Vec::new(),
            })
            .collect();
        let app = clone_app_handle().ok_or_else(|| "App indisponível.".to_owned())?;
        linux_menu::popup(&app, entries, anchor_x, move |id| match id {
            brand_menu::OPEN_PULSE => open_main_window(),
            brand_menu::OPEN_PERF => open_main_module("Desempenho"),
            brand_menu::OPEN_FILES => open_standalone_files_window(),
            brand_menu::OPEN_STORAGE => open_main_module("Armazenamento"),
            brand_menu::OPEN_QUOTAS => open_main_module("Assinaturas"),
            brand_menu::OPEN_BETA => open_beta_settings_in_main(),
            brand_menu::LOCK => run_power_action(PowerAction::Lock),
            brand_menu::SLEEP => run_power_action(PowerAction::Suspend),
            brand_menu::RESTART => run_power_action(PowerAction::Restart),
            brand_menu::SHUTDOWN => run_power_action(PowerAction::Shutdown),
            brand_menu::LOGOUT => run_power_action(PowerAction::Logout),
            brand_menu::RESTORE_PANEL => restore_native_panel_from_shell(),
            brand_menu::EXIT => exit_pulse_from_shell(),
            _ => {}
        });
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = anchor_x;
        Err("O menu do botão Pulse existe só no Linux.".to_owned())
    }
}

#[cfg(target_os = "linux")]
pub type ShellNetworkStatus = linux_controls::NetworkStatus;

#[cfg(windows)]
pub type ShellNetworkStatus = windows_network::WindowsNetworkStatus;

#[cfg(not(any(target_os = "linux", windows)))]
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellNetworkStatus {
    pub available: bool,
}

#[cfg(not(target_os = "linux"))]
const LINUX_ONLY: &str = "Disponível só na Barra Superior do Linux.";

#[cfg(not(any(target_os = "linux", windows)))]
const SHELL_NETWORK_UNSUPPORTED: &str = "Disponível só na Barra Superior (Windows e Linux).";

/// Conexões ativas e redes Wi-Fi para o popup de rede da Barra Superior.
#[tauri::command]
pub async fn get_shell_network_status(rescan: Option<bool>) -> Result<ShellNetworkStatus, String> {
    #[cfg(target_os = "linux")]
    {
        let started = std::time::Instant::now();
        let rescan = rescan.unwrap_or(false);
        let result =
            tauri::async_runtime::spawn_blocking(move || linux_controls::network_status(rescan))
                .await
                .map_err(|cause| format!("A leitura das conexões de rede falhou: {cause}"));
        if result.is_err() {
            crate::debug::record_result(
                "shell_network_status",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível ler as conexões de rede",
            );
        }
        result
    }
    #[cfg(windows)]
    {
        let started = std::time::Instant::now();
        let rescan = rescan.unwrap_or(false);
        let result =
            tauri::async_runtime::spawn_blocking(move || windows_network::network_status(rescan))
                .await
                .map_err(|cause| format!("A leitura das conexões de rede falhou: {cause}"));
        if result.is_err() {
            crate::debug::record_result(
                "shell_network_status",
                started.elapsed().as_millis(),
                &result,
                "Não foi possível ler as conexões de rede",
            );
        }
        result
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = rescan;
        Ok(ShellNetworkStatus::default())
    }
}

#[tauri::command]
pub async fn shell_network_connect(ssid: String) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let result =
            tauri::async_runtime::spawn_blocking(move || linux_controls::connect_wifi(&ssid))
                .await
                .map_err(|e| e.to_string())?;
        crate::debug::record(
            "custom_dock_network_connect",
            0,
            result.as_ref().map(|_| ()).map_err(String::as_str),
        );
        result
    }
    #[cfg(windows)]
    {
        let result =
            tauri::async_runtime::spawn_blocking(move || windows_network::connect_wifi(&ssid))
                .await
                .map_err(|e| e.to_string())?;
        crate::debug::record(
            "custom_dock_network_connect",
            0,
            result.as_ref().map(|_| ()).map_err(String::as_str),
        );
        result
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = ssid;
        Err(SHELL_NETWORK_UNSUPPORTED.to_owned())
    }
}

#[tauri::command]
pub async fn shell_network_set_wifi(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || linux_controls::set_wifi_enabled(enabled))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || windows_network::set_wifi_enabled(enabled))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = enabled;
        Err(SHELL_NETWORK_UNSUPPORTED.to_owned())
    }
}

#[tauri::command]
pub fn shell_open_network_settings(section: Option<String>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = section;
        hide_shell_popup();
        linux_controls::open_network_settings()
    }
    #[cfg(windows)]
    {
        hide_shell_popup();
        windows_network::open_network_settings(section.as_deref())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = section;
        Err(SHELL_NETWORK_UNSUPPORTED.to_owned())
    }
}

/// Brilho atual da tela interna ligada; `None` sem backlight ajustável.
#[tauri::command]
pub fn get_shell_brightness() -> Option<f64> {
    #[cfg(target_os = "linux")]
    {
        linux_controls::find_backlight()
            .and_then(|b| linux_controls::brightness_percent(b.current, b.max))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Ajusta o brilho da tela interna; devolve o percentual efetivamente aplicado.
#[tauri::command]
pub async fn shell_set_brightness(percent: f64) -> Result<f64, String> {
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || linux_controls::set_brightness(percent))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = percent;
        Err(LINUX_ONLY.to_owned())
    }
}

/// Estado atual dos tocadores de mídia do sistema (MPRIS2 no Linux, SMTC no Windows).
#[tauri::command]
pub async fn get_shell_media_state() -> Result<shell_media::ShellMediaSnapshot, String> {
    tauri::async_runtime::spawn_blocking(shell_media::read_media_state)
        .await
        .map_err(|e| e.to_string())
}

/// Controla o tocador de mídia ativo (`play_pause`, `next`, `previous`, `seek`).
#[tauri::command]
pub async fn shell_media_command(
    player_id: Option<String>,
    action: String,
    position_ms: Option<u64>,
) -> Result<shell_media::ShellMediaSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        shell_media::execute_media_command(player_id.as_deref(), &action, position_ms)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shell_tray_click(key: String, button: String, anchor_x: f64) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let click =
            linux_tray::TrayClick::parse(&button).ok_or_else(|| "Botão inválido.".to_owned())?;
        // Âncora do menu do app: abaixo do ícone, em px físicos da tela.
        let (x, y) = clone_app_handle()
            .and_then(|app| linux_topbar::popup_anchor(&app, anchor_x))
            .map(|(x, y, _, _)| (x, y))
            .unwrap_or((0, 0));
        tauri::async_runtime::spawn_blocking(move || {
            use linux_tray::TrayClick;
            // Apps que só publicam `dbusmenu` (AppIndicator) não desenham o
            // próprio menu: o Pulse o mostra, em vez de falhar em silêncio.
            let show_menu = |key: &str| -> bool {
                let Ok(Some((menu_path, entries))) = linux_tray::fetch_menu(key) else {
                    return false;
                };
                let Some(app) = clone_app_handle() else {
                    return false;
                };
                let key = key.to_owned();
                linux_menu::popup(&app, entries, anchor_x, move |id| {
                    let _ = linux_tray::menu_event(&key, &menu_path, id);
                });
                true
            };
            match click {
                TrayClick::Secondary => {
                    if show_menu(&key) {
                        return Ok(());
                    }
                    linux_tray::click_item(&key, click, x, y)
                }
                TrayClick::Primary => match linux_tray::click_item(&key, click, x, y) {
                    Ok(()) => Ok(()),
                    Err(err) => {
                        if show_menu(&key) {
                            Ok(())
                        } else {
                            Err(err)
                        }
                    }
                },
                TrayClick::Middle => linux_tray::click_item(&key, click, x, y),
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (key, button, anchor_x);
        Err("A bandeja do Shell existe só no Linux.".to_owned())
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod popup_anchor_tests {
    use super::*;

    const MONITOR_1080P: PopupMonitor = PopupMonitor {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn above_dock_keeps_bottom_above_pill_when_height_grows() {
        // Dock ocupa os últimos 74px físicos (topo da pílula em y = 1006).
        let anchor = PopupAnchor {
            edge: PopupEdge::Above(1006),
            monitor: MONITOR_1080P,
        };
        let scale = 1.25;
        let margin = (POPUP_MARGIN_LOGICAL * scale).round() as i32; // 10px

        for logical_h in [420.0_f64, 540.0, 585.0] {
            let y = popup_y_for_anchor(anchor, logical_h, scale);
            let phys_h = (logical_h * scale).round() as i32;
            assert_eq!(
                y + phys_h,
                1006 - margin,
                "borda inferior do popup (altura lógica {logical_h}) invadiu a Dock"
            );
            assert!(y >= MONITOR_1080P.top + margin);
        }
    }

    #[test]
    fn above_dock_caps_height_to_space_above_dock() {
        // Monitor compacto (720px) com Dock no topo em y = 640.
        let monitor = PopupMonitor {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        };
        let anchor = PopupAnchor {
            edge: PopupEdge::Above(640),
            monitor,
        };
        let max_h = popup_max_logical_height(anchor, 1.0);
        // 640 - 0 - 16 = 624px disponíveis acima da Dock.
        assert_eq!(max_h, 624.0);
        let y = popup_y_for_anchor(anchor, max_h, 1.0);
        assert_eq!(y, 8);
        assert_eq!(y + max_h as i32, 632);
    }

    #[test]
    fn below_topbar_stays_below_bar_and_inside_monitor() {
        let anchor = PopupAnchor {
            edge: PopupEdge::Below(32),
            monitor: MONITOR_1080P,
        };
        let y = popup_y_for_anchor(anchor, 560.0, 1.0);
        assert_eq!(y, 40);
        assert_eq!(popup_max_logical_height(anchor, 1.0), 740.0);
    }

    /// O front lê o modo por comando quando o evento `pulse://flyout-mode` se
    /// perde na abertura (WebView2 subindo/suspenso). O comando tem de devolver
    /// o último modo pedido e nunca vazio — Painel rápido (`full`) é o padrão.
    #[test]
    fn get_shell_popup_mode_devolve_o_ultimo_modo_pedido() {
        set_popup_mode("cpu");
        assert_eq!(current_popup_mode(), "cpu");
        assert_eq!(get_shell_popup_mode(), "cpu");

        // Caminho do ícone da bandeja: sobrescreve o modo do widget anterior.
        set_popup_mode("full");
        assert_eq!(get_shell_popup_mode(), "full");

        // Sem popup aberto desde o arranque (slot vazio) o padrão é `full`.
        if let Ok(mut slot) = popup_mode_slot().lock() {
            slot.clear();
        }
        assert_eq!(get_shell_popup_mode(), "full");
    }
}
