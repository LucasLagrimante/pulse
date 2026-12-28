use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, time::Duration};
use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewWindow,
};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TrayPreferences {
    minimize_on_close: bool,
}

fn preferences_file() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("tray-preferences.json")
}

fn load_preferences() -> TrayPreferences {
    fs::read_to_string(preferences_file())
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default()
}

fn save_preferences(preferences: &TrayPreferences) -> Result<(), String> {
    let file = preferences_file();
    let directory = file
        .parent()
        .ok_or_else(|| "Pasta de preferências da bandeja indisponível".to_string())?;
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let content = serde_json::to_string_pretty(preferences).map_err(|error| error.to_string())?;
    fs::write(file, content).map_err(|error| error.to_string())
}

pub fn should_minimize_on_close() -> bool {
    load_preferences().minimize_on_close
}

fn tray_icon_for_theme(theme: &str) -> tauri::image::Image<'static> {
    const SIZE: u32 = 32;
    const SCALE: f32 = 0.6;
    const OFFSET: f32 = 1.6;

    let rail = if theme == "dark" {
        [205, 221, 235]
    } else {
        [61, 82, 101]
    };
    let signal = [239, 143, 18];
    let mut rgba = vec![0; (SIZE * SIZE * 4) as usize];

    let transform = |(x, y): (f32, f32)| (OFFSET + x * SCALE, OFFSET + y * SCALE);
    let rail_path = [
        (8.0, 34.0),
        (8.0, 14.0),
        (8.0, 10.7),
        (10.7, 8.0),
        (14.0, 8.0),
        (34.0, 8.0),
        (37.3, 8.0),
        (40.0, 10.7),
        (40.0, 14.0),
        (40.0, 34.0),
        (40.0, 37.3),
        (37.3, 40.0),
        (34.0, 40.0),
        (20.0, 40.0),
    ]
    .map(transform);

    draw_polyline(&mut rgba, SIZE, &rail_path, 2.8 * SCALE, rail);

    // Colunas de telemetria com esmaecimento da amostra mais antiga para a mais recente,
    // na mesma linguagem visual dos gráficos de CPU e memória do aplicativo.
    const COLUMNS: [(f32, f32); 4] = [(0.34, 0.34), (0.62, 0.55), (0.46, 0.78), (0.82, 1.0)];
    const COLUMN_WIDTH: f32 = 4.5;
    const COLUMN_GAP: f32 = 2.5;
    const BASE_Y: f32 = 37.5;
    const TOP_Y: f32 = 13.0;
    let span =
        COLUMN_WIDTH * COLUMNS.len() as f32 + COLUMN_GAP * (COLUMNS.len().saturating_sub(1)) as f32;
    let start_x = 24.0 - span / 2.0;
    for (index, (height, alpha)) in COLUMNS.iter().enumerate() {
        let x0 = start_x + index as f32 * (COLUMN_WIDTH + COLUMN_GAP);
        let column_top = BASE_Y - height * (BASE_Y - TOP_Y);
        draw_rect(
            &mut rgba,
            SIZE,
            transform((x0, column_top)),
            transform((x0 + COLUMN_WIDTH, BASE_Y)),
            signal,
            *alpha,
        );
    }

    tauri::image::Image::new_owned(rgba, SIZE, SIZE)
}

fn draw_polyline(rgba: &mut [u8], size: u32, points: &[(f32, f32)], width: f32, color: [u8; 3]) {
    let half_width = width / 2.0;
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let mut distance = f32::MAX;

            for pair in points.windows(2) {
                let (x1, y1) = pair[0];
                let (x2, y2) = pair[1];
                let dx = x2 - x1;
                let dy = y2 - y1;
                let length_squared = dx * dx + dy * dy;
                let projection = if length_squared == 0.0 {
                    0.0
                } else {
                    ((px - x1) * dx + (py - y1) * dy) / length_squared
                };
                let t = projection.clamp(0.0, 1.0);
                let closest_x = x1 + t * dx;
                let closest_y = y1 + t * dy;
                distance = distance.min((px - closest_x).hypot(py - closest_y));
            }

            let coverage = (half_width + 0.8 - distance).clamp(0.0, 1.0);
            blend_pixel(rgba, size, x, y, color, coverage);
        }
    }
}

fn draw_rect(
    rgba: &mut [u8],
    size: u32,
    (x0, y0): (f32, f32),
    (x1, y1): (f32, f32),
    color: [u8; 3],
    alpha: f32,
) {
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let dx = (x0 - px).max(px - x1).max(0.0);
            let dy = (y0 - py).max(py - y1).max(0.0);
            let coverage = (0.8 - dx.hypot(dy)).clamp(0.0, 1.0) * alpha;
            blend_pixel(rgba, size, x, y, color, coverage);
        }
    }
}

fn blend_pixel(rgba: &mut [u8], size: u32, x: u32, y: u32, color: [u8; 3], coverage: f32) {
    if coverage <= 0.0 {
        return;
    }

    let offset = ((y * size + x) * 4) as usize;
    let existing_alpha = rgba[offset + 3] as f32 / 255.0;
    let source_alpha = coverage.clamp(0.0, 1.0);
    let output_alpha = source_alpha + existing_alpha * (1.0 - source_alpha);
    for channel in 0..3 {
        let existing = rgba[offset + channel] as f32 / 255.0;
        let source = color[channel] as f32 / 255.0;
        rgba[offset + channel] = ((source * source_alpha
            + existing * existing_alpha * (1.0 - source_alpha))
            / output_alpha
            * 255.0) as u8;
    }
    rgba[offset + 3] = (output_alpha * 255.0) as u8;
}

fn set_tray_icon<R: tauri::Runtime>(app: &AppHandle<R>, theme: &str) -> Result<(), String> {
    let tray = app
        .tray_by_id("main-tray")
        .ok_or_else(|| "O ícone da bandeja ainda não está disponível.".to_owned())?;
    tray.set_icon(Some(tray_icon_for_theme(theme)))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_tray_icon_theme(app: AppHandle, theme: String) -> Result<(), String> {
    let normalized = if theme == "dark" { "dark" } else { "light" };
    apply_window_theme(&app, normalized);
    crate::beta_features::sync_theme(normalized);
    set_tray_icon(&app, normalized)
}

/// Alinha a moldura nativa ao tema do shell: o Windows desenha a barra de
/// título com o tema do sistema, então a caption e o fundo do WebView ficavam
/// destoando do restante da janela.
fn apply_window_theme<R: tauri::Runtime>(app: &AppHandle<R>, theme: &str) {
    let window_theme = if theme == "dark" {
        tauri::Theme::Dark
    } else {
        tauri::Theme::Light
    };
    let background = if theme == "dark" {
        tauri::window::Color(24, 27, 32, 255)
    } else {
        tauri::window::Color(230, 237, 245, 255)
    };

    for window in app.webview_windows().values() {
        // A Dock do Shell (Linux) e a splash do Linux são transparentes: um fundo
        // opaco vira uma caixa retangular atrás da pílula ou da marca.
        if matches!(window.label(), "shell-dock" | "splash") {
            continue;
        }
        // O overlay do assistente também é transparente no Linux (a curva da
        // pílula/cartão vem do CSS); no Windows ele é opaco e segue o tema.
        if cfg!(target_os = "linux") && window.label() == crate::assistant::overlay::LABEL {
            continue;
        }
        // O Pulse Alt+Tab no Linux é transparente pelo mesmo motivo: a sombra do
        // painel fica numa margem que viraria moldura opaca em volta dele.
        if cfg!(target_os = "linux") && window.label() == crate::window_switcher::WINDOW_LABEL {
            continue;
        }
        let _ = window.set_theme(Some(window_theme));
        let _ = window.set_background_color(Some(background));
    }
}

use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};

