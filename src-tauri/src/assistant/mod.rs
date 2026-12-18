//! Pulse Assistente: assistente de voz local com raciocínio no OpenRouter.
//!
//! - Voz (VAD, fala→texto, texto→fala) e embeddings rodam **localmente** no
//!   processo `pulse-assistant-host` (`host.rs`).
//! - Só o texto do pedido (e o print, quando a fala pede a tela) vai ao
//!   OpenRouter, com a chave e as regras de privacidade do usuário.
//! - Custos e uso ficam em SQLite local (`usage_db.rs`), sem texto de conversa.
//! - Desligado por padrão (flag `pulseAssistant` dos Recursos Beta).

pub mod answer;
pub mod config;
pub mod context;
pub mod dictation;
pub mod host;
pub mod hotkey;
pub mod intent;
pub mod llm;
pub mod meeting;
pub mod memory;
pub mod models;
pub mod openrouter_models;
pub mod overlay;
pub mod secrets;
pub mod session;
pub mod tools;
pub mod usage_db;
pub mod vault;
pub mod vocabulary;
#[cfg(target_os = "linux")]
pub mod x11;

use host::protocol::{Command, ModelPaths};
use models::ModelKind;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

static ENABLED: AtomicBool = AtomicBool::new(false);
static DOWNLOADS: Mutex<Option<HashMap<String, models::DownloadProgress>>> = Mutex::new(None);
static DICTATION_HOTKEY_ERROR: Mutex<Option<String>> = Mutex::new(None);
static MEETING_HOTKEY_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub const DOWNLOAD_EVENT: &str = "pulse://assistant-download";

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Windows e Linux. No Linux o atalho global e a captura de tela usam o X11;
/// no Wayland o atalho pode não disparar (`hotkey::platform_note`).
pub fn platform_supported() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

pub const UNSUPPORTED_PLATFORM: &str =
    "O Pulse Assistente está disponível apenas no Windows e no Linux por enquanto.";

pub(crate) fn openrouter_key() -> Option<String> {
    crate::subscription_usage::openrouter_key()
}

fn installed_path(kind: ModelKind, preferred: Option<&str>) -> Option<String> {
    models::installed_of(kind, preferred).and_then(models::host_path)
}

/// Comando de configuração do processo de voz com os modelos instalados.
pub fn host_configure_command() -> Command {
    let cfg = config::load();
    Command::Configure {
        models: ModelPaths {
            vad: installed_path(ModelKind::Vad, None),
            asr_dir: installed_path(ModelKind::Stt, Some(&cfg.stt_model)),
            tts_dir: installed_path(ModelKind::Tts, Some(&cfg.voice)),
            embed_dir: installed_path(ModelKind::Embed, None),
        },
        speech_rate: cfg.speech_rate,
        // Metade dos núcleos (até 8): o Parakeet de precisão total é pesado.
        threads: std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(2, 8) as i32)
            .unwrap_or(2),
        voice_sid: cfg.voice_sid,
        language: cfg.speech_language.clone(),
        wake_templates: Some(host::wake_templates_path().to_string_lossy().into_owned()),
    }
}

/// Fala→texto pronto (VAD + STT instalados e processo de voz disponível).
pub fn listening_ready() -> bool {
    host::is_available()
        && models::installed_of(ModelKind::Vad, None).is_some()
        && models::installed_of(ModelKind::Stt, None).is_some()
}

/// Texto→fala pronto.
pub fn voice_ready() -> bool {
    host::is_available() && models::installed_of(ModelKind::Tts, None).is_some()
}

pub fn embeddings_available() -> bool {
    host::is_available() && models::installed_of(ModelKind::Embed, None).is_some()
}

pub fn embed_texts(texts: Vec<String>) -> Result<Vec<Vec<f32>>, String> {
    host::embed(texts)
}

/// Checagens antes de abrir o microfone.
pub fn preflight(cfg: &config::AssistantConfig) -> Result<(), String> {
    if !platform_supported() {
        return Err(UNSUPPORTED_PLATFORM.into());
    }
    if !host::is_available() {
        return Err("Componente de voz não encontrado nesta instalação do Pulse.".into());
    }
    if !listening_ready() {
        return Err("Baixe os modelos de voz no Pulse Assistente antes de usar.".into());
    }
    if openrouter_key().is_none() {
        return Err("Configure a chave do OpenRouter no Pulse Assistente.".into());
    }
    let budget = usage_db::current_budget(cfg.daily_budget_usd, cfg.monthly_budget_usd)?;
    if budget.blocked {
        return Err(budget
            .message
            .unwrap_or_else(|| "Orçamento atingido.".into()));
    }
    Ok(())
}

