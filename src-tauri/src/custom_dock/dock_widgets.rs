//! Comandos dos widgets da Dock webview (Linux): leituras de CPU/RAM, tocador
//! ativo e Lixeira, e as ações de abrir Downloads/Lixeira e esvaziar.
//!
//! No Windows a Dock é Direct2D e lê o feed de telemetria direto
//! (`dock_window::widgets`); estes comandos compilam em qualquer plataforma,
//! mas só a Dock do Linux os chama. Nunca inventam zeros: a primeira leitura
//! de CPU (sem intervalo de referência) e falhas viram `None`.

use super::shell_media::{sample_active_summary, ShellMediaSummary};
use super::shell_widgets::{sample_dock_quotas, DockQuotas};
use crate::beta_features::BetaFeaturesConfig;
use crate::github_activity::GithubDockSummary;
use serde::Serialize;
use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// A Lixeira não é varrida mais de uma vez a cada 5 s (a Dock consulta a cada 2 s).
const TRASH_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShellDockWidgetsSnapshot {
    pub cpu_percent: Option<f64>,
    pub ram_percent: Option<f64>,
    /// Player principal, tocando ou pausado. `None` esconde o tocador.
    pub media: Option<ShellMediaSummary>,
    pub trash_items: Option<u64>,
    pub trash_bytes: Option<u64>,
    /// `None` = widget desligado.
    pub quotas: Option<DockQuotas>,
    pub github: Option<GithubDockSummary>,
}

struct CpuSampler {
    system: sysinfo::System,
    /// A primeira leitura não tem intervalo de referência: não vale como dado.
    primed: bool,
}

fn cpu_sampler() -> &'static Mutex<CpuSampler> {
    static SAMPLER: OnceLock<Mutex<CpuSampler>> = OnceLock::new();
    SAMPLER.get_or_init(|| {
        Mutex::new(CpuSampler {
            system: sysinfo::System::new(),
            primed: false,
        })
    })
}

fn sample_cpu_ram() -> (Option<f64>, Option<f64>) {
    let Ok(mut sampler) = cpu_sampler().lock() else {
        return (None, None);
    };
    sampler.system.refresh_cpu_usage();
    sampler.system.refresh_memory();
    let cpu = if sampler.primed {
        Some(f64::from(sampler.system.global_cpu_usage())).filter(|v| v.is_finite())
    } else {
        None
    };
    sampler.primed = true;
    let total = sampler.system.total_memory();
    let ram = (total > 0).then(|| {
        let used = sampler.system.used_memory().min(total);
        used as f64 / total as f64 * 100.0
    });
    (cpu, ram)
}

/// Última leitura da Lixeira: instante e `(itens, bytes)` (`None` = falhou).
type TrashReading = Option<(Instant, Option<(u64, u64)>)>;

fn trash_cache() -> &'static Mutex<TrashReading> {
    static CACHE: OnceLock<Mutex<TrashReading>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// `(itens, bytes)` da Lixeira, em cache curto. Falha de leitura vira `None`.
fn sample_trash(force: bool) -> Option<(u64, u64)> {
    if !force {
        if let Ok(guard) = trash_cache().lock() {
            if let Some((at, value)) = *guard {
                if at.elapsed() < TRASH_TTL {
                    return value;
                }
            }
        }
    }
    let value = match crate::cleanup_os::query_recycle_bin() {
        Ok((bytes, items)) => Some((items as u64, bytes)),
        Err(err) => {
            crate::debug::record("dock_trash_query", 0, Err(&err));
            None
        }
    };
    if let Ok(mut guard) = trash_cache().lock() {
        *guard = Some((Instant::now(), value));
    }
    value
}

/// Coleta só o que os widgets ligados pedem.
pub fn collect(config: &BetaFeaturesConfig) -> ShellDockWidgetsSnapshot {
    let wants = |id: &str| config.dock_widgets.iter().any(|w| w == id);
    let (cpu_percent, ram_percent) = if wants("system") {
        sample_cpu_ram()
    } else {
        (None, None)
    };
    let media = if wants("media") {
        sample_active_summary()
    } else {
        None
    };
    let trash = if wants("trash") {
        sample_trash(false)
    } else {
        None
    };
    let quotas = wants("quotas").then(|| {
        sample_dock_quotas(
            &config.top_bar_quota_windows,
            &config.top_bar_quota_providers,
        )
    });
    let github = wants("github").then(|| {
        crate::github_activity::poll_in_background();
        crate::github_activity::dock_summary()
    });
    ShellDockWidgetsSnapshot {
        cpu_percent,
        ram_percent,
        media,
        trash_items: trash.map(|(items, _)| items),
        trash_bytes: trash.map(|(_, bytes)| bytes),
        quotas,
        github,
    }
}