pub fn build_tray_menu<R: tauri::Runtime>(manager: &AppHandle<R>) -> Result<Menu<R>, tauri::Error> {
    let audio_inventory = crate::audio::get_audio_devices();
    let minimize = should_minimize_on_close();

    let open_main_item =
        MenuItemBuilder::with_id("open_main", "Abrir aplicativo").build(manager)?;
    let open_flyout_item =
        MenuItemBuilder::with_id("open_flyout", "Painel rápido").build(manager)?;

    // Submenu de Portas e Projetos Dev (Windows + WSL)
    let dev_ports_snapshot = crate::dev_ports::cached_dev_ports_snapshot();
    let dev_ports_title = if dev_ports_snapshot.ports.is_empty() {
        "Portas e projetos".to_owned()
    } else {
        format!("Portas e projetos ({})", dev_ports_snapshot.ports.len())
    };
    let mut dev_ports_submenu_builder = SubmenuBuilder::new(manager, dev_ports_title);
    if dev_ports_snapshot.ports.is_empty() {
        dev_ports_submenu_builder = dev_ports_submenu_builder.item(
            &MenuItemBuilder::with_id("dev_ports_none", "Nenhuma porta dev ativa")
                .enabled(false)
                .build(manager)?,
        );
    } else {
        for entry in dev_ports_snapshot.ports.iter().take(12) {
            let env_suffix = if entry.environment == "wsl" {
                " · WSL"
            } else {
                ""
            };
            let entry_label = format!(
                ":{} · {} ({}{})",
                entry.port, entry.project_name, entry.runtime, env_suffix
            );
            let mut port_submenu = SubmenuBuilder::new(manager, entry_label);
            let open_item = MenuItemBuilder::with_id(
                format!("dev_port_open:{}", entry.port),
                format!("Abrir {}", entry.url),
            )
            .build(manager)?;
            let kill_item = MenuItemBuilder::with_id(
                format!(
                    "dev_port_kill:{}:{}:{}:{}",
                    entry.environment,
                    entry.wsl_distro.as_deref().unwrap_or(""),
                    entry.pid,
                    entry.port
                ),
                format!("Encerrar processo (PID {})", entry.pid),
            )
            .build(manager)?;

            port_submenu = port_submenu.item(&open_item);
            // PID 0 = dono não identificável (processo de outro usuário no Linux):
            // não há o que encerrar com segurança.
            if entry.pid != 0 {
                port_submenu = port_submenu.item(&kill_item);
            }
            if let Some(path) = entry.project_path.as_deref() {
                let path_item = MenuItemBuilder::with_id(
                    format!("dev_port_path:{}:{}", entry.pid, entry.port),
                    shorten_menu_path(path, 48),
                )
                .enabled(false)
                .build(manager)?;
                port_submenu = port_submenu.separator().item(&path_item);
            }
            let built_entry = port_submenu.build()?;
            dev_ports_submenu_builder = dev_ports_submenu_builder.item(&built_entry);
        }
        dev_ports_submenu_builder = dev_ports_submenu_builder.separator();
    }
    let dev_ports_refresh_item =
        MenuItemBuilder::with_id("dev_ports_refresh", "Atualizar portas ativas").build(manager)?;
    let dev_ports_submenu = dev_ports_submenu_builder
        .item(&dev_ports_refresh_item)
        .build()?;

    // Submenu de Saída de Áudio
    let mut out_submenu_builder = SubmenuBuilder::new(manager, "Saída de áudio");
    if audio_inventory.output.is_empty() {
        let msg = audio_inventory
            .unavailable_reason
            .as_deref()
            .unwrap_or("Nenhum dispositivo encontrado");
        out_submenu_builder = out_submenu_builder.item(
            &MenuItemBuilder::with_id("audio_out_none", msg)
                .enabled(false)
                .build(manager)?,
        );
    } else {
        for device in &audio_inventory.output {
            let item =
                CheckMenuItemBuilder::with_id(format!("audio_out:{}", device.id), &device.name)
                    .checked(device.is_default)
                    .build(manager)?;
            out_submenu_builder = out_submenu_builder.item(&item);
        }
    }
    let out_submenu = out_submenu_builder.build()?;

    // Submenu de Entrada de Áudio
    let mut in_submenu_builder = SubmenuBuilder::new(manager, "Entrada de áudio");
    if audio_inventory.input.is_empty() {
        let msg = audio_inventory
            .unavailable_reason
            .as_deref()
            .unwrap_or("Nenhum dispositivo encontrado");
        in_submenu_builder = in_submenu_builder.item(
            &MenuItemBuilder::with_id("audio_in_none", msg)
                .enabled(false)
                .build(manager)?,
        );
    } else {
        for device in &audio_inventory.input {
            let item =
                CheckMenuItemBuilder::with_id(format!("audio_in:{}", device.id), &device.name)
                    .checked(device.is_default)
                    .build(manager)?;
            in_submenu_builder = in_submenu_builder.item(&item);
        }
    }
    let in_submenu = in_submenu_builder.build()?;

    let minimize_item = CheckMenuItemBuilder::with_id(
        "toggle_minimize_on_close",
        "Minimizar para a bandeja ao fechar",
    )
    .checked(minimize)
    .build(manager)?;

    let auto_update_item =
        CheckMenuItemBuilder::with_id("toggle_auto_self_update", "Atualizar ao iniciar")
            .checked(crate::self_update::is_auto_update_enabled())
            .build(manager)?;

    let exit_item = MenuItemBuilder::with_id("exit", "Sair do Pulse").build(manager)?;

    MenuBuilder::new(manager)
        .item(&open_main_item)
        .item(&open_flyout_item)
        .separator()
        .item(&dev_ports_submenu)
        .separator()
        .item(&out_submenu)
        .item(&in_submenu)
        .separator()
        .item(&minimize_item)
        .item(&auto_update_item)
        .separator()
        .item(&exit_item)
        .build()
}

fn shorten_menu_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_owned();
    }
    let tail: String = path
        .chars()
        .skip(count.saturating_sub(max_chars.saturating_sub(1)))
        .collect();
    format!("…{tail}")
}