pub fn init(app: AppHandle) {
    overlay::prepare(&app);
    let resource_dir = app.path().resource_dir().ok();
    host::configure(
        host::locate(resource_dir),
        std::sync::Arc::new(session::on_host_event),
    );
    session::init(app.clone());
    dictation::init(&app);
    meeting::init(&app);
    // `pulse-windows --assistant-toggle` / `--dictation-toggle` numa segunda instância:
    // mesmo efeito do atalho global (útil no Wayland, ligado a um atalho do sistema).
    #[cfg(unix)]
    {
        crate::single_instance::unix::set_assistant_handler(|| {
            if is_enabled() {
                std::thread::spawn(session::on_hotkey);
            }
        });
        let app_for_dict = app.clone();
        crate::single_instance::unix::set_dictation_handler(move || {
            if is_enabled() && config::load().dictation.enabled {
                let app = app_for_dict.clone();
                std::thread::spawn(move || {
                    let _ = dictation::toggle(&app);
                });
            }
        });
    }
    let enabled = crate::beta_features::load().pulse_assistant;
    let _ = std::thread::Builder::new()
        .name("pulse-assistant-start".into())
        .spawn(move || {
            // Antes do processo de voz abrir os arquivos (o Windows trava
            // arquivo em uso): devolve o espaço dos modelos aposentados.
            models::prune_retired();
            if enabled {
                if let Err(e) = apply(true) {
                    crate::debug::record_failure(
                        "assistant_start",
                        0,
                        crate::debug::Failure::new("Assistente não iniciou").detail(e),
                    );
                }
            }
        });
}

/// Liga/desliga: atalho, processo de voz e escuta da palavra de ativação.
pub fn apply(enabled: bool) -> Result<(), String> {
    if !enabled {
        ENABLED.store(false, Ordering::Relaxed);
        hotkey::unregister();
        hotkey::unregister_in(hotkey::Slot::Dictation);
        hotkey::unregister_in(hotkey::Slot::Meeting);
        dictation::cancel();
        session::interrupt();
        session::dismiss();
        host::stop();
        session::set_voice_model_state("unloaded", None);
        if let Some(app) = session::app_handle() {
            overlay::destroy(app);
        }
        crate::self_memory::invalidate_cache();
        return Ok(());
    }
    if !platform_supported() {
        return Err(UNSUPPORTED_PLATFORM.into());
    }
    ENABLED.store(true, Ordering::Relaxed);
    reconfigure()
}

