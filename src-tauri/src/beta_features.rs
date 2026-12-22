//! Preferências persistidas dos módulos experimentais (Recursos Beta).
//!
//! Todos os recursos nascem desligados (`false`) para garantir custo zero no
//! boot e no Tray Flyout enquanto o usuário não os ativar explicitamente.

use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex, sync::OnceLock};
use tauri::{AppHandle, Emitter};

pub const DEFAULT_DOCK_ICON_SIZE: u32 = 44;
pub const MIN_DOCK_ICON_SIZE: u32 = 32;
pub const MAX_DOCK_ICON_SIZE: u32 = 64;
const MAX_PINNED_APPS: usize = 24;

pub const ALL_TOP_BAR_WIDGETS: [&str; 12] = [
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

/// Widgets que a Dock pode exibir à direita dos apps, na ordem de pintura.
pub const ALL_DOCK_WIDGETS: &[&str] = &[
    "media",
    "system",
    "quotas",
    "github",
    "clock",
    "downloads",
    "trash",
];

/// Ligados de fábrica. `quotas` e `github` dependem de contas do usuário (e o
/// GitHub usa a rede), então só entram quando ele os liga.
pub fn default_dock_widgets() -> Vec<String> {
    ["media", "system", "clock", "downloads", "trash"]
        .map(str::to_owned)
        .to_vec()
}

/// O tocador de mídia mora na Dock por padrão; na Barra Superior ele continua
/// disponível, mas só se o usuário adicioná-lo.
pub fn default_top_bar_widgets() -> Vec<String> {
    vec![
        "cpu".to_owned(),
        "ram".to_owned(),
        "gpu".to_owned(),
        "peripherals".to_owned(),
        "quotas".to_owned(),
        "tray".to_owned(),
        "volume".to_owned(),
        "clock".to_owned(),
        "brightness".to_owned(),
        "battery".to_owned(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BetaFeaturesConfig {
    /// Monitor de bateria de periféricos conectados (Bluetooth, BLE, XInput, sysfs).
    pub peripheral_battery: bool,
    /// Pulse Shell completo (Barra Superior + Dock nativa estilo macOS em Win32 + Direct2D).
    /// Quando ativo, oculta automaticamente a barra de tarefas nativa do Windows com watchdog.
    pub custom_dock: bool,
    /// Pulse Runner (launcher rápido estilo Raycast/Spotlight com tecla Windows).
    pub pulse_runner: bool,
    /// Intercepta toque isolado na tecla Windows para abrir o Pulse Runner (preserva Win+E/R/V/L/D).
    pub pulse_runner_win_key: bool,
    /// Pulse Assistente: voz local + OpenRouter + Obsidian (atalho global, overlay sem foco).
    pub pulse_assistant: bool,
    /// Pulse Alt+Tab: alternador de janelas próprio (Linux X11; libera o do KDE).
    #[serde(default)]
    pub window_switcher: bool,
    /// Recolhe a dock automaticamente e revela ao encostar na borda inferior.
    pub dock_auto_hide: bool,
    /// Mantido no JSON por retrocompatibilidade; internamente sempre espelha `custom_dock`.
    pub dock_hide_native_taskbar: bool,
    /// Ampliação suave dos ícones ao passar o cursor sobre a dock.
    pub dock_magnification: bool,
    /// Cada janela de um app com várias janelas ganha um ícone próprio na dock.
    #[serde(default)]
    pub dock_separate_windows: bool,
    /// Tamanho base dos ícones da dock em pixels lógicos (32..=64).
    pub dock_icon_size: u32,
    /// Tema visual do Pulse Shell (`"light"` ou `"dark"`), sincronizado com o app.
    pub dock_theme: String,
    /// Caminhos absolutos de executáveis (ou IDs `shell:AppsFolder\...`) fixados na dock.
    pub dock_pinned_apps: Vec<String>,
    /// Chaves dos apps abertos não fixados na ordem escolhida por arraste na dock.
    pub dock_unpinned_order: Vec<String>,
    /// Widgets fixados na Barra Superior na ordem exibida (`cpu`, `ram`, `gpu`, `network`,
    /// `peripherals`, `quotas`, `tray`, `volume`, `clock`).
    pub top_bar_widgets: Vec<String>,
    /// Provedores de Cotas de IA fixados na Barra Superior (vazio = automático: menor cota).
    /// Mantido para retrocompatibilidade; quando `top_bar_quota_windows` está
    /// vazio, esta lista ainda define a seleção antiga por provedor inteiro.
    pub top_bar_quota_providers: Vec<String>,
    /// Janelas específicas de Cotas de IA fixadas na Barra Superior. Formato:
    /// `provedor::window::<rótulo>`, `provedor::auto` (menor cota do
    /// provedor) ou `provedor::credits` (saldo em dólares).
    pub top_bar_quota_windows: Vec<String>,
    /// IDs de dispositivos periféricos fixados na Barra Superior (vazio = automático: menor bateria).
    pub top_bar_peripheral_devices: Vec<String>,
    /// Marca migração única para adicionar o widget `media` por padrão sem
    /// reativá-lo caso o usuário o remova depois.
    #[serde(default)]
    pub top_bar_media_migrated: bool,
    /// Widgets ligados na Dock (ids de [`ALL_DOCK_WIDGETS`], que também define a
    /// ordem de exibição).
    pub dock_widgets: Vec<String>,
    /// Migração única: o tocador sai da Barra Superior quando os widgets da
    /// Dock aparecem. Depois disso, recolocá-lo na Barra é respeitado.
    #[serde(default)]
    pub dock_widgets_migrated: bool,
}

impl Default for BetaFeaturesConfig {
    fn default() -> Self {
        Self {
            peripheral_battery: false,
            custom_dock: false,
            pulse_runner: false,
            pulse_runner_win_key: true,
            pulse_assistant: false,
            window_switcher: false,
            dock_auto_hide: false,
            dock_hide_native_taskbar: false,
            dock_magnification: true,
            dock_separate_windows: false,
            dock_icon_size: DEFAULT_DOCK_ICON_SIZE,
            dock_theme: "light".to_owned(),
            dock_pinned_apps: Vec::new(),
            dock_unpinned_order: Vec::new(),
            top_bar_widgets: default_top_bar_widgets(),
            top_bar_quota_providers: Vec::new(),
            top_bar_quota_windows: Vec::new(),
            top_bar_peripheral_devices: Vec::new(),
            top_bar_media_migrated: true,
            dock_widgets: default_dock_widgets(),
            dock_widgets_migrated: true,
        }
    }
}

impl BetaFeaturesConfig {
    pub fn sanitized(mut self) -> Self {
        // Windows: sem toggle separado, a barra nativa fica sempre oculta com o Shell ativo.
        // Linux: ocultar o painel do Plasma vem ligado com o Shell, pode ser desmarcado e só vale com o Shell ligado.
        #[cfg(not(target_os = "linux"))]
        {
            self.dock_hide_native_taskbar = self.custom_dock;
        }
        #[cfg(target_os = "linux")]
        {
            self.dock_hide_native_taskbar &= self.custom_dock;
        }
        self.dock_icon_size = self
            .dock_icon_size
            .clamp(MIN_DOCK_ICON_SIZE, MAX_DOCK_ICON_SIZE);
        self.dock_theme = if self.dock_theme == "dark" {
            "dark".to_owned()
        } else {
            "light".to_owned()
        };

        let mut unique_apps = Vec::with_capacity(self.dock_pinned_apps.len().min(MAX_PINNED_APPS));
        for raw in self.dock_pinned_apps {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_lowercase();
            if unique_apps
                .iter()
                .any(|existing: &String| existing.to_lowercase() == lower)
            {
                continue;
            }
            unique_apps.push(trimmed.to_owned());
            if unique_apps.len() >= MAX_PINNED_APPS {
                break;
            }
        }
        self.dock_pinned_apps = unique_apps;

        let mut unique_unpinned =
            Vec::with_capacity(self.dock_unpinned_order.len().min(MAX_PINNED_APPS));
        for raw in self.dock_unpinned_order {
            let clean = raw.trim().to_lowercase();
            if clean.is_empty() || unique_unpinned.contains(&clean) {
                continue;
            }
            unique_unpinned.push(clean);
            if unique_unpinned.len() >= MAX_PINNED_APPS {
                break;
            }
        }
        self.dock_unpinned_order = unique_unpinned;

        let mut unique_widgets =
            Vec::with_capacity(self.top_bar_widgets.len().min(ALL_TOP_BAR_WIDGETS.len()) + 2);
        for raw in self.top_bar_widgets {
            let normalized = raw.trim().to_ascii_lowercase();
            if !ALL_TOP_BAR_WIDGETS.contains(&normalized.as_str()) {
                continue;
            }
            if unique_widgets.contains(&normalized) {
                continue;
            }
            unique_widgets.push(normalized);
        }
        // Retrocompatibilidade e invariante: `tray` ("Ícones de outros apps") é
        // sempre obrigatório na Barra Superior. Se o JSON salvo ainda não tinha
        // `tray`, também preserva `volume` logo após `tray` para não sumir o áudio
        // de usuários migrando de versões anteriores.
        let had_tray = unique_widgets.iter().any(|w| w == "tray");
        if !had_tray {
            let insert_at = unique_widgets
                .iter()
                .position(|w| w == "volume" || w == "clock")
                .unwrap_or(unique_widgets.len());
            unique_widgets.insert(insert_at, "tray".to_owned());
            if !unique_widgets.iter().any(|w| w == "volume") {
                unique_widgets.insert(insert_at + 1, "volume".to_owned());
            }
        }
        // Retrocompatibilidade: `brightness` e `battery` passaram a ser widgets
        // configuráveis (no Linux antes eram desenhados fixos). Config salva por
        // uma versão anterior não traz os dois ids e os chips sumiriam depois do
        // update — anexa na ordem do default o que faltar.
        for id in ["brightness", "battery"] {
            if !unique_widgets.iter().any(|w| w == id) {
                unique_widgets.push(id.to_owned());
            }
        }
        // Migração única: ativa o widget `media` por padrão para configs salvas
        // antes da existência do tocador, respeitando remoção manual depois.
        if !self.top_bar_media_migrated {
            if !unique_widgets.iter().any(|w| w == "media") {
                unique_widgets.insert(0, "media".to_owned());
            }
            self.top_bar_media_migrated = true;
        }
        // Migração única dos widgets da Dock: o tocador passa a morar na Dock.
        if !self.dock_widgets_migrated {
            unique_widgets.retain(|w| w != "media");
            self.dock_widgets_migrated = true;
        }
        self.top_bar_widgets = unique_widgets;

        let wanted: Vec<String> = self
            .dock_widgets
            .iter()
            .map(|w| w.trim().to_ascii_lowercase())
            .collect();
        // A ordem é a do usuário (arrasto na Dock): só saem ids desconhecidos e repetidos.
        let mut unique_dock = Vec::new();
        for id in wanted {
            if ALL_DOCK_WIDGETS.contains(&id.as_str()) && !unique_dock.contains(&id) {
                unique_dock.push(id);
            }
        }
        self.dock_widgets = unique_dock;

        let mut unique_quotas = Vec::new();
        for raw in self.top_bar_quota_providers {
            let clean = raw.trim().to_ascii_lowercase();
            if !clean.is_empty() && !unique_quotas.contains(&clean) {
                unique_quotas.push(clean);
                if unique_quotas.len() >= 12 {
                    break;
                }
            }
        }
        self.top_bar_quota_providers = unique_quotas;

        let mut unique_quota_windows = Vec::new();
        for raw in self.top_bar_quota_windows {
            let clean = raw.trim().to_lowercase();
            if clean.is_empty() || clean.len() > 160 {
                continue;
            }
            let Some((provider, selector)) = clean.split_once("::") else {
                continue;
            };
            if provider.trim().is_empty() || selector.trim().is_empty() {
                continue;
            }
            // Só aceita as três formas conhecidas; chaves antigas ou lixo
            // não devem ocupar espaço na Barra Superior.
            if selector != "auto"
                && selector != "*"
                && selector != "credits"
                && !selector.starts_with("window::")
            {
                continue;
            }
            if !unique_quota_windows.contains(&clean) {
                unique_quota_windows.push(clean);
                if unique_quota_windows.len() >= 24 {
                    break;
                }
            }
        }
        self.top_bar_quota_windows = unique_quota_windows;

        let mut unique_periphs = Vec::new();
        for raw in self.top_bar_peripheral_devices {
            let clean = raw.trim().to_owned();
            if !clean.is_empty() && !unique_periphs.contains(&clean) {
                unique_periphs.push(clean);
                if unique_periphs.len() >= 12 {
                    break;
                }
            }
        }
        self.top_bar_peripheral_devices = unique_periphs;

        self
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DockSettingsPatch {
    pub dock_auto_hide: Option<bool>,
    pub dock_hide_native_taskbar: Option<bool>,
    pub dock_magnification: Option<bool>,
    pub dock_separate_windows: Option<bool>,
    pub dock_icon_size: Option<u32>,
    pub dock_pinned_apps: Option<Vec<String>>,
    pub dock_unpinned_order: Option<Vec<String>>,
    pub dock_widgets: Option<Vec<String>>,
    pub top_bar_widgets: Option<Vec<String>>,
    pub top_bar_quota_providers: Option<Vec<String>>,
    pub top_bar_quota_windows: Option<Vec<String>>,
    pub top_bar_peripheral_devices: Option<Vec<String>>,
}

static CONFIG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock() -> &'static Mutex<()> {
    CONFIG_LOCK.get_or_init(|| Mutex::new(()))
}

fn config_file() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("beta-features.json")
}

pub fn load() -> BetaFeaturesConfig {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked()
}

fn load_unlocked() -> BetaFeaturesConfig {
    fs::read_to_string(config_file())
        .ok()
        .and_then(|content| serde_json::from_str::<BetaFeaturesConfig>(&content).ok())
        .unwrap_or_default()
        .sanitized()
}

fn save_unlocked(config: &BetaFeaturesConfig) -> Result<(), String> {
    let file = config_file();
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let content = serde_json::to_string_pretty(config).map_err(|error| error.to_string())?;
    fs::write(file, content).map_err(|error| error.to_string())
}

/// Atualiza o tema do Pulse Shell quando o usuário alterna Claro/Escuro no Pulse.
pub fn sync_theme(theme: &str) {
    let normalized = if theme == "dark" { "dark" } else { "light" };
    let updated = {
        let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
        let mut config = load_unlocked();
        if config.dock_theme == normalized {
            return;
        }
        config.dock_theme = normalized.to_owned();
        let _ = save_unlocked(&config);
        config
    };
    if updated.custom_dock {
        let _ = std::thread::Builder::new()
            .name("pulse-shell-theme".to_owned())
            .spawn(move || {
                let _ = crate::custom_dock::apply_config(&updated);
            });
    }
}

/// Adiciona ou remove um aplicativo fixado a partir do menu nativo da Dock.
pub fn toggle_pinned_app(exe_path: &str) -> Result<BetaFeaturesConfig, String> {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return Err("Caminho do aplicativo inválido.".to_owned());
    }
    let updated = {
        let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
        let mut config = load_unlocked();
        let lower = trimmed.to_lowercase();
        if let Some(pos) = config
            .dock_pinned_apps
            .iter()
            .position(|entry| entry.to_lowercase() == lower)
        {
            config.dock_pinned_apps.remove(pos);
        } else {
            config.dock_pinned_apps.push(trimmed.to_owned());
        }
        let sanitized = config.sanitized();
        save_unlocked(&sanitized)?;
        sanitized
    };
    Ok(updated)
}

/// Religa um widget antes do primeiro que o segue na ordem de fábrica, sem
/// mexer na ordem que o usuário montou para os outros.
fn insert_dock_widget(widgets: &mut Vec<String>, id: &str) {
    if widgets.iter().any(|w| w == id) {
        return;
    }
    let rank = |w: &str| ALL_DOCK_WIDGETS.iter().position(|known| *known == w);
    let at = widgets
        .iter()
        .position(|w| rank(w) > rank(id))
        .unwrap_or(widgets.len());
    widgets.insert(at, id.to_owned());
}

/// Salva a ordem dos widgets depois de arrastar na Dock.
#[cfg(windows)]
pub fn save_dock_widgets(widgets: Vec<String>) -> Result<BetaFeaturesConfig, String> {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut config = load_unlocked();
    config.dock_widgets = widgets;
    let sanitized = config.sanitized();
    save_unlocked(&sanitized)?;
    Ok(sanitized)
}

/// Liga ou desliga um widget da Dock (menu de contexto da própria Dock).
pub fn set_dock_widget(id: &str, enabled: bool) -> Result<BetaFeaturesConfig, String> {
    if !ALL_DOCK_WIDGETS.contains(&id) {
        return Err(format!("Widget da Dock desconhecido: {id}"));
    }
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut config = load_unlocked();
    if !enabled {
        config.dock_widgets.retain(|w| w != id);
    } else {
        insert_dock_widget(&mut config.dock_widgets, id);
    }
    let sanitized = config.sanitized();
    save_unlocked(&sanitized)?;
    Ok(sanitized)
}

/// Salva a ordem dos ícones da Dock após drag-and-drop nativo.
///
/// `pinned` são os caminhos/IDs fixados (a mesma ordem de `dock_pinned_apps`);
/// `unpinned` são as chaves dos apps abertos que não estão fixados.
pub fn save_dock_order(
    pinned: Vec<String>,
    unpinned: Vec<String>,
) -> Result<BetaFeaturesConfig, String> {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut config = load_unlocked();
    config.dock_pinned_apps = pinned;
    config.dock_unpinned_order = unpinned;
    let sanitized = config.sanitized();
    save_unlocked(&sanitized)?;
    Ok(sanitized)
}

/// Salva uma nova ordem de widgets da Barra Superior a partir do drag-and-drop nativo.
pub fn save_top_bar_widgets(widgets: Vec<String>) -> Result<BetaFeaturesConfig, String> {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut config = load_unlocked();
    config.top_bar_widgets = widgets;
    let sanitized = config.sanitized();
    save_unlocked(&sanitized)?;
    Ok(sanitized)
}

/// Alterna o auto-ocultar da Dock a partir do menu contextual da Barra Superior.
pub fn toggle_dock_auto_hide() -> Result<BetaFeaturesConfig, String> {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut config = load_unlocked();
    config.dock_auto_hide = !config.dock_auto_hide;
    let sanitized = config.sanitized();
    save_unlocked(&sanitized)?;
    Ok(sanitized)
}

/// Desliga a flag do Pulse Shell quando o usuário pede "Restaurar barra do Windows"
/// a partir do menu nativo da Barra Superior / Dock ou da UI de emergência.
pub fn disable_custom_dock_flag() -> Result<BetaFeaturesConfig, String> {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut config = load_unlocked();
    config.custom_dock = false;
    config.dock_hide_native_taskbar = false;
    let sanitized = config.sanitized();
    save_unlocked(&sanitized)?;
    Ok(sanitized)
}

#[tauri::command]
pub fn get_beta_features() -> BetaFeaturesConfig {
    load()
}

/// Versão síncrona compartilhada entre o comando Tauri e as tools do Assistente.
/// Deve sempre rodar fora da thread principal da UI (`spawn_blocking` ou thread dedicada).
pub fn set_feature_enabled_sync(
    app: Option<&AppHandle>,
    feature: &str,
    enabled: bool,
) -> Result<BetaFeaturesConfig, String> {
    let updated = {
        let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
        let mut config = load_unlocked();
        match feature {
            "peripheralBattery" => {
                config.peripheral_battery = enabled;
            }
            "customDock" => {
                if enabled && !crate::custom_dock::is_supported() {
                    return Err(
                        "A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11."
                            .to_owned(),
                    );
                }
                config.custom_dock = enabled;
                // Ligar o Shell oculta o painel nativo por padrão (Windows e Linux/KDE). No
                // Linux o usuário pode desmarcar a opção depois, sem desligar o Shell.
                config.dock_hide_native_taskbar = enabled;
            }
            "pulseRunner" => {
                config.pulse_runner = enabled;
            }
            "pulseRunnerWinKey" => {
                config.pulse_runner_win_key = enabled;
            }
            "pulseAssistant" => {
                if enabled && !crate::assistant::platform_supported() {
                    return Err(crate::assistant::UNSUPPORTED_PLATFORM.to_owned());
                }
                config.pulse_assistant = enabled;
            }
            "windowSwitcher" => {
                config.window_switcher = enabled;
            }
            other => {
                return Err(format!("Recurso Beta desconhecido: {other}"));
            }
        }
        let sanitized = config.sanitized();
        save_unlocked(&sanitized)?;
        sanitized
    };

    if feature == "customDock" {
        let res = crate::custom_dock::apply_config(&updated);
        if let Err(err) = res {
            let _ = disable_custom_dock_flag();
            return Err(err);
        }
    } else if feature == "peripheralBattery" && updated.custom_dock {
        let _ = crate::custom_dock::apply_config(&updated);
    } else if feature == "pulseAssistant" {
        let res = crate::assistant::apply(enabled);
        crate::debug::record_result(
            "assistant_toggle",
            0,
            &res,
            "Não foi possível aplicar o Pulse Assistente",
        );
        if let Err(err) = res {
            if let Some(handle) = app {
                let _ = handle.emit("pulse://beta-features-changed", &updated);
            }
            return Err(err);
        }
    } else if feature == "windowSwitcher" {
        if let Err(err) = crate::window_switcher::apply(enabled) {
            // Ligar falhou (Wayland, atalho ocupado, sem kglobalaccel): a flag
            // volta a desligada para o próximo início não tentar em silêncio.
            if enabled {
                let reverted = {
                    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
                    let mut config = load_unlocked();
                    config.window_switcher = false;
                    let sanitized = config.sanitized();
                    let _ = save_unlocked(&sanitized);
                    sanitized
                };
                if let Some(handle) = app {
                    let _ = handle.emit("pulse://beta-features-changed", &reverted);
                }
            }
            return Err(err);
        }
    } else if feature == "pulseRunner" || feature == "pulseRunnerWinKey" {
        let hook_active = updated.pulse_runner && updated.pulse_runner_win_key;
        crate::launcher::apply_win_key_hook(hook_active);
    }

    crate::self_memory::invalidate_cache();
    if let Some(handle) = app {
        let _ = handle.emit("pulse://beta-features-changed", &updated);
    }
    Ok(updated)
}

#[tauri::command]
pub async fn set_beta_feature_enabled(
    app: AppHandle,
    feature: String,
    enabled: bool,
) -> Result<BetaFeaturesConfig, String> {
    // Nunca executa apply_config na thread principal da UI do Tauri para não
    // bloquear o loop de mensagens durante ABM_SETSTATE / AppBar / TrayProxy.
    tauri::async_runtime::spawn_blocking(move || {
        set_feature_enabled_sync(Some(&app), &feature, enabled)
    })
    .await
    .map_err(|e| format!("Falha ao aplicar recurso Beta: {e}"))?
}

/// Versão síncrona compartilhada de `update_dock_settings`.
pub fn update_dock_settings_sync(
    app: Option<&AppHandle>,
    patch: DockSettingsPatch,
) -> Result<BetaFeaturesConfig, String> {
    let updated = {
        let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
        let mut config = load_unlocked();
        if let Some(auto_hide) = patch.dock_auto_hide {
            config.dock_auto_hide = auto_hide;
        }
        // Windows: `dock_hide_native_taskbar` permanece vinculado a `custom_dock` em
        // `sanitized()`. Linux: o usuário pode desmarcar (ligado por padrão com o Shell).
        #[cfg(target_os = "linux")]
        if let Some(hide) = patch.dock_hide_native_taskbar {
            config.dock_hide_native_taskbar = hide;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = patch.dock_hide_native_taskbar;
        if let Some(mag) = patch.dock_magnification {
            config.dock_magnification = mag;
        }
        if let Some(separate) = patch.dock_separate_windows {
            config.dock_separate_windows = separate;
        }
        if let Some(icon_size) = patch.dock_icon_size {
            config.dock_icon_size = icon_size;
        }
        if let Some(pinned) = patch.dock_pinned_apps {
            config.dock_pinned_apps = pinned;
        }
        if let Some(unpinned) = patch.dock_unpinned_order {
            config.dock_unpinned_order = unpinned;
        }
        if let Some(widgets) = patch.dock_widgets {
            config.dock_widgets = widgets;
        }
        if let Some(widgets) = patch.top_bar_widgets {
            config.top_bar_widgets = widgets;
        }
        if let Some(quotas) = patch.top_bar_quota_providers {
            config.top_bar_quota_providers = quotas;
        }
        if let Some(quota_windows) = patch.top_bar_quota_windows {
            config.top_bar_quota_windows = quota_windows;
        }
        if let Some(periphs) = patch.top_bar_peripheral_devices {
            config.top_bar_peripheral_devices = periphs;
        }
        let sanitized = config.sanitized();
        save_unlocked(&sanitized)?;
        sanitized
    };

    if updated.custom_dock {
        crate::custom_dock::apply_config(&updated)?;
    }

    if let Some(handle) = app {
        let _ = handle.emit("pulse://beta-features-changed", &updated);
    }
    Ok(updated)
}

#[tauri::command]
pub async fn update_dock_settings(
    app: AppHandle,
    patch: DockSettingsPatch,
) -> Result<BetaFeaturesConfig, String> {
    tauri::async_runtime::spawn_blocking(move || update_dock_settings_sync(Some(&app), patch))
        .await
        .map_err(|e| format!("Falha ao aplicar configuração do Pulse Shell: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_disables_all_beta_features_and_sets_top_bar_widgets() {
        let cfg = BetaFeaturesConfig::default();
        assert!(!cfg.peripheral_battery);
        assert!(!cfg.custom_dock);
        assert!(!cfg.pulse_assistant);
        assert!(!cfg.dock_hide_native_taskbar);
        assert!(cfg.dock_magnification);
        assert_eq!(cfg.dock_icon_size, DEFAULT_DOCK_ICON_SIZE);
        assert_eq!(
            cfg.top_bar_widgets,
            vec![
                "cpu",
                "ram",
                "gpu",
                "peripherals",
                "quotas",
                "tray",
                "volume",
                "clock",
                "brightness",
                "battery"
            ]
        );
    }

    #[test]
    fn sanitize_binds_hide_taskbar_to_custom_dock_and_deduplicates_lists() {
        let cfg = BetaFeaturesConfig {
            custom_dock: true,
            dock_hide_native_taskbar: false,
            dock_icon_size: 200,
            dock_theme: "invalid".to_owned(),
            dock_pinned_apps: vec![
                "  C:\\App\\One.exe ".to_owned(),
                "c:\\app\\one.exe".to_owned(),
                "".to_owned(),
                "C:\\App\\Two.exe".to_owned(),
            ],
            dock_unpinned_order: vec![
                "  AUMID:App.One ".to_owned(),
                "aumid:app.one".to_owned(),
                "".to_owned(),
                "c:\\app\\two.exe".to_owned(),
            ],
            top_bar_widgets: vec![
                " CPU ".to_owned(),
                "quotas".to_owned(),
                "cpu".to_owned(),
                "invalido".to_owned(),
                "network".to_owned(),
            ],
            top_bar_quota_windows: vec![
                " Claude::window::Semanal ".to_owned(),
                "claude::window::semanal".to_owned(),
                "invalido".to_owned(),
                "opencode-go::auto".to_owned(),
                "openrouter::credits".to_owned(),
            ],
            ..BetaFeaturesConfig::default()
        }
        .sanitized();

        assert_eq!(cfg.dock_hide_native_taskbar, !cfg!(target_os = "linux"));
        assert_eq!(cfg.dock_icon_size, MAX_DOCK_ICON_SIZE);
        assert_eq!(cfg.dock_theme, "light");
        assert_eq!(
            cfg.dock_pinned_apps,
            vec!["C:\\App\\One.exe".to_owned(), "C:\\App\\Two.exe".to_owned()]
        );
        assert_eq!(
            cfg.dock_unpinned_order,
            vec!["aumid:app.one".to_owned(), "c:\\app\\two.exe".to_owned()]
        );
        assert_eq!(
            cfg.top_bar_widgets,
            vec![
                "cpu".to_owned(),
                "quotas".to_owned(),
                "network".to_owned(),
                "tray".to_owned(),
                "volume".to_owned(),
                "brightness".to_owned(),
                "battery".to_owned()
            ]
        );
        assert_eq!(
            cfg.top_bar_quota_windows,
            vec![
                "claude::window::semanal".to_owned(),
                "opencode-go::auto".to_owned(),
                "openrouter::credits".to_owned()
            ]
        );
    }

    #[test]
    fn deserializing_legacy_config_keeps_default_top_bar_widgets() {
        let legacy =
            r#"{"peripheralBattery":false,"customDock":true,"dockHideNativeTaskbar":false}"#;
        let parsed: BetaFeaturesConfig = serde_json::from_str(legacy).unwrap();
        let clean = parsed.sanitized();
        assert!(clean.custom_dock);
        assert_eq!(clean.dock_hide_native_taskbar, !cfg!(target_os = "linux"));
        assert_eq!(clean.top_bar_widgets, default_top_bar_widgets());
    }

    #[test]
    fn sanitized_appends_brightness_and_battery_to_saved_config_without_them() {
        // Config salva por uma versão anterior à Barra Superior configurável:
        // `brightness` e `battery` eram desenhados fixos e não estão na lista.
        let legacy = r#"{"topBarWidgets":["ram","gpu","cpu","peripherals","quotas","tray","network","volume","clock"]}"#;
        let parsed: BetaFeaturesConfig = serde_json::from_str(legacy).unwrap();
        let clean = parsed.sanitized();
        assert_eq!(
            clean.top_bar_widgets,
            vec![
                "ram".to_owned(),
                "gpu".to_owned(),
                "cpu".to_owned(),
                "peripherals".to_owned(),
                "quotas".to_owned(),
                "tray".to_owned(),
                "network".to_owned(),
                "volume".to_owned(),
                "clock".to_owned(),
                "brightness".to_owned(),
                "battery".to_owned()
            ]
        );
        assert!(clean.top_bar_media_migrated);

        // Segunda passada não duplica nem reordena o que já existe.
        let again = BetaFeaturesConfig {
            top_bar_widgets: clean.top_bar_widgets.clone(),
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert_eq!(again.top_bar_widgets, clean.top_bar_widgets);

        // Depois de migrado, remover `media` manualmente é respeitado.
        let without_media = BetaFeaturesConfig {
            top_bar_widgets: vec!["cpu".to_owned(), "tray".to_owned(), "clock".to_owned()],
            top_bar_media_migrated: true,
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert!(!without_media.top_bar_widgets.iter().any(|w| w == "media"));
    }

    #[test]
    fn tocador_sai_da_barra_superior_uma_vez_e_widgets_da_dock_ligam_por_padrao() {
        let legacy =
            r#"{"topBarWidgets":["media","cpu","tray","clock"],"topBarMediaMigrated":true}"#;
        let parsed: BetaFeaturesConfig = serde_json::from_str(legacy).unwrap();
        let clean = parsed.sanitized();
        assert!(!clean.top_bar_widgets.iter().any(|w| w == "media"));
        assert_eq!(clean.dock_widgets, default_dock_widgets());
        assert!(clean.dock_widgets_migrated);

        // Depois da migração, recolocar o tocador na Barra Superior é respeitado.
        let back = BetaFeaturesConfig {
            top_bar_widgets: vec!["media".to_owned(), "cpu".to_owned(), "tray".to_owned()],
            ..clean
        }
        .sanitized();
        assert_eq!(back.top_bar_widgets[0], "media");
    }

    #[test]
    fn widgets_da_dock_preservam_a_ordem_sem_duplicar_nem_aceitar_ids_invalidos() {
        let cfg = BetaFeaturesConfig {
            dock_widgets: vec![
                " TRASH ".to_owned(),
                "clock".to_owned(),
                "trash".to_owned(),
                "invalido".to_owned(),
                "github".to_owned(),
                "quotas".to_owned(),
                "media".to_owned(),
            ],
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert_eq!(
            cfg.dock_widgets,
            vec!["trash", "clock", "github", "quotas", "media"]
        );

        let mut order = vec!["trash".to_owned(), "clock".to_owned()];
        insert_dock_widget(&mut order, "system");
        insert_dock_widget(&mut order, "system");
        assert_eq!(order, vec!["system", "trash", "clock"]);

        let none = BetaFeaturesConfig {
            dock_widgets: Vec::new(),
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert!(none.dock_widgets.is_empty());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_panel_opt_in_tests {
    use super::*;

    #[test]
    fn plasma_panel_hiding_can_be_unchecked_and_requires_the_shell() {
        let unchecked = BetaFeaturesConfig {
            custom_dock: true,
            dock_hide_native_taskbar: false,
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert!(!unchecked.dock_hide_native_taskbar);

        let opted_in = BetaFeaturesConfig {
            custom_dock: true,
            dock_hide_native_taskbar: true,
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert!(opted_in.dock_hide_native_taskbar);

        let shell_off = BetaFeaturesConfig {
            custom_dock: false,
            dock_hide_native_taskbar: true,
            ..BetaFeaturesConfig::default()
        }
        .sanitized();
        assert!(!shell_off.dock_hide_native_taskbar);
    }
}