pub fn update_tray_menu<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        if let Ok(menu) = build_tray_menu(app) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

pub fn setup_tray(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle();
    let menu = build_tray_menu(handle)?;

    // Segunda instância aberta pelo usuário: foca a janela principal pelo
    // caminho oficial (`show_main_internal`), que acorda o WebView2 e atravessa
    // UIPI mesmo quando o Pulse roda elevado como administrador.
    #[cfg(windows)]
    {
        let focus_app = handle.clone();
        crate::single_instance::windows::set_focus_handler(move || {
            let _ = show_main_internal(&focus_app);
        });
    }
    #[cfg(unix)]
    {
        let focus_app = handle.clone();
        crate::single_instance::unix::set_focus_handler(move || {
            let _ = show_main_internal(&focus_app);
        });
    }

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip(TRAY_TOOLTIP)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "open_main" => {
                    let _ = show_main_internal(app);
                }
                "open_flyout" => {
                    let _ = toggle_flyout_internal(app);
                }
                "toggle_minimize_on_close" => {
                    let mut prefs = load_preferences();
                    prefs.minimize_on_close = !prefs.minimize_on_close;
                    let _ = save_preferences(&prefs);
                    update_tray_menu(app);
                }
                "toggle_auto_self_update" => {
                    let next = !crate::self_update::is_auto_update_enabled();
                    let _ = crate::self_update::set_auto_self_update_sync(next, Some(app));
                }
                "exit" => {
                    crate::launcher::shutdown();
                    crate::custom_dock::shutdown();
                    app.exit(0);
                }
                "dev_ports_refresh" => {
                    crate::dev_ports::refresh_and_update_tray(app.clone());
                }
                _ => {
                    if let Some(port_str) = id.strip_prefix("dev_port_open:") {
                        if let Ok(port) = port_str.parse::<u16>() {
                            let url = format!("http://localhost:{port}");
                            let _ = tauri_plugin_opener::open_url(url, None::<&str>);
                        }
                    } else if let Some(payload) = id.strip_prefix("dev_port_kill:") {
                        if let Some((environment, rest)) = payload.split_once(':') {
                            if let Some((rest2, port_str)) = rest.rsplit_once(':') {
                                if let Some((distro, pid_str)) = rest2.rsplit_once(':') {
                                    if let (Ok(pid), Ok(port)) =
                                        (pid_str.parse::<u32>(), port_str.parse::<u16>())
                                    {
                                        let app_handle = app.clone();
                                        let env_owned = environment.to_owned();
                                        let distro_owned =
                                            (!distro.is_empty()).then(|| distro.to_owned());
                                        std::thread::spawn(move || {
                                            let started = std::time::Instant::now();
                                            let res = crate::dev_ports::kill_dev_port_sync(
                                                port,
                                                pid,
                                                &env_owned,
                                                distro_owned.as_deref(),
                                            );
                                            crate::debug::record_result(
                                                "kill_dev_port",
                                                started.elapsed().as_millis(),
                                                &res,
                                                "Não foi possível encerrar o processo na porta",
                                            );
                                            if res.is_ok() {
                                                update_tray_menu(&app_handle);
                                                if let Some(flyout) =
                                                    app_handle.get_webview_window("tray-flyout")
                                                {
                                                    let _ = flyout
                                                        .emit("pulse://dev-ports-changed", ());
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        }
                    } else if let Some(device_id) = id.strip_prefix("audio_out:") {
                        let _ = crate::audio::set_default_audio_device_sync("output", device_id);
                        update_tray_menu(app);
                        if let Some(flyout) = app.get_webview_window("tray-flyout") {
                            let _ = flyout.emit("pulse://audio-changed", ());
                        }
                    } else if let Some(device_id) = id.strip_prefix("audio_in:") {
                        let _ = crate::audio::set_default_audio_device_sync("input", device_id);
                        update_tray_menu(app);
                        if let Some(flyout) = app.get_webview_window("tray-flyout") {
                            let _ = flyout.emit("pulse://audio-changed", ());
                        }
                    }
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            // macOS informa o retângulo do ícone na barra de menus: guardado para
            // abrir o painel logo abaixo dele. No Linux (AppIndicator) o clique não
            // gera evento e o painel cai na posição padrão.
            #[cfg(not(windows))]
            if let TrayIconEvent::Click { rect, .. } = &event {
                flyout_position::remember_tray_rect(*rect);
            }
            match event {
                // Clique esquerdo simples abre o painel rápido
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    let app = tray.app_handle();
                    let _ = toggle_flyout_internal(app);
                }
                // Clique duplo esquerdo abre a janela principal completa
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    let app = tray.app_handle();
                    let _ = show_main_internal(app);
                }
                _ => {}
            }
        });

    builder = builder.icon(tray_icon_for_theme("light"));

    builder.build(app)?;
    crate::dev_ports::refresh_and_update_tray(handle.clone());

    // Tooltip com as temperaturas: é a única superfície de texto do ícone
    // no Windows (o desenho do ícone é estático). Thread dedicada a cada
    // 60 s para não acoplar ao polling da UI nem acordar o app à toa; entre
    // os ciclos, o comando `get_performance_details` atualiza de carona cada
    // leitura que a UI já pediu — zero subprocesso extra.
    // As cotas entram no mesmo tooltip (tempo até cada janela renovar); a
    // contagem regressiva é recalculada a cada ciclo a partir do cache, sem
    // nova consulta aos provedores.
    let tooltip_app = handle.clone();
    let _tooltip_thread = std::thread::spawn(move || {
        refresh_quota_tooltip(
            &tooltip_app,
            &crate::subscription_usage::cached_providers_snapshot(),
        );
        loop {
            std::thread::sleep(Duration::from_secs(60));
            let details = crate::performance::get_performance_details_sync();
            if let Ok(mut thermal) = LAST_THERMAL_LINE.lock() {
                *thermal = thermal_readings(&details.thermal_sensors);
            }
            refresh_quota_tooltip(
                &tooltip_app,
                &crate::subscription_usage::cached_providers_snapshot(),
            );
        }
    });

    Ok(())
}

/// Tooltip da bandeja: prefere o par CPU + GPU
/// (`Pulse — CPU Package 54 °C · RTX 4070 SUPER 67 °C`); sem par
/// identificado, cai para os dois sensores mais quentes.
/// Sem sensores, mantém o texto estático — nunca um valor inventado.
fn thermal_readings(sensors: &[crate::performance::ThermalSensor]) -> Option<String> {
    let is_cpu =
        |sensor: &crate::performance::ThermalSensor| sensor.label.to_lowercase().contains("cpu");
    let is_gpu = |sensor: &crate::performance::ThermalSensor| {
        sensor.id.starts_with("gpu-")
            || (sensor.label.to_lowercase().contains("gpu")
                && sensor.source.to_lowercase().contains("hardwaremonitor"))
    };
    let mut picks: Vec<&crate::performance::ThermalSensor> = Vec::new();
    if let Some(cpu) = sensors.iter().find(|sensor| is_cpu(sensor)) {
        picks.push(cpu);
    }
    if let Some(gpu) = sensors
        .iter()
        .find(|sensor| is_gpu(sensor) && !picks.iter().any(|picked| picked.id == sensor.id))
    {
        picks.push(gpu);
    }
    if picks.len() < 2 {
        let mut hottest: Vec<&crate::performance::ThermalSensor> = sensors.iter().collect();
        hottest.sort_by(|a, b| {
            b.celsius
                .partial_cmp(&a.celsius)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for sensor in hottest {
            if picks.len() >= 2 {
                break;
            }
            if !picks.iter().any(|picked| picked.id == sensor.id) {
                picks.push(sensor);
            }
        }
    }
    if picks.is_empty() {
        return None;
    }
    Some(
        picks
            .iter()
            .map(|sensor| format!("{} {}", sensor.label, format_celsius(sensor.celsius)))
            .collect::<Vec<_>>()
            .join(" · "),
    )
}

/// Tooltip só com temperaturas (sem cotas confirmadas).
pub(crate) fn tray_tooltip_for_sensors(sensors: &[crate::performance::ThermalSensor]) -> String {
    match thermal_readings(sensors) {
        Some(readings) => format!("Pulse — {readings}"),
        None => DEFAULT_TOOLTIP.to_owned(),
    }
}

#[cfg(windows)]
const DEFAULT_TOOLTIP: &str = "Pulse — Windows Observability";
#[cfg(not(windows))]
const DEFAULT_TOOLTIP: &str = "Pulse — Observabilidade do sistema";
const TRAY_TOOLTIP: &str = DEFAULT_TOOLTIP;
/// `NOTIFYICONDATAW::szTip` comporta 128 unidades UTF-16 com o terminador.
const TOOLTIP_MAX_UTF16: usize = 127;

static LAST_THERMAL_LINE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Tempo até a renovação em formato curto: `45min`, `2h30`, `4d2h`.
fn format_countdown(seconds: i64) -> String {
    let minutes = ((seconds.max(0) + 59) / 60).max(1);
    let (days, hours, mins) = (minutes / 1440, (minutes % 1440) / 60, minutes % 60);
    if days > 0 && hours == 0 {
        format!("{days}d")
    } else if days > 0 {
        format!("{days}d{hours}h")
    } else if hours > 0 {
        format!("{hours}h{mins:02}")
    } else {
        format!("{mins}min")
    }
}

fn short_window_label(window: &crate::subscription_usage::QuotaWindow) -> String {
    match window.window_minutes.filter(|minutes| *minutes > 0) {
        Some(minutes) if minutes % 1440 == 0 => format!("{}d", minutes / 1440),
        Some(minutes) if minutes % 60 == 0 => format!("{}h", minutes / 60),
        Some(minutes) => format!("{minutes}min"),
        None => window.label.chars().take(6).collect(),
    }
}

/// Mesma seleção do flyout: a janela mais crítica de cada duração, da menor
/// para a maior, no máximo duas por provedor.
fn select_tooltip_windows(
    windows: &[crate::subscription_usage::QuotaWindow],
) -> Vec<&crate::subscription_usage::QuotaWindow> {
    let mut picked: Vec<&crate::subscription_usage::QuotaWindow> = Vec::new();
    for window in windows
        .iter()
        .filter(|window| window.remaining_percent.is_some() && window.unavailable_reason.is_none())
    {
        let remaining = window.remaining_percent.unwrap_or(100.0);
        match picked
            .iter_mut()
            .find(|current| current.window_minutes == window.window_minutes)
        {
            Some(current) if current.remaining_percent.unwrap_or(100.0) > remaining => {
                *current = window
            }
            Some(_) => {}
            None => picked.push(window),
        }
    }
    picked.sort_by_key(|window| window.window_minutes.unwrap_or(u64::MAX));
    picked.truncate(2);
    picked
}

/// Uma linha por provedor: `Codex 5h 46% ↻2h30 · 7d 91% ↻6d21h`.
/// Nunca inventa valor: provedor sem janela medida (ou desativado) fica de fora.
pub(crate) fn quota_tooltip_lines(
    providers: &[crate::subscription_usage::ProviderUsage],
    now_unix_seconds: i64,
) -> Vec<String> {
    providers
        .iter()
        .filter(|provider| !provider.disabled && provider.status == "available")
        .filter_map(|provider| {
            let windows = select_tooltip_windows(&provider.windows);
            if windows.is_empty() {
                let credits = provider
                    .credits_remaining
                    .filter(|value| value.is_finite())?;
                return (provider.id == "openrouter").then(|| {
                    format!(
                        "{} $ {}",
                        provider.provider,
                        format!("{credits:.2}").replace('.', ",")
                    )
                });
            }
            let parts = windows
                .iter()
                .map(|window| {
                    let reset = window.resets_at_unix_seconds;
                    let expired = reset.is_some_and(|reset| reset <= now_unix_seconds);
                    let remaining = if expired {
                        100.0
                    } else {
                        window.remaining_percent.unwrap_or(0.0)
                    };
                    let countdown = match reset {
                        _ if expired => " ↻renovado".to_owned(),
                        Some(reset) => format!(" ↻{}", format_countdown(reset - now_unix_seconds)),
                        None => String::new(),
                    };
                    format!(
                        "{} {:.0}%{}",
                        short_window_label(window),
                        remaining,
                        countdown
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            Some(format!("{} {}", provider.provider, parts))
        })
        .collect()
}

/// Monta o tooltip respeitando o limite do Windows: cotas primeiro (é o que
/// o usuário consulta no hover), temperaturas só se ainda couberem.
pub(crate) fn compose_tooltip(quota_lines: &[String], thermal: Option<&str>) -> String {
    let utf16_len = |text: &str| text.encode_utf16().count();
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0usize;
    for line in quota_lines {
        let cost = utf16_len(line) + usize::from(!lines.is_empty());
        if used + cost > TOOLTIP_MAX_UTF16 {
            break;
        }
        used += cost;
        lines.push(line.clone());
    }
    if let Some(thermal) = thermal {
        let line = if lines.is_empty() {
            format!("Pulse — {thermal}")
        } else {
            thermal.to_owned()
        };
        if used + utf16_len(&line) + usize::from(!lines.is_empty()) <= TOOLTIP_MAX_UTF16 {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        DEFAULT_TOOLTIP.to_owned()
    } else {
        lines.join("\n")
    }
}

pub fn refresh_quota_tooltip<R: tauri::Runtime>(
    app: &AppHandle<R>,
    providers: &[crate::subscription_usage::ProviderUsage],
) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default();
    let thermal = LAST_THERMAL_LINE
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let tooltip = compose_tooltip(&quota_tooltip_lines(providers, now), thermal.as_deref());
    if let Some(tray) = app.tray_by_id("main-tray") {
        let _ = tray.set_tooltip(Some(tooltip));
    }
}

fn format_celsius(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0} °C")
    } else {
        format!("{rounded:.1} °C")
    }
}

/// Aplica o tamanho/posição/maximizado salvos na `main` uma única vez, logo antes
/// do primeiro show (o plugin não a restaura na criação; ver `lib.rs`).
fn restore_main_state_once(window: &tauri::WebviewWindow) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri_plugin_window_state::{StateFlags, WindowExt};
    static RESTORED: AtomicBool = AtomicBool::new(false);
    if !RESTORED.swap(true, Ordering::SeqCst) {
        let _ = window.restore_state(
            StateFlags::SIZE
                | StateFlags::POSITION
                | StateFlags::MAXIMIZED
                | StateFlags::FULLSCREEN,
        );
    }
}

fn show_main_internal(app: &AppHandle) -> Result<(), String> {
    let started = std::time::Instant::now();
    // Qualquer caminho que abre a `main` (tray, 2ª instância, boot_complete)
    // encerra a splash; o fade roda por cima da janela já visível.
    let t0 = std::time::Instant::now();
    crate::splash::dismiss();
    let dismiss_ms = t0.elapsed().as_millis();

    let t1 = std::time::Instant::now();
    if let Some(flyout) = app.get_webview_window("tray-flyout") {
        if flyout.is_visible().unwrap_or(false) {
            let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", false);
            let _ = flyout.hide();
            crate::webview_memory::on_window_hidden(&flyout);
        }
    }
    let flyout_ms = t1.elapsed().as_millis();

    if let Some(window) = app.get_webview_window("main") {
        let was_visible = window.is_visible().unwrap_or(false);
        let was_suspended = crate::webview_memory::is_suspended("main");
        let elevated = crate::privileges::get_privilege_status().elevated;

        let t2 = std::time::Instant::now();
        if was_suspended {
            crate::webview_memory::on_window_shown(&window);
        }
        let resume_ms = t2.elapsed().as_millis();

        let t3 = std::time::Instant::now();
        restore_main_state_once(&window);
        let restore_ms = t3.elapsed().as_millis();

        let t4 = std::time::Instant::now();
        let show_res = window.show().map_err(|e| format!("show: {e}"));
        let show_ms = t4.elapsed().as_millis();

        let t5 = std::time::Instant::now();
        let unmin_res =
            show_res.and_then(|()| window.unminimize().map_err(|e| format!("unminimize: {e}")));
        let unmin_ms = t5.elapsed().as_millis();

        let t6 = std::time::Instant::now();
        let focus_res =
            unmin_res.and_then(|()| window.set_focus().map_err(|e| format!("set_focus: {e}")));
        let focus_ms = t6.elapsed().as_millis();

        let stages = format!(
            "dismiss={dismiss_ms}ms flyout={flyout_ms}ms resume={resume_ms}ms restore={restore_ms}ms show={show_ms}ms unmin={unmin_ms}ms focus={focus_ms}ms"
        );
        if let Err(err) = focus_res {
            crate::debug::record_failure(
                "main_window_show",
                started.elapsed().as_millis(),
                crate::debug::Failure::new("Falha ao exibir a janela principal")
                    .stage("window_api")
                    .detail(err.clone())
                    .context(format!(
                        "wasVisible={was_visible} wasSuspended={was_suspended} elevated={elevated} {stages}"
                    )),
            );
            return Err(err);
        }
        // KWin nega o foco pedido por `set_focus` a um app em segundo plano:
        // sem a ativação EWMH, o clique no Pulse da barra não traz a janela.
        #[cfg(target_os = "linux")]
        crate::custom_dock::raise_own_window("Pulse");
        let _ = app.emit_to("main", "pulse://foreground-changed", true);
        let now_visible = window.is_visible().unwrap_or(false);
        crate::debug::record_message(
            "main_window_show",
            started.elapsed().as_millis(),
            if now_visible { "ok" } else { "error" },
            &format!(
                "wasVisible={was_visible} nowVisible={now_visible} wasSuspended={was_suspended} elevated={elevated} {stages}"
            ),
        );
    }
    Ok(())
}

fn toggle_flyout_internal(app: &AppHandle) -> Result<(), String> {
    if let Some(flyout) = app.get_webview_window("tray-flyout") {
        // Abertura/fechamento pela bandeja do sistema não usa a âncora do Pulse Shell.
        #[cfg(any(windows, target_os = "linux"))]
        crate::custom_dock::clear_popup_anchor();
        let is_visible = flyout.is_visible().unwrap_or(false);
        if is_visible {
            let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", false);
            let _ = flyout.hide();
            crate::webview_memory::on_window_hidden(&flyout);
        } else {
            crate::webview_memory::on_window_shown(&flyout);
            // Posiciona a janela no canto inferior direito próximo à barra de tarefas
            #[cfg(any(windows, target_os = "linux"))]
            crate::custom_dock::set_popup_mode("full");
            let _ = app.emit_to("tray-flyout", "pulse://flyout-mode", "full");
            let custom_dock_on = crate::beta_features::load().custom_dock;
            let flyout_h = if custom_dock_on { 560.0 } else { 740.0 };
            let _ = flyout.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
                390.0, flyout_h,
            )));
            #[cfg(windows)]
            if let Ok(Some(monitor)) = flyout.current_monitor() {
                let size = monitor.size();
                let scale = monitor.scale_factor();
                let flyout_w = 390.0;
                let margin_right = 16.0;
                let margin_bottom = 56.0; // Espaço para a barra de tarefas do Windows

                let screen_w = size.width as f64 / scale;
                let screen_h = size.height as f64 / scale;
                let pos_x = (screen_w - flyout_w - margin_right).max(0.0);
                let pos_y = (screen_h - flyout_h - margin_bottom).max(0.0);

                let _ = flyout.set_position(tauri::Position::Logical(tauri::LogicalPosition::new(
                    pos_x, pos_y,
                )));
            }
            #[cfg(not(windows))]
            flyout_position::place(&flyout);
            flyout.show().map_err(|e| e.to_string())?;
            flyout.set_focus().map_err(|e| e.to_string())?;
            let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", true);
            crate::debug::record_message("shell_popup", 0, "ok", "modo=full origem=bandeja");
        }
    }
    Ok(())
}

#[tauri::command]
pub fn get_current_window_label(window: WebviewWindow) -> String {
    window.label().to_string()
}

#[tauri::command]
pub fn is_current_window_foreground(window: WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
}

#[tauri::command]
pub fn minimize_to_tray(window: WebviewWindow) -> Result<(), String> {
    let _ = window
        .app_handle()
        .emit_to(window.label(), "pulse://foreground-changed", false);
    window.hide().map_err(|e| e.to_string())?;
    crate::webview_memory::on_window_hidden(&window);
    Ok(())
}

#[tauri::command]
pub fn minimize_to_tray_and_remember(window: WebviewWindow) -> Result<(), String> {
    save_preferences(&TrayPreferences {
        minimize_on_close: true,
    })?;
    minimize_to_tray(window)
}

#[tauri::command]
pub fn get_minimize_on_close() -> bool {
    should_minimize_on_close()
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) -> Result<(), String> {
    show_main_internal(&app)
}

/// Abre a janela principal já no módulo pedido (ex.: clique num card de
/// cota no flyout → "Cotas de IA").
#[tauri::command]
pub fn show_main_module(app: AppHandle, module: String) -> Result<(), String> {
    show_main_internal(&app)?;
    app.emit_to("main", "pulse://navigate-area", module)
        .map_err(|error| error.to_string())
}

/// Chamado pelo frontend após a primeira pintura do React. Exibe a janela
/// `main` já com o tamanho restaurado pelo plugin window-state e o tema
/// aplicado, eliminando o clarão branco e o salto de resize do arranque.
/// Respeita o arranque minimizado (inicialização com o Windows / --minimized).
#[tauri::command]
pub fn frontend_ready(app: AppHandle) -> Result<bool, String> {
    let minimized = crate::startup::should_start_minimized(&std::env::args().collect::<Vec<_>>());
    let splash_expected = crate::splash::is_expected();
    crate::debug::record_message(
        "boot_frontend_ready",
        0,
        "ok",
        &format!("minimized={minimized} splashExpected={splash_expected}"),
    );
    if minimized {
        return Ok(false);
    }
    // Com a splash nativa ativa, a `main` só aparece em `boot_complete`.
    if splash_expected {
        return Ok(true);
    }
    show_main_internal(&app)?;
    Ok(false)
}

/// Painel pronto: mostra a `main` e encerra a splash com fade (cross-fade).
/// Idempotente; sem splash ativa não faz nada.
#[tauri::command]
pub fn boot_complete(app: AppHandle) -> Result<(), String> {
    let splash_expected = crate::splash::is_expected();
    crate::debug::record_message(
        "boot_complete",
        0,
        "ok",
        &format!("splashExpected={splash_expected}"),
    );
    if splash_expected {
        // Linux: espera o traço da marca terminar (ver `splash::defer_reveal`).
        let handle = app.clone();
        if crate::splash::defer_reveal(move || {
            let _ = show_main_internal(&handle);
        }) {
            return Ok(());
        }
        show_main_internal(&app)?;
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_tray_flyout(app: AppHandle) -> Result<(), String> {
    toggle_flyout_internal(&app)
}

#[tauri::command]
pub fn hide_tray_flyout(app: AppHandle) -> Result<(), String> {
    if let Some(flyout) = app.get_webview_window("tray-flyout") {
        if flyout.is_visible().unwrap_or(false) {
            let _ = app.emit_to("tray-flyout", "pulse://foreground-changed", false);
            flyout.hide().map_err(|e| e.to_string())?;
            crate::webview_memory::on_window_hidden(&flyout);
        }
    }
    Ok(())
}

/// Ajusta dinamicamente a altura da janela `tray-flyout` ao conteúdo real do popup
/// modular (Áudio, Cotas de IA, Data e Hora, Periféricos), evitando espaço vazio
/// sobrando ou corte de conteúdo.
#[tauri::command]
pub fn resize_tray_flyout(app: AppHandle, logical_height: f64) -> Result<(), String> {
    if !logical_height.is_finite() {
        return Ok(());
    }
    let Some(flyout) = app.get_webview_window("tray-flyout") else {
        return Ok(());
    };
    if !flyout.is_visible().unwrap_or(false) {
        return Ok(());
    }
    let scale = flyout.scale_factor().unwrap_or(1.0);
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    #[cfg(any(windows, target_os = "linux"))]
    let anchor = crate::custom_dock::current_popup_anchor();

    #[cfg(any(windows, target_os = "linux"))]
    let max_logical_h = if let Some(anchor) = anchor {
        crate::custom_dock::popup_max_logical_height(anchor, scale)
    } else {
        flyout
            .current_monitor()
            .ok()
            .flatten()
            .map(|m| (f64::from(m.work_area().size.height) / scale - 24.0).clamp(240.0, 740.0))
            .unwrap_or(700.0)
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let max_logical_h = flyout
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| (f64::from(m.work_area().size.height) / scale - 24.0).clamp(240.0, 740.0))
        .unwrap_or(700.0);
    let target_h = logical_height.clamp(150.0, max_logical_h).ceil();

    let current_size = flyout.inner_size().map_err(|e| e.to_string())?;
    let current_w = (f64::from(current_size.width) / scale).round().max(320.0);
    let current_h = (f64::from(current_size.height) / scale).round();
    if (current_h - target_h).abs() <= 2.0 {
        return Ok(());
    }
    flyout
        .set_size(tauri::Size::Logical(tauri::LogicalSize::new(
            current_w, target_h,
        )))
        .map_err(|e| e.to_string())?;
    #[cfg(any(windows, target_os = "linux"))]
    if let Some(anchor) = anchor {
        // Recalcula Y para manter popups ancorados acima da Dock (ou abaixo da barra)
        // colados à borda certa quando a altura real do conteúdo diverge da estimativa.
        let pos_y = crate::custom_dock::popup_y_for_anchor(anchor, target_h, scale);
        crate::window_shape::apply_rounded(&flyout, 20.0);
        if let Ok(pos) = flyout.outer_position() {
            let _ = flyout.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
                pos.x, pos_y,
            )));
        }
    }
    Ok(())
}

/// Abre ou foca a janela independente do Explorador de Arquivos do Pulse (`"files"`).
/// A janela é criada sob demanda (não nasce no boot) e destruída ao fechar para
/// não manter um processo WebView2 ocioso em RAM.
#[tauri::command]
pub async fn show_files_window(app: AppHandle, initial_path: Option<String>) -> Result<(), String> {
    show_files_window_sync(app, initial_path)
}

/// Versão síncrona para callers que já executam fora da thread principal da UI.
pub fn show_files_window_sync(app: AppHandle, initial_path: Option<String>) -> Result<(), String> {
    if let Some(flyout) = app.get_webview_window("tray-flyout") {
        let _ = flyout.hide();
    }
    if let Some(window) = app.get_webview_window("files") {
        window.show().map_err(|e| e.to_string())?;
        window.unminimize().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        let _ = app.emit_to(window.label(), "pulse://foreground-changed", true);
        if let Some(path) = initial_path {
            let _ = window.emit("pulse://files-navigate", path);
        }
        return Ok(());
    }
    let window = crate::webview_memory::apply_shared_browser_args(
        tauri::WebviewWindowBuilder::new(
            &app,
            "files",
            tauri::WebviewUrl::App("index.html".into()),
        )
        .title("Pulse Arquivos")
        .inner_size(1120.0, 740.0)
        .min_inner_size(760.0, 520.0)
        .resizable(true)
        .center()
        .visible(true)
        .disable_drag_drop_handler(),
    )
    .build()
    .map_err(|e| format!("Não foi possível abrir Pulse Arquivos: {e}"))?;
    let _ = window.set_focus();
    let _ = app.emit_to(window.label(), "pulse://foreground-changed", true);
    if let Some(path) = initial_path {
        let win = window.clone();
        std::thread::spawn(move || {
            // Aguarda o primeiro mount do React na janela recém-criada.
            std::thread::sleep(std::time::Duration::from_millis(350));
            let _ = win.emit("pulse://files-navigate", path);
        });
    }
    Ok(())
}

/// Abre as configurações nativas de Data e Hora do sistema operacional.
#[tauri::command]
pub fn open_windows_date_time_settings() -> Result<(), String> {
    #[cfg(windows)]
    {
        tauri_plugin_opener::open_url("ms-settings:dateandtime", None::<&str>)
            .map_err(|e| format!("Não foi possível abrir Data e Hora do Windows: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err(
            "Configurações nativas de Data e Hora do Windows disponíveis apenas no Windows."
                .to_owned(),
        )
    }
}

/// Abre o painel de áudio legado do Windows (`mmsys.cpl`), equivalente ao
/// atalho "Mais controles de som" do painel de volume nativo.
#[tauri::command]
pub fn open_legacy_audio_panel() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("control.exe")
            .arg("mmsys.cpl")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Não foi possível abrir o painel de áudio do Windows: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err("Painel de áudio legado disponível apenas no Windows.".to_owned())
    }
}

#[tauri::command]
pub fn exit_app(app: AppHandle) {
    crate::launcher::shutdown();
    crate::custom_dock::shutdown();
    app.exit(0);
}

/// Posição do painel rápido fora do Windows.
///
/// - Linux: o ícone de AppIndicator não informa clique nem posição, então o
///   painel abre no canto superior direito da área de trabalho do monitor onde
///   está o cursor (no Wayland o compositor ignora a posição pedida e decide).
/// - macOS: abre centralizado logo abaixo do ícone da barra de menus, usando o
///   retângulo recebido no último clique. // TODO(macos): validar em hardware.
#[cfg(not(windows))]
mod flyout_position {
    use std::sync::Mutex;
    use tauri::{Monitor, PhysicalPosition, WebviewWindow};

    const FLYOUT_WIDTH: f64 = 390.0;
    const FLYOUT_HEIGHT: f64 = 740.0;
    const MARGIN: f64 = 12.0;

    static LAST_TRAY_RECT: Mutex<Option<tauri::Rect>> = Mutex::new(None);

    /// Retângulo em pixels físicos: (x, y, largura, altura).
    pub(super) type PhysRect = (f64, f64, f64, f64);

    pub fn remember_tray_rect(rect: tauri::Rect) {
        if let Ok(mut guard) = LAST_TRAY_RECT.lock() {
            *guard = Some(rect);
        }
    }

    fn pick_monitor(flyout: &WebviewWindow, anchor: Option<PhysRect>) -> Option<Monitor> {
        let point = anchor
            .map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0))
            .or_else(|| flyout.cursor_position().ok().map(|p| (p.x, p.y)));
        if let Some((x, y)) = point {
            if let Ok(Some(monitor)) = flyout.monitor_from_point(x, y) {
                return Some(monitor);
            }
        }
        flyout
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| flyout.primary_monitor().ok().flatten())
    }

    pub fn place(flyout: &WebviewWindow) {
        let rect = LAST_TRAY_RECT.lock().ok().and_then(|guard| *guard);
        // Sem monitor conhecido ainda não há escala; usa 1.0 só para achar o monitor.
        let rough_anchor = rect.map(|r| to_phys_rect(r, 1.0));
        let Some(monitor) = pick_monitor(flyout, rough_anchor) else {
            return;
        };
        let scale = monitor.scale_factor();
        let work_area = monitor.work_area();
        let area: PhysRect = (
            f64::from(work_area.position.x),
            f64::from(work_area.position.y),
            f64::from(work_area.size.width),
            f64::from(work_area.size.height),
        );
        let anchor = rect.map(|r| to_phys_rect(r, scale));
        let (x, y) = compute_position(area, scale, anchor);
        let _ = flyout.set_position(tauri::Position::Physical(PhysicalPosition::new(
            x.round() as i32,
            y.round() as i32,
        )));
    }

    fn to_phys_rect(rect: tauri::Rect, scale: f64) -> PhysRect {
        let position = rect.position.to_physical::<f64>(scale);
        let size = rect.size.to_physical::<f64>(scale);
        (position.x, position.y, size.width, size.height)
    }

    /// Calcula o canto superior esquerdo do painel dentro da área de trabalho.
    pub(super) fn compute_position(
        area: PhysRect,
        scale: f64,
        anchor: Option<PhysRect>,
    ) -> (f64, f64) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let (area_x, area_y, area_w, area_h) = area;
        let width = FLYOUT_WIDTH * scale;
        let height = FLYOUT_HEIGHT * scale;
        let margin = MARGIN * scale;
        let (x, y) = match anchor {
            Some((ax, ay, aw, ah)) => (ax + aw / 2.0 - width / 2.0, ay + ah + margin / 2.0),
            None => (area_x + area_w - width - margin, area_y + margin),
        };
        let max_x = (area_x + area_w - width).max(area_x);
        let max_y = (area_y + area_h - height).max(area_y);
        (x.clamp(area_x, max_x), y.clamp(area_y, max_y))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compose_tooltip, format_celsius, format_countdown, quota_tooltip_lines, shorten_menu_path,
        tray_icon_for_theme, tray_tooltip_for_sensors,
    };
    use crate::performance::ThermalSensor;
    use crate::subscription_usage::{ProviderUsage, QuotaWindow};

    fn window(id: &str, minutes: u64, remaining: f64, reset: Option<i64>) -> QuotaWindow {
        QuotaWindow {
            id: id.into(),
            label: id.into(),
            used_percent: Some(100.0 - remaining),
            remaining_percent: Some(remaining),
            window_minutes: Some(minutes),
            resets_at_unix_seconds: reset,
            reset_description: None,
            unavailable_reason: None,
        }
    }

    fn provider(id: &str, name: &str, windows: Vec<QuotaWindow>) -> ProviderUsage {
        ProviderUsage {
            id: id.into(),
            provider: name.into(),
            subtitle: String::new(),
            plan: None,
            environment: None,
            status: "available".into(),
            windows,
            credits_remaining: None,
            credits_total: None,
            credits_used: None,
            reset_credits_available: None,
            sampled_at_unix_ms: None,
            source: String::new(),
            unavailable_reason: None,
            disabled: false,
        }
    }

    /// O submenu mostra o caminho inteiro quando cabe; quando não cabe,
    /// preserva o fim (nome da pasta/arquivo), que é o que identifica o item.
    #[test]
    fn menu_path_keeps_the_tail_when_it_must_be_shortened() {
        let short = r"C:\Users\dev\App";
        assert_eq!(shorten_menu_path(short, 40), short);
        let long = r"C:\Users\dev\Downloads\Projetos\pulse\app";
        let shortened = shorten_menu_path(long, 12);
        assert_eq!(shortened.chars().count(), 12);
        assert!(shortened.starts_with('…'));
        let tail: String = shortened.chars().skip(1).collect();
        assert!(
            long.ends_with(&tail),
            "perdeu o fim do caminho: {shortened}"
        );
    }

    #[test]
    fn countdown_is_compact() {
        assert_eq!(format_countdown(45 * 60), "45min");
        assert_eq!(format_countdown(2 * 3600 + 30 * 60), "2h30");
        assert_eq!(format_countdown(4 * 86400 + 2 * 3600), "4d2h");
    }

    #[test]
    fn tooltip_lists_most_critical_window_per_duration_with_countdown() {
        let now = 1_000_000;
        let providers = vec![
            provider(
                "antigravity",
                "Antigravity",
                vec![
                    window("gem-7d", 10080, 92.0, Some(now + 4 * 86400 + 2 * 3600)),
                    window("gem-5h", 300, 97.0, Some(now + 3 * 3600 + 53 * 60)),
                    window("argon-7d", 10080, 40.0, Some(now + 7 * 86400)),
                ],
            ),
            ProviderUsage {
                disabled: true,
                ..provider("codex", "Codex", vec![window("s", 300, 10.0, None)])
            },
        ];
        assert_eq!(
            quota_tooltip_lines(&providers, now),
            vec!["Antigravity 5h 97% ↻3h53 · 7d 40% ↻7d".to_owned()]
        );
    }

    #[test]
    fn tooltip_respects_windows_length_limit_and_keeps_quotas_first() {
        let lines = vec!["A".repeat(60), "B".repeat(60), "C".repeat(60)];
        let tooltip = compose_tooltip(&lines, Some("CPU 50 °C"));
        assert!(tooltip.encode_utf16().count() <= 127);
        assert!(tooltip.starts_with(&"A".repeat(60)));
        assert!(!tooltip.contains('C'));
        assert_eq!(compose_tooltip(&[], None), super::DEFAULT_TOOLTIP);
        assert_eq!(compose_tooltip(&[], Some("CPU 50 °C")), "Pulse — CPU 50 °C");
    }

    #[test]
    fn tray_icon_is_transparent_and_theme_aware() {
        let light = tray_icon_for_theme("light");
        let dark = tray_icon_for_theme("dark");

        assert_eq!((light.width(), light.height()), (32, 32));
        assert!(light
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] > 0));
        assert_ne!(light.rgba(), dark.rgba());
        assert!(light
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] == 0));
    }

    #[test]
    fn tray_icon_columns_fade_towards_the_latest_sample() {
        const SIZE: u32 = 32;
        let icon = tray_icon_for_theme("dark");
        let mut older = 0u64;
        let mut latest = 0u64;

        for (index, pixel) in icon.rgba().as_chunks::<4>().0.iter().enumerate() {
            let is_signal =
                pixel[3] > 0 && pixel[0] > 180 && (90..190).contains(&pixel[1]) && pixel[2] < 80;
            if !is_signal {
                continue;
            }
            if index as u32 % SIZE < SIZE / 2 {
                older += pixel[3] as u64;
            } else {
                latest += pixel[3] as u64;
            }
        }

        assert!(older > 0, "as colunas de telemetria devem existir");
        assert!(
            latest > older,
            "a metade recente das colunas deve concentrar mais sinal"
        );
    }

    #[test]
    fn tooltip_prefers_cpu_and_gpu_pair() {
        let sensors = vec![
            ThermalSensor {
                id: "acpi-tz00".into(),
                label: "Zona térmica TZ00".into(),
                celsius: 45.0,
                source: "ACPI".into(),
            },
            ThermalSensor {
                id: "gpu-0".into(),
                label: "RTX 4070 SUPER".into(),
                celsius: 67.25,
                source: "nvidia-smi".into(),
            },
            ThermalSensor {
                id: "lhm-cpu".into(),
                label: "CPU Package".into(),
                celsius: 54.0,
                source: "LibreHardwareMonitor".into(),
            },
        ];
        assert_eq!(
            tray_tooltip_for_sensors(&sensors),
            "Pulse — CPU Package 54 °C · RTX 4070 SUPER 67.3 °C"
        );
        assert_eq!(tray_tooltip_for_sensors(&[]), super::DEFAULT_TOOLTIP);
    }

    #[test]
    fn tooltip_falls_back_to_two_hottest_sensors() {
        let sensors = vec![
            ThermalSensor {
                id: "acpi-tz00".into(),
                label: "Zona térmica TZ00".into(),
                celsius: 45.0,
                source: "ACPI".into(),
            },
            ThermalSensor {
                id: "probe-0".into(),
                label: "Sonda térmica".into(),
                celsius: 41.0,
                source: "WMI".into(),
            },
        ];
        assert_eq!(
            tray_tooltip_for_sensors(&sensors),
            "Pulse — Zona térmica TZ00 45 °C · Sonda térmica 41 °C"
        );
    }

    #[test]
    fn formats_celsius_without_trailing_zero() {
        assert_eq!(format_celsius(67.0), "67 °C");
        assert_eq!(format_celsius(67.25), "67.3 °C");
    }

    #[cfg(not(windows))]
    #[test]
    fn flyout_opens_top_right_of_work_area_without_anchor() {
        use super::flyout_position::compute_position;
        // Monitor secundário à direita, painel superior de 32 px, escala 1.
        let (x, y) = compute_position((1920.0, 32.0, 1920.0, 1048.0), 1.0, None);
        assert_eq!((x, y), (1920.0 + 1920.0 - 390.0 - 12.0, 32.0 + 12.0));
        // Escala 2: dimensões dobram, continua dentro da área.
        let (x, y) = compute_position((0.0, 0.0, 3840.0, 2160.0), 2.0, None);
        assert_eq!((x, y), (3840.0 - 780.0 - 24.0, 24.0));
        // Tela menor que o painel: nunca sai da área (nem negativo).
        let (x, y) = compute_position((0.0, 0.0, 300.0, 500.0), 1.0, None);
        assert_eq!((x, y), (0.0, 0.0));
    }

    #[cfg(not(windows))]
    #[test]
    fn flyout_opens_below_menu_bar_icon_when_anchor_is_known() {
        use super::flyout_position::compute_position;
        let (x, y) = compute_position(
            (0.0, 25.0, 1440.0, 875.0),
            1.0,
            Some((1000.0, 0.0, 24.0, 24.0)),
        );
        assert_eq!((x, y), (1012.0 - 195.0, 24.0 + 6.0));
        // Ícone colado na borda direita: o painel é empurrado para dentro.
        let (x, _) = compute_position(
            (0.0, 25.0, 1440.0, 875.0),
            1.0,
            Some((1420.0, 0.0, 20.0, 24.0)),
        );
        assert_eq!(x, 1440.0 - 390.0);
    }
}