/// Reaplica preferências (atalho, modelos, palavra de ativação).
pub fn reconfigure() -> Result<(), String> {
    if !is_enabled() {
        return Ok(());
    }
    let cfg = config::load();
    let hotkey_result = hotkey::register(&cfg.hotkey, || {
        std::thread::spawn(session::on_hotkey);
    });
    if cfg.dictation.enabled {
        if cfg.dictation.hotkey == cfg.hotkey {
            hotkey::unregister_in(hotkey::Slot::Dictation);
            *DICTATION_HOTKEY_ERROR
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(
                "O atalho do ditado não pode ser igual ao atalho do Assistente. Escolha outra combinação."
                    .into(),
            );
        } else {
            let app_for_dict = session::app_handle();
            let dict_res =
                hotkey::register_in(hotkey::Slot::Dictation, &cfg.dictation.hotkey, move || {
                    if let Some(app) = app_for_dict {
                        std::thread::spawn(move || {
                            let _ = dictation::toggle(app);
                        });
                    }
                });
            crate::debug::record_result(
                "dictation_hotkey_register",
                0,
                &dict_res,
                "Falha ao registrar o atalho global de ditado",
            );
            *DICTATION_HOTKEY_ERROR
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = dict_res.err();
        }
    } else {
        hotkey::unregister_in(hotkey::Slot::Dictation);
        *DICTATION_HOTKEY_ERROR
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }
    if cfg.meeting.hotkey_enabled {
        let conflicts_assistant = cfg.meeting.hotkey == cfg.hotkey;
        let conflicts_dictation =
            cfg.dictation.enabled && cfg.meeting.hotkey == cfg.dictation.hotkey;
        if conflicts_assistant || conflicts_dictation {
            hotkey::unregister_in(hotkey::Slot::Meeting);
            *MEETING_HOTKEY_ERROR
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(
                "O atalho de reunião não pode ser igual ao do Assistente ou do Ditado. Escolha outra combinação."
                    .into(),
            );
        } else {
            let app_for_meeting = session::app_handle();
            let meet_res =
                hotkey::register_in(hotkey::Slot::Meeting, &cfg.meeting.hotkey, move || {
                    if let Some(app) = app_for_meeting {
                        std::thread::spawn(move || {
                            meeting::on_hotkey(app);
                        });
                    }
                });
            crate::debug::record_result(
                "meeting_hotkey_register",
                0,
                &meet_res,
                "Falha ao registrar o atalho global de reunião",
            );
            *MEETING_HOTKEY_ERROR
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = meet_res.err();
        }
    } else {
        hotkey::unregister_in(hotkey::Slot::Meeting);
        *MEETING_HOTKEY_ERROR
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }
    if host::is_running() {
        host::send_if_running(&host_configure_command());
    }
    if session::calibrating() {
        // Treino do nome em andamento: a escuta contínua fica pausada até o
        // fim da gravação (o guard do treino a restaura). Reativar aqui faria
        // o "Pulse" da gravação acionar o assistente.
    } else if cfg.wake_word && listening_ready() {
        host::send(&Command::SetWakeListening { enabled: true })?;
    } else {
        host::send_if_running(&Command::SetWakeListening { enabled: false });
    }
    hotkey_result
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantStatus {
    pub enabled: bool,
    pub platform_supported: bool,
    pub host_available: bool,
    pub host_running: bool,
    pub host_error: Option<String>,
    pub key_configured: bool,
    pub brave_configured: bool,
    pub listening_ready: bool,
    pub voice_ready: bool,
    /// Estado real do modelo de reconhecimento de voz em memória:
    /// `"unloaded"` | `"loading"` | `"ready"` | `"error"`.
    pub voice_model_state: String,
    pub voice_model_error: Option<String>,
    pub hotkey_label: String,
    /// Limitação do atalho global nesta sessão (ex.: Wayland), se houver.
    pub hotkey_note: Option<String>,
    /// Erro ao registrar o atalho global de ditado, se houver.
    pub dictation_hotkey_error: Option<String>,
    /// Erro ao registrar o atalho global de reunião, se houver.
    pub meeting_hotkey_error: Option<String>,
    pub config: config::AssistantConfig,
    pub models: Vec<models::ModelStatus>,
    pub downloads: Vec<models::DownloadProgress>,
    pub vault: vault::VaultStatus,
    pub budget: Option<usage_db::BudgetState>,
}

fn status() -> AssistantStatus {
    let cfg = config::load();
    let model_state = session::voice_model_state();
    AssistantStatus {
        enabled: is_enabled(),
        platform_supported: platform_supported(),
        host_available: host::is_available(),
        host_running: host::is_running(),
        host_error: host::last_error(),
        key_configured: openrouter_key().is_some(),
        brave_configured: tools::web::brave_key().is_some(),
        listening_ready: listening_ready(),
        voice_ready: voice_ready(),
        voice_model_state: model_state.state,
        voice_model_error: model_state.error,
        hotkey_label: hotkey::label(&cfg.hotkey),
        hotkey_note: hotkey::platform_note(),
        dictation_hotkey_error: DICTATION_HOTKEY_ERROR.lock().ok().and_then(|g| g.clone()),
        meeting_hotkey_error: MEETING_HOTKEY_ERROR.lock().ok().and_then(|g| g.clone()),
        models: models::statuses(),
        downloads: DOWNLOADS
            .lock()
            .ok()
            .and_then(|d| d.as_ref().map(|m| m.values().cloned().collect()))
            .unwrap_or_default(),
        vault: vault::status(),
        budget: usage_db::current_budget(cfg.daily_budget_usd, cfg.monthly_budget_usd).ok(),
        config: cfg,
    }
}

#[tauri::command]
pub async fn assistant_get_status() -> Result<AssistantStatus, String> {
    tauri::async_runtime::spawn_blocking(status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn assistant_save_config(
    app: AppHandle,
    config: config::AssistantConfig,
) -> Result<AssistantStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let previous = config::load();
        let saved = config::save(config)?;
        if saved.vault.path != previous.vault.path {
            vault::reset();
        }
        // Impressões acústicas acompanham a lista do treino: apagar uma
        // gravação (ou trocar o nome) apaga o vetor correspondente. O áudio
        // nunca foi gravado.
        if saved.wake_name != previous.wake_name || saved.wake_samples != previous.wake_samples {
            let path = host::wake_templates_path();
            if saved.wake_name != previous.wake_name {
                let _ = host::voiceprint::clear(&path);
            } else {
                let ids: Vec<String> = saved
                    .wake_samples
                    .iter()
                    .filter_map(|s| s.id.clone())
                    .collect();
                let _ = host::voiceprint::retain(&path, &ids);
            }
            host::send_if_running(&Command::SetWakeTemplates {
                path: Some(path.to_string_lossy().into_owned()),
            });
        }
        let result = reconfigure();
        crate::debug::record_result(
            "assistant_save_config",
            0,
            &result,
            "Preferências salvas, mas não aplicadas",
        );
        result?;
        let _ = app.emit(tools::pulse::CONFIG_CHANGED_EVENT, ());
        Ok(status())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Seleciona um modelo de reconhecimento de fala (STT) instalado e, quando
/// pedido, dispara o carregamento em memória para ficar pronto imediatamente.
#[tauri::command]
pub async fn assistant_select_stt_model(
    app: AppHandle,
    id: String,
    preload: Option<bool>,
) -> Result<AssistantStatus, String> {
    let spec = models::find(&id).ok_or("Modelo desconhecido.")?;
    if spec.kind != ModelKind::Stt {
        return Err("Esse modelo não é de reconhecimento de voz.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if !models::is_installed(spec) {
            return Err("Esse modelo ainda não foi baixado.".into());
        }
        let mut cfg = config::load();
        if cfg.stt_model != spec.id {
            cfg.stt_model = spec.id.to_owned();
            config::save(cfg)?;
            reconfigure()?;
            let _ = app.emit(tools::pulse::CONFIG_CHANGED_EVENT, ());
        }
        if preload.unwrap_or(true) && is_enabled() && listening_ready() {
            session::set_voice_model_state("loading", None);
            let _ = std::thread::Builder::new()
                .name("pulse-assistant-preload".into())
                .spawn(|| {
                    if let Err(err) = host::send(&Command::PreloadAsr) {
                        session::set_voice_model_state("error", Some(err));
                    }
                });
        }
        Ok(status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn assistant_download_model(
    app: AppHandle,
    id: String,
) -> Result<AssistantStatus, String> {
    let spec = models::find(&id).ok_or("Modelo desconhecido.")?;
    {
        let mut d = DOWNLOADS.lock().map_err(|_| "estado indisponível")?;
        let map = d.get_or_insert_with(HashMap::new);
        if map.contains_key(&id) {
            return Err("Esse modelo já está sendo baixado.".into());
        }
        map.insert(
            id.clone(),
            models::DownloadProgress {
                id: id.clone(),
                downloaded: 0,
                total: spec.total_bytes(),
                stage: "download".into(),
            },
        );
    }
    let app2 = app.clone();
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut last_emit = std::time::Instant::now();
        models::install(spec, &mut |p| {
            if last_emit.elapsed().as_millis() >= 500 || p.stage != "download" {
                last_emit = std::time::Instant::now();
                if let Ok(mut d) = DOWNLOADS.lock() {
                    if let Some(map) = d.as_mut() {
                        map.insert(p.id.clone(), p.clone());
                    }
                }
                let _ = app2.emit(DOWNLOAD_EVENT, &p);
            }
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Ok(mut d) = DOWNLOADS.lock() {
        if let Some(map) = d.as_mut() {
            map.remove(&id);
        }
    }
    crate::debug::record_result(
        "assistant_model_download",
        started.elapsed().as_millis(),
        &result,
        "Download do modelo do assistente falhou",
    );
    result?;
    let _ = tauri::async_runtime::spawn_blocking(reconfigure).await;
    let _ = app.emit(
        DOWNLOAD_EVENT,
        serde_json::json!({ "id": id, "stage": "done" }),
    );
    let _ = app.emit(tools::pulse::CONFIG_CHANGED_EVENT, ());
    assistant_get_status().await
}

#[tauri::command]
pub async fn assistant_remove_model(app: AppHandle, id: String) -> Result<AssistantStatus, String> {
    let spec = models::find(&id).ok_or("Modelo desconhecido.")?;
    tauri::async_runtime::spawn_blocking(move || {
        host::send_if_running(&Command::Unload);
        session::set_voice_model_state("unloaded", None);
        models::remove(spec)?;
        let _ = reconfigure();
        let _ = app.emit(tools::pulse::CONFIG_CHANGED_EVENT, ());
        Ok(status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalog {
    pub models: Vec<openrouter_models::ModelInfo>,
    pub suggestions: Vec<openrouter_models::ModelInfo>,
}

#[tauri::command]
pub async fn assistant_list_models() -> Result<ModelCatalog, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let models = openrouter_models::fetch_models()?;
        let now = chrono::Utc::now().timestamp();
        Ok(ModelCatalog {
            suggestions: openrouter_models::suggestions(&models, now, 5),
            models,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn assistant_usage_summary() -> Result<usage_db::UsageSummary, String> {
    tauri::async_runtime::spawn_blocking(usage_db::summary)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn assistant_detect_vaults() -> Result<Vec<vault::detect::DetectedVault>, String> {
    tauri::async_runtime::spawn_blocking(vault::detect::detect)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn assistant_vault_reindex() -> Result<vault::index::IndexReport, String> {
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::spawn_blocking(|| {
        let embed: &dyn Fn(Vec<String>) -> Result<Vec<Vec<f32>>, String> = &embed_texts;
        vault::sync(embeddings_available().then_some(embed))
    })
    .await
    .map_err(|e| e.to_string())?;
    crate::debug::record_result(
        "assistant_vault_index",
        started.elapsed().as_millis(),
        &result,
        "Indexação do vault falhou",
    );
    result
}

#[tauri::command]
pub async fn assistant_vault_open_note(app: AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let abs = tauri::async_runtime::spawn_blocking(move || vault::absolute(&path))
        .await
        .map_err(|e| e.to_string())??;
    let raw = abs.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let encoded: String = raw
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    app.opener()
        .open_url(format!("obsidian://open?path={encoded}"), None::<&str>)
        .map_err(|e| format!("Não foi possível abrir no Obsidian: {e}"))
}

#[tauri::command]
pub async fn assistant_set_brave_key(key: String) -> Result<(), String> {
    let key = key.trim().to_owned();
    if key.len() < 16 || key.contains(char::is_whitespace) {
        return Err("Chave da Brave Search inválida.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        keyring::Entry::new(tools::web::BRAVE_SERVICE, tools::web::BRAVE_ACCOUNT)
            .and_then(|e| e.set_password(&key))
            .map_err(|_| "Não foi possível salvar a chave no cofre do sistema.".to_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn assistant_clear_brave_key() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        match keyring::Entry::new(tools::web::BRAVE_SERVICE, tools::web::BRAVE_ACCOUNT)
            .and_then(|e| e.delete_credential())
        {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Não foi possível remover a chave.".to_owned()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn assistant_overlay_resize(width: f64, height: f64, pill: Option<bool>, center: Option<bool>) {
    if width.is_finite() && height.is_finite() {
        overlay::set_pill(pill.unwrap_or(false));
        overlay::set_anchor(if center.unwrap_or(false) {
            overlay::Anchor::BottomCenter
        } else {
            overlay::Anchor::BottomRight
        });
        session::resize_overlay(width, height);
    }
}

#[tauri::command]
pub fn assistant_overlay_dismiss() {
    session::dismiss();
}

#[tauri::command]
pub fn assistant_overlay_set_keyboard(app: AppHandle, enabled: bool) {
    overlay::set_keyboard(&app, enabled);
}

/// Botão flutuante do app: mesmo efeito do atalho global (ouvir, cancelar
/// ou interromper a fala).
#[tauri::command]
pub async fn assistant_toggle_listening() -> Result<(), String> {
    if !is_enabled() {
        return Err("Ative o Pulse Assistente primeiro.".into());
    }
    tauri::async_runtime::spawn_blocking(session::on_hotkey)
        .await
        .map_err(|e| e.to_string())
}

/// Treino do nome: grava uma fala curta e devolve o que o modelo entendeu.
#[tauri::command]
pub async fn assistant_calibrate_wake() -> Result<session::WakeTake, String> {
    if !is_enabled() {
        return Err("Ative o Pulse Assistente primeiro.".into());
    }
    tauri::async_runtime::spawn_blocking(session::calibrate_wake_take)
        .await
        .map_err(|e| e.to_string())?
}

/// Cancela a gravação do treino do nome (botão ou tela fechada).
#[tauri::command]
pub fn assistant_calibrate_cancel() {
    session::cancel_calibration();
}

/// Histórico completo das trocas desta execução (só em memória).
#[tauri::command]
pub fn assistant_history() -> Vec<session::LogEntry> {
    session::history()
}

/// Apaga o histórico desta execução.
#[tauri::command]
pub fn assistant_clear_history() {
    session::clear_history();
}

/// Um arquivo da memória como o Hub mostra: itens, uso e teto.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFileView {
    pub items: Vec<memory::MemoryItem>,
    pub used: usize,
    pub limit: usize,
    pub path: String,
}

/// Alma e memória, última curadoria e quantas trocas desta execução ainda
/// não passaram por ela.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryView {
    pub soul: MemoryFileView,
    pub memory: MemoryFileView,
    pub last_curation_ms: Option<i64>,
    pub pending_conversations: usize,
    pub curating: bool,
}

fn memory_view() -> MemoryView {
    let store = memory::load();
    let file = |kind: memory::Kind| MemoryFileView {
        items: store.items(kind).clone(),
        used: store.used(kind),
        limit: kind.limit(),
        path: memory::file_path(kind).to_string_lossy().into_owned(),
    };
    MemoryView {
        soul: file(memory::Kind::Soul),
        memory: file(memory::Kind::Memory),
        last_curation_ms: store.last_curation_ms,
        pending_conversations: session::pending_curation(),
        curating: session::curating(),
    }
}

fn memory_kind(kind: &str) -> Result<memory::Kind, String> {
    memory::Kind::parse(kind).ok_or_else(|| "Arquivo de memória desconhecido.".to_owned())
}

#[tauri::command]
pub fn assistant_memory_get() -> MemoryView {
    memory_view()
}

#[tauri::command]
pub fn assistant_memory_add(kind: String, text: String) -> Result<MemoryView, String> {
    memory::add(memory_kind(&kind)?, &text, memory::SOURCE_MANUAL)?;
    Ok(memory_view())
}

#[tauri::command]
pub fn assistant_memory_update(id: String, text: String) -> Result<MemoryView, String> {
    memory::update(&id, &text)?;
    Ok(memory_view())
}

#[tauri::command]
pub fn assistant_memory_delete(id: String) -> Result<MemoryView, String> {
    memory::delete(&id)?;
    Ok(memory_view())
}

/// Apaga um arquivo (`alma`/`memoria`) ou os dois (`kind` ausente).
#[tauri::command]
pub fn assistant_memory_clear(kind: Option<String>) -> Result<MemoryView, String> {
    let kind = kind.as_deref().map(memory_kind).transpose()?;
    memory::clear(kind)?;
    Ok(memory_view())
}

/// Botão "Aprender com as conversas": roda a curadoria agora.
#[tauri::command]
pub async fn assistant_memory_curate() -> Result<memory::CurationReport, String> {
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::spawn_blocking(session::curate_memory)
        .await
        .map_err(|e| e.to_string())?;
    match &result {
        Ok(_) => crate::debug::record(
            "assistant_memory_curate",
            started.elapsed().as_millis(),
            Ok(()),
        ),
        Err(e) => crate::debug::record_failure(
            "assistant_memory_curate",
            started.elapsed().as_millis(),
            crate::debug::Failure::new("Curadoria da memória falhou")
                .stage("manual")
                .detail(e.clone()),
        ),
    }
    result
}

/// Esquece a conversa em andamento (botão "Nova conversa").
#[tauri::command]
pub fn assistant_new_conversation() {
    session::new_conversation();
}

#[tauri::command]
pub fn assistant_overlay_state() -> session::OverlayState {
    session::current_state()
}

#[tauri::command]
pub async fn assistant_ask_text(text: String) -> Result<(), String> {
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err("Digite uma pergunta.".into());
    }
    if !is_enabled() {
        return Err("Ative o Pulse Assistente primeiro.".into());
    }
    session::ask_text(text.chars().take(2_000).collect());
    Ok(())
}

#[tauri::command]
pub async fn assistant_test_voice() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        if !voice_ready() {
            return Err("Baixe uma voz local primeiro.".to_owned());
        }
        host::send(&Command::Speak {
            id: host::next_id(),
            text: "Olá! Eu sou o Pulse. Minha voz roda direto no seu computador.".into(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn wake_word_active() -> bool {
    is_enabled() && config::load().wake_word && listening_ready()
}

/// Libera memória dos modelos locais de voz e embeddings.
/// Sem escuta contínua ("Pulse"), encerra o processo `pulse-assistant-host`
/// para devolver 100% da RAM ao SO (sobe de novo automaticamente sob demanda).
/// Com escuta contínua ativa, descarrega ASR/TTS/embeddings e mantém só o VAD.
pub fn release_memory() -> bool {
    let was_running = host::is_running();
    if wake_word_active() {
        host::send_if_running(&Command::Unload);
    } else if was_running {
        host::stop();
    }
    session::set_voice_model_state("unloaded", None);
    vault::release_idle();
    crate::self_memory::trim_working_set();
    crate::self_memory::invalidate_cache();
    was_running
}

#[tauri::command]
pub async fn assistant_unload_memory() -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(release_memory)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Comandos Tauri — Ditado (Speech-to-Text)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn dictation_get_state() -> dictation::DictationState {
    dictation::current_state()
}

#[tauri::command]
pub async fn dictation_paste_support() -> Result<dictation::PasteSupport, String> {
    tauri::async_runtime::spawn_blocking(dictation::paste_support)
        .await
        .map_err(|e| format!("Falha ao verificar a colagem automática: {e}"))
}

#[tauri::command]
pub async fn dictation_toggle(app: AppHandle) -> Result<dictation::DictationState, String> {
    tauri::async_runtime::spawn_blocking(move || dictation::toggle(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn dictation_cancel() {
    dictation::cancel();
}

#[tauri::command]
pub async fn dictation_list_history(
    limit: Option<usize>,
) -> Result<Vec<dictation::DictationEntry>, String> {
    let n = limit.unwrap_or(50);
    tauri::async_runtime::spawn_blocking(move || dictation::list_history(n))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn dictation_delete_entry(id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dictation::delete_entry(id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn dictation_clear_history() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(dictation::clear_history)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn dictation_reprocess_entry(id: i64) -> Result<dictation::DictationEntry, String> {
    tauri::async_runtime::spawn_blocking(move || dictation::reprocess_entry(id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn dictation_open_audio(id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dictation::open_audio(id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn dictation_open_folder(id: Option<i64>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dictation::open_folder(id))
        .await
        .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Comandos Tauri — Palavras aprendidas do ditado
// ---------------------------------------------------------------------------

/// Lê os ditados não lidos e aprende as palavras que o modelo de voz errou.
#[tauri::command]
pub async fn vocabulary_learn(app: AppHandle) -> Result<vocabulary::learn::LearnReport, String> {
    tauri::async_runtime::spawn_blocking(move || vocabulary::learn::learn(app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn vocabulary_status() -> vocabulary::learn::LearnStatus {
    tauri::async_runtime::spawn_blocking(vocabulary::learn::status)
        .await
        .unwrap_or(vocabulary::learn::LearnStatus {
            running: false,
            progress: None,
            last: None,
            pending: 0,
            pending_meetings: 0,
        })
}

#[tauri::command]
pub fn vocabulary_cancel() {
    vocabulary::learn::cancel();
}

#[tauri::command]
pub fn vocabulary_get() -> vocabulary::store::LearnedVocabulary {
    vocabulary::store::load()
}

#[tauri::command]
pub fn vocabulary_remove_word(
    model_id: String,
    word: String,
) -> Result<vocabulary::store::LearnedVocabulary, String> {
    vocabulary::store::update(|v| {
        if let Some(model) = v.models.get_mut(&model_id) {
            model.words.retain(|w| w.word != word);
        }
    })
}

/// Corrige a grafia de uma palavra aprendida, mantendo o contador.
#[tauri::command]
pub fn vocabulary_rename_word(
    model_id: String,
    word: String,
    new_word: String,
) -> Result<vocabulary::store::LearnedVocabulary, String> {
    vocabulary::store::update(|v| {
        if let Some(model) = v.models.get_mut(&model_id) {
            vocabulary::store::rename_word(model, &word, &new_word);
        }
    })
}

/// Nomeia um termo que a IA não soube corrigir: vira palavra aprendida.
#[tauri::command]
pub fn vocabulary_resolve_suspect(
    model_id: String,
    heard_as: String,
    word: String,
) -> Result<vocabulary::store::LearnedVocabulary, String> {
    vocabulary::store::update(|v| {
        if let Some(model) = v.models.get_mut(&model_id) {
            vocabulary::store::resolve_suspect(
                model,
                &heard_as,
                &word,
                vocabulary::store::now(),
                vocabulary::learn::MAX_WORDS_PER_MODEL,
            );
        }
    })
}

/// Esconde um suspeito de vez: ele não volta a ser sugerido.
#[tauri::command]
pub fn vocabulary_dismiss_suspect(
    model_id: String,
    heard_as: String,
) -> Result<vocabulary::store::LearnedVocabulary, String> {
    vocabulary::store::update(|v| {
        if let Some(model) = v.models.get_mut(&model_id) {
            vocabulary::store::dismiss_suspect(model, &heard_as);
        }
    })
}

#[tauri::command]
pub fn vocabulary_clear(model_id: String) -> Result<vocabulary::store::LearnedVocabulary, String> {
    vocabulary::store::update(|v| {
        v.models.remove(&model_id);
    })
}

/// `None` volta ao modelo instalado mais preciso.
#[tauri::command]
pub fn vocabulary_set_reference(
    model_id: Option<String>,
) -> Result<vocabulary::store::LearnedVocabulary, String> {
    vocabulary::store::update(|v| v.reference_model = model_id.filter(|m| !m.is_empty()))
}

// ---------------------------------------------------------------------------
// Comandos Tauri — Gerenciamento de Reuniões
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn meeting_get_status() -> meeting::MeetingStatus {
    meeting::status()
}

#[tauri::command]
pub async fn meeting_start(app: AppHandle) -> Result<meeting::MeetingStatus, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::start_meeting(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_convert_from_dictation(
    app: AppHandle,
) -> Result<meeting::MeetingStatus, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::convert_from_dictation(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn meeting_show_stop_menu(open: bool) {
    meeting::show_stop_menu(open);
}

#[tauri::command]
pub fn meeting_dismiss_overlay() {
    meeting::dismiss_overlay();
}

#[tauri::command]
pub async fn meeting_get_participants(name: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::get_participants(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_read_summary(name: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::read_summary(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_stop(
    action: meeting::StopAction,
    participants: Option<String>,
) -> Result<meeting::MeetingStatus, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::stop_meeting(action, participants))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn meeting_dismiss_invite() {
    meeting::dismiss_invite();
}

#[tauri::command]
pub async fn meeting_list() -> Result<Vec<meeting::history::MeetingInfo>, String> {
    tauri::async_runtime::spawn_blocking(meeting::list_meetings)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn meeting_finalize(name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || meeting::finalize_meeting(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_summarize(name: String, participants: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || meeting::summarize_meeting(&name, participants))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_get_transcript(name: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::history::read_best_transcript(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_read_file(name: String, file: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || meeting::history::read_meeting_file(&name, &file))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_open_file(name: String, file: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = meeting::history::resolve_meeting_dir(&name)?;
        if file.contains("..") || file.contains('/') || file.contains('\\') {
            return Err("Nome de arquivo inválido.".into());
        }
        meeting::history::open_path_in_os(&dir.join(file))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_open_folder(name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = meeting::history::resolve_meeting_dir(&name)?;
        meeting::history::open_path_in_os(&dir)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_open_root_folder() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        let root = meeting::history::meetings_root();
        let _ = std::fs::create_dir_all(&root);
        meeting::history::open_path_in_os(&root)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_delete_ai_files(name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || meeting::history::delete_ai_files(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn meeting_delete(name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || meeting::history::delete_meeting(&name))
        .await
        .map_err(|e| e.to_string())?
}

/// Encerramento do app.
pub fn shutdown() {
    hotkey::unregister();
    hotkey::unregister_in(hotkey::Slot::Dictation);
    hotkey::unregister_in(hotkey::Slot::Meeting);
    dictation::cancel();
    host::stop();
}