/// Leituras dos widgets ligados na configuração salva.
#[tauri::command]
pub async fn get_shell_dock_widgets() -> Result<ShellDockWidgetsSnapshot, String> {
    let started = Instant::now();
    let result = tauri::async_runtime::spawn_blocking(|| collect(&crate::beta_features::load()))
        .await
        .map_err(|cause| format!("A leitura dos widgets da Dock falhou: {cause}"));
    if result.is_err() {
        crate::debug::record_result(
            "shell_dock_widgets",
            started.elapsed().as_millis(),
            &result,
            "Não foi possível ler os widgets da Dock",
        );
    }
    result
}

/// Abre uma pasta no gerenciador de arquivos sem esperar por ele.
fn open_detached(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let program = "xdg-open";
    let mut child = std::process::Command::new(program)
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Não foi possível abrir {target}: {e}"))?;
    // Recolhe o processo quando ele sair, sem prender o comando.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn open_downloads() -> Result<(), String> {
    #[cfg(windows)]
    {
        open_detached("shell:Downloads")
    }
    #[cfg(not(windows))]
    {
        let dir = dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
            .ok_or_else(|| "Pasta Downloads não encontrada.".to_owned())?;
        open_detached(&dir.to_string_lossy())
    }
}

fn open_trash() -> Result<(), String> {
    #[cfg(windows)]
    {
        open_detached("shell:RecycleBinFolder")
    }
    #[cfg(not(windows))]
    {
        // `trash:///` é o URI do GVfs/KIO: Nautilus, Dolphin, Nemo e Thunar entendem.
        open_detached("trash:///")
    }
}

/// Ação de um widget: `downloads:open`, `trash:open`, `trash:empty`,
/// `system:open`, `quotas:module`, `github:web` ou `refresh`. Esvaziar só chega aqui depois da confirmação na Dock.
#[tauri::command]
pub async fn shell_dock_widget_action(action: String) -> Result<ShellDockWidgetsSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        match action.as_str() {
            "downloads:open" => open_downloads()?,
            "trash:open" => open_trash()?,
            "system:open" => super::open_main_module("Desempenho"),
            "quotas:module" => super::open_main_module("Assinaturas"),
            "github:web" => open_detached(crate::github_activity::GITHUB_PULLS_URL)?,
            // Só relê (depois de um comando de mídia, por exemplo).
            "refresh" => {}
            "trash:empty" => {
                if !crate::cleanup_os::empty_recycle_bin() {
                    let err = "A Lixeira não pôde ser esvaziada.".to_owned();
                    crate::debug::record("dock_trash_empty", 0, Err(&err));
                    return Err(err);
                }
                sample_trash(true);
            }
            other => return Err(format!("Ação de widget desconhecida: {other}")),
        }
        Ok(collect(&crate::beta_features::load()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Abre (ou fecha) o popup de um widget **acima** da Dock webview. `anchor_x`
/// e `anchor_top` são px CSS dentro da janela da Dock (centro e topo da pílula).
#[tauri::command]
pub fn shell_dock_toggle_popup(mode: String, anchor_x: f64, anchor_top: f64) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        use tauri::Manager;
        let mode =
            super::popup_mode(mode.trim()).ok_or_else(|| format!("Popup desconhecido: {mode}"))?;
        let app = super::clone_app_handle().ok_or_else(|| "Pulse ainda iniciando.".to_owned())?;
        let window = app
            .get_webview_window("shell-dock")
            .ok_or_else(|| "A Dock não está aberta.".to_owned())?;
        let scale = window.scale_factor().unwrap_or(1.0);
        let origin = window.outer_position().map_err(|e| e.to_string())?;
        let monitor = window
            .current_monitor()
            .ok()
            .flatten()
            .ok_or_else(|| "Monitor da Dock não encontrado.".to_owned())?;
        let pos = monitor.position();
        let size = monitor.size();
        let css = |v: f64| if v.is_finite() { v } else { 0.0 };
        let center_x = origin.x + (css(anchor_x) * scale).round() as i32;
        let top_y = origin.y + (css(anchor_top) * scale).round() as i32;
        super::toggle_shell_popup(
            mode,
            center_x,
            super::PopupEdge::Above(top_y),
            super::PopupMonitor {
                left: pos.x,
                top: pos.y,
                right: pos.x + size.width as i32,
                bottom: pos.y + size.height as i32,
            },
            scale as f32,
        );
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (mode, anchor_x, anchor_top);
        Err("Os popups do Pulse Shell não existem nesta plataforma.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_desligados_nao_coletam_nada() {
        let config = BetaFeaturesConfig {
            dock_widgets: Vec::new(),
            ..BetaFeaturesConfig::default()
        };
        assert_eq!(collect(&config), ShellDockWidgetsSnapshot::default());
    }
}
