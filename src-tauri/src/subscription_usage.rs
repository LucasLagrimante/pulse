//! Fast, local-first subscription quota collection.
//!
//! The UI never starts a terminal. A command returns a local snapshot immediately and a single
//! background worker refreshes official HTTP sources. Tokens stay in the OS credential store (or
//! the provider's own credential file) and are never serialized into the report.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone};
use regex::Regex;
use reqwest::{blocking::Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    env,
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CACHE_TTL: Duration = Duration::from_secs(60);
const HTTP_TIMEOUT: Duration = Duration::from_secs(4);
const WSL_CLI_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_DEPTH: usize = 3;
const MAX_FILES_TOTAL: usize = 2500;
const MAX_SCAN_DURATION: Duration = Duration::from_millis(1500);
const FILES_TO_INSPECT: usize = 24;
const OPENROUTER_SERVICE: &str = "Pulse";
const OPENROUTER_ACCOUNT: &str = "openrouter-api-key";
const OPENCODE_GO_SERVICE: &str = "Pulse";
const OPENCODE_GO_ACCOUNT: &str = "opencode-go-api-key";
const PROVIDER_IDS: [&str; 5] = [
    "claude",
    "codex",
    "antigravity",
    "openrouter",
    "opencode-go",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub id: String,
    pub label: String,
    pub used_percent: Option<f64>,
    pub remaining_percent: Option<f64>,
    pub window_minutes: Option<u64>,
    pub resets_at_unix_seconds: Option<i64>,
    pub reset_description: Option<String>,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    pub id: String,
    pub provider: String,
    pub subtitle: String,
    pub plan: Option<String>,
    pub environment: Option<String>,
    pub status: String,
    pub windows: Vec<QuotaWindow>,
    pub credits_remaining: Option<f64>,
    pub credits_total: Option<f64>,
    pub credits_used: Option<f64>,
    pub reset_credits_available: Option<u64>,
    pub sampled_at_unix_ms: Option<i64>,
    pub source: String,
    pub unavailable_reason: Option<String>,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionUsageReport {
    pub providers: Vec<ProviderUsage>,
    pub sampled_at_unix_ms: i64,
    pub duration_ms: u64,
    pub privacy_note: String,
    pub scan_status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionSettings {
    pub openrouter_configured: bool,
    pub openrouter_masked: Option<String>,
    pub opencode_go_configured: bool,
    pub opencode_go_masked: Option<String>,
    pub disabled_providers: Vec<String>,
    pub provider_order: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SubscriptionPreferences {
    #[serde(default)]
    disabled_providers: Vec<String>,
    #[serde(default)]
    provider_order: Vec<String>,
}

#[derive(Debug, Clone)]
struct CachedReport {
    stored_at: Instant,
    report: SubscriptionUsageReport,
}

#[derive(Debug)]
struct Candidate {
    path: PathBuf,
    modified: SystemTime,
}

#[derive(Debug, Clone)]
struct OAuthCredential {
    access_token: String,
    refresh_token: Option<String>,
    plan: Option<String>,
    expires_at_unix_ms: Option<i64>,
}

static CACHE: OnceLock<Mutex<Option<CachedReport>>> = OnceLock::new();
static SCAN_RUNNING: AtomicBool = AtomicBool::new(false);

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn unavailable_provider(
    id: &str,
    provider: &str,
    subtitle: &str,
    source: &str,
    reason: impl Into<String>,
) -> ProviderUsage {
    ProviderUsage {
        id: id.into(),
        provider: provider.into(),
        subtitle: subtitle.into(),
        plan: None,
        environment: None,
        status: "unavailable".into(),
        windows: Vec::new(),
        credits_remaining: None,
        credits_total: None,
        credits_used: None,
        reset_credits_available: None,
        sampled_at_unix_ms: None,
        source: source.into(),
        unavailable_reason: Some(reason.into()),
        disabled: false,
    }
}

fn pick<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| value.get(*key))
}

fn number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(|value| value.as_f64().or_else(|| value.as_str()?.parse().ok()))
        .filter(|value| value.is_finite())
}

fn percent(value: Option<&Value>) -> Option<f64> {
    number(value).map(|value| value.clamp(0.0, 100.0))
}

fn parse_reset(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(raw) = number(Some(value)) {
        return Some(if raw.abs() > 10_000_000_000.0 {
            (raw / 1000.0) as i64
        } else {
            raw as i64
        });
    }
    value.as_str().and_then(|text| {
        DateTime::parse_from_rfc3339(text.trim())
            .ok()
            .map(|date| date.timestamp())
    })
}

fn parse_expiry_ms(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(raw) = number(Some(value)) {
        return Some(if raw.abs() > 10_000_000_000.0 {
            raw as i64
        } else {
            (raw * 1000.0) as i64
        });
    }
    value
        .as_str()
        .and_then(|text| DateTime::parse_from_rfc3339(text.trim()).ok())
        .map(|date| date.timestamp_millis())
}

fn credential_expired(expires_at_unix_ms: Option<i64>) -> bool {
    expires_at_unix_ms.is_some_and(|expires_at| expires_at <= now_unix_ms() + 30_000)
}

fn reset_from_window(value: &Value) -> Option<i64> {
    if let Some(absolute) = pick(value, &["resets_at", "resetsAt", "reset_at", "resetAt"])
        .and_then(|reset| parse_reset(Some(reset)))
    {
        return Some(absolute);
    }
    let relative = number(pick(
        value,
        &[
            "reset_after_seconds",
            "resetAfterSeconds",
            "resets_in_seconds",
            "resetsInSeconds",
        ],
    ))?;
    Some(now_unix_ms() / 1000 + relative.max(0.0) as i64)
}

fn window_minutes_from(value: &Value) -> Option<u64> {
    number(pick(
        value,
        &[
            "window_minutes",
            "windowMinutes",
            "window_duration_mins",
            "windowDurationMins",
        ],
    ))
    .map(|minutes| minutes.max(0.0).round() as u64)
    .filter(|minutes| *minutes > 0)
    .or_else(|| {
        number(pick(
            value,
            &[
                "limit_window_seconds",
                "limitWindowSeconds",
                "window_seconds",
                "windowSeconds",
            ],
        ))
        .map(|seconds| (seconds.max(0.0) / 60.0).round() as u64)
        .filter(|minutes| *minutes > 0)
    })
}

fn quota_from_used(id: &str, label: &str, value: Option<&Value>) -> Option<QuotaWindow> {
    let value = value?;
    let used_percent = percent(pick(value, &["used_percent", "usedPercent"]))?;
    let resets_at = reset_from_window(value);
    let expired = resets_at.is_some_and(|reset| reset * 1000 <= now_unix_ms());
    let (used, remaining, desc) = if expired {
        (Some(0.0), Some(100.0), Some("Ciclo renovado".into()))
    } else {
        (
            Some(used_percent),
            Some((100.0 - used_percent).clamp(0.0, 100.0)),
            None,
        )
    };
    Some(QuotaWindow {
        id: id.into(),
        label: label.into(),
        used_percent: used,
        remaining_percent: remaining,
        window_minutes: window_minutes_from(value),
        resets_at_unix_seconds: resets_at,
        reset_description: desc,
        unavailable_reason: None,
    })
}

fn quota_from_remaining(id: &str, label: &str, remaining: f64, reset: Option<i64>) -> QuotaWindow {
    let remaining = remaining.clamp(0.0, 100.0);
    QuotaWindow {
        id: id.into(),
        label: label.into(),
        used_percent: Some(100.0 - remaining),
        remaining_percent: Some(remaining),
        window_minutes: None,
        resets_at_unix_seconds: reset,
        reset_description: None,
        unavailable_reason: None,
    }
}

fn credits(value: Option<&Value>) -> Option<f64> {
    let value = value?.as_object()?;
    if value
        .get("has_credits")
        .or_else(|| value.get("hasCredits"))
        .and_then(Value::as_bool)
        == Some(false)
    {
        return Some(0.0);
    }
    number(value.get("balance")).filter(|balance| *balance >= 0.0)
}

mod paths;
use self::paths::*;

mod codex;
use self::codex::*;

mod providers;
pub(crate) use self::providers::openrouter_key;
use self::providers::*;

fn placeholder_report(status: &str) -> SubscriptionUsageReport {
    SubscriptionUsageReport {
        providers: vec![
            unavailable_provider(
                "claude",
                "Claude Code",
                "Assinatura Anthropic",
                "Leitura local",
                "Aguardando leitura oficial.",
            ),
            unavailable_provider(
                "codex",
                "Codex",
                "ChatGPT",
                "Leitura local",
                "Aguardando leitura oficial.",
            ),
            unavailable_provider(
                "antigravity",
                "Antigravity",
                "Google AI Pro",
                "Leitura local",
                "Aguardando leitura oficial.",
            ),
            unavailable_provider(
                "openrouter",
                "OpenRouter",
                "Saldo em Dólares (USD)",
                "Leitura local",
                "Aguardando leitura oficial.",
            ),
            unavailable_provider(
                "opencode-go",
                "OpenCode Go",
                "Assinatura de modelos Open (USD)",
                "Leitura local",
                "Aguardando leitura oficial.",
            ),
        ],
        sampled_at_unix_ms: now_unix_ms(),
        duration_ms: 0,
        privacy_note: "Consultas locais e oficiais; credenciais nunca são retornadas à interface."
            .into(),
        scan_status: status.into(),
    }
}

static APP_HANDLE: OnceLock<tauri::AppHandle> = OnceLock::new();

pub fn init(handle: tauri::AppHandle) {
    let _ = APP_HANDLE.set(handle);
}

fn cache_file() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("subscription-cache.json")
}

fn load_persisted_cache() -> Option<SubscriptionUsageReport> {
    let content = fs::read_to_string(cache_file()).ok()?;
    serde_json::from_str(&content).ok()
}

fn save_persisted_cache(report: &SubscriptionUsageReport) {
    let file = cache_file();
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(content) = serde_json::to_string_pretty(report) {
        let _ = fs::write(file, content);
    }
}

fn notify_subscription_updated(report: &SubscriptionUsageReport) {
    if let Some(app) = APP_HANDLE.get() {
        use tauri::Emitter;
        let _ = app.emit("pulse://subscription-usage-updated", report);
        // Tooltip nativo do ícone acompanha cada leitura nova de cota.
        crate::tray::refresh_quota_tooltip(app, &report.providers);
    }
}

/// Última leitura conhecida (memória ou disco) sem disparar varredura:
/// usado pelo tooltip da bandeja, que não pode acordar subprocessos.
pub fn cached_providers_snapshot() -> Vec<ProviderUsage> {
    let in_memory = CACHE
        .get()
        .and_then(|cache| cache.lock().ok())
        .and_then(|guard| guard.as_ref().map(|cached| cached.report.providers.clone()));
    in_memory
        .or_else(|| load_persisted_cache().map(|report| report.providers))
        .unwrap_or_default()
}

/// Instante (ms Unix) da última leitura conhecida, para a interface declarar a
/// idade do dado. `None` sem leitura.
pub fn cached_sampled_at_unix_ms() -> Option<i64> {
    let in_memory = CACHE
        .get()
        .and_then(|cache| cache.lock().ok())
        .and_then(|guard| {
            guard
                .as_ref()
                .map(|cached| cached.report.sampled_at_unix_ms)
        });
    in_memory.or_else(|| load_persisted_cache().map(|report| report.sampled_at_unix_ms))
}

fn preferences_file() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("subscription-preferences.json")
}

fn load_preferences() -> SubscriptionPreferences {
    fs::read_to_string(preferences_file())
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default()
}

fn save_preferences(preferences: &SubscriptionPreferences) -> Result<(), String> {
    let file = preferences_file();
    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    }
    let content = serde_json::to_string_pretty(preferences).map_err(|error| error.to_string())?;
    fs::write(file, content).map_err(|error| error.to_string())
}

fn disabled_provider_ids() -> Vec<String> {
    load_preferences()
        .disabled_providers
        .into_iter()
        .filter(|id| PROVIDER_IDS.contains(&id.as_str()))
        .collect()
}

fn apply_disabled_flags(providers: &mut [ProviderUsage], disabled: &[String]) {
    for provider in providers.iter_mut() {
        provider.disabled = disabled.iter().any(|id| id == &provider.id);
    }
}

fn provider_order() -> Vec<String> {
    let mut seen = Vec::new();
    for id in load_preferences().provider_order {
        if PROVIDER_IDS.contains(&id.as_str()) && !seen.contains(&id) {
            seen.push(id);
        }
    }
    seen
}

// Ordena pela preferência do usuário (dois sorts estáveis) e empurra os
// desativados para o final, tanto na tela de cotas quanto no tray.
fn apply_provider_order(providers: &mut [ProviderUsage], order: &[String]) {
    providers.sort_by_key(|provider| {
        order
            .iter()
            .position(|id| id == &provider.id)
            .unwrap_or(usize::MAX)
    });
    providers.sort_by_key(|provider| provider.disabled);
}

// Aplica a ordem salva ao cache em memória e ao disco para o tray refletir
// imediatamente, sem esperar a próxima varredura completa.
fn apply_order_to_cache(order: &[String]) {
    let report = {
        let cache = CACHE.get_or_init(|| Mutex::new(None));
        let Ok(mut guard) = cache.lock() else {
            return;
        };
        let Some(cached) = guard.as_mut() else {
            return;
        };
        apply_provider_order(&mut cached.report.providers, order);
        cached.report.clone()
    };
    save_persisted_cache(&report);
    notify_subscription_updated(&report);
}

// Atualiza imediatamente o cache em memória e o disco para que o tray reflita o
// estado sem esperar a próxima varredura completa.
fn refresh_disabled_flag(provider_id: &str, disabled: bool) {
    let order = provider_order();
    let report = {
        let cache = CACHE.get_or_init(|| Mutex::new(None));
        let Ok(mut guard) = cache.lock() else {
            return;
        };
        let Some(cached) = guard.as_mut() else {
            return;
        };
        if let Some(provider) = cached
            .report
            .providers
            .iter_mut()
            .find(|provider| provider.id == provider_id)
        {
            provider.disabled = disabled;
        } else {
            return;
        }
        apply_provider_order(&mut cached.report.providers, &order);
        cached.report.clone()
    };
    save_persisted_cache(&report);
    notify_subscription_updated(&report);
}

fn start_background_scan() {
    if SCAN_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    thread::spawn(|| {
        let started = Instant::now();
        // Preserva o cache anterior da memória ou do disco para não zerar os dados da interface
        let cached_providers = {
            let cache = CACHE.get_or_init(|| Mutex::new(None));
            if let Ok(guard) = cache.lock() {
                guard.as_ref().map(|c| c.report.providers.clone())
            } else {
                None
            }
        }
        .or_else(|| load_persisted_cache().map(|r| r.providers));

        let mut providers =
            cached_providers.unwrap_or_else(|| placeholder_report("running").providers);

        // Garante a presença de todos os provedores canônicos
        for required_id in PROVIDER_IDS {
            if !providers.iter().any(|p| p.id == required_id) {
                providers.push(unavailable_for_id(required_id));
            }
        }

        let disabled = disabled_provider_ids();
        apply_disabled_flags(&mut providers, &disabled);
        apply_provider_order(&mut providers, &provider_order());

        let (sender, receiver) = mpsc::channel();
        for (id, query) in [
            ("claude", query_claude as fn() -> ProviderUsage),
            ("codex", query_codex as fn() -> ProviderUsage),
            ("antigravity", query_antigravity as fn() -> ProviderUsage),
            ("openrouter", query_openrouter as fn() -> ProviderUsage),
            ("opencode-go", query_opencode_go as fn() -> ProviderUsage),
        ] {
            // Provedores desativados mantêm a última leitura sem disparar novas consultas.
            if disabled.iter().any(|disabled_id| disabled_id == id) {
                continue;
            }
            let sender = sender.clone();
            thread::spawn(move || {
                // Keep recursive log inspection off the runtime executor while still using
                // Tauri's bounded blocking pool for filesystem work.
                let provider_started = Instant::now();
                let provider =
                    tauri::async_runtime::block_on(tauri::async_runtime::spawn_blocking(query))
                        .unwrap_or_else(|_| unavailable_for_id(id));
                let operation = format!("subscription_usage_{id}");
                let available = provider.status == "available";
                let message = provider
                    .unavailable_reason
                    .as_deref()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Cota confirmada · {}", provider.source));
                crate::debug::record_message(
                    &operation,
                    provider_started.elapsed().as_millis(),
                    if available { "ok" } else { "error" },
                    &message,
                );
                let _ = sender.send((id, provider));
            });
        }
        drop(sender);
        for (id, provider) in receiver {
            if let Some(slot) = providers.iter_mut().find(|candidate| candidate.id == id) {
                *slot = provider;
            } else {
                providers.push(provider);
            }
            let report = SubscriptionUsageReport {
                providers: providers.clone(),
                sampled_at_unix_ms: now_unix_ms(),
                duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                privacy_note:
                    "Consultas locais e oficiais; credenciais nunca são retornadas à interface."
                        .into(),
                scan_status: "running".into(),
            };
            if let Ok(mut guard) = CACHE.get_or_init(|| Mutex::new(None)).lock() {
                *guard = Some(CachedReport {
                    stored_at: Instant::now(),
                    report: report.clone(),
                });
            }
            notify_subscription_updated(&report);
        }
        let report = SubscriptionUsageReport {
            providers,
            sampled_at_unix_ms: now_unix_ms(),
            duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            privacy_note:
                "Consultas locais e oficiais; credenciais nunca são retornadas à interface.".into(),
            scan_status: "ready".into(),
        };
        if let Ok(mut guard) = CACHE.get_or_init(|| Mutex::new(None)).lock() {
            *guard = Some(CachedReport {
                stored_at: Instant::now(),
                report: report.clone(),
            });
        }
        save_persisted_cache(&report);
        // Ponto único de gravação do histórico: cobre o app, o painel rápido
        // e o tray, que passam pelo mesmo ciclo de atualização de cotas.
        crate::quota_history::record_report(&report.providers);
        SCAN_RUNNING.store(false, Ordering::Release);
        notify_subscription_updated(&report);
    });
}

fn unavailable_for_id(id: &str) -> ProviderUsage {
    match id {
        "claude" => unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            "Leitura oficial",
            "Consulta falhou.",
        ),
        "codex" => unavailable_provider(
            "codex",
            "Codex",
            "ChatGPT",
            "Leitura oficial",
            "Consulta falhou.",
        ),
        "antigravity" => unavailable_provider(
            "antigravity",
            "Antigravity",
            "Google AI Pro",
            "Leitura oficial",
            "Consulta falhou.",
        ),
        "openrouter" => unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            "Leitura oficial",
            "Consulta falhou.",
        ),
        _ => unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            "Leitura oficial",
            "Consulta falhou.",
        ),
    }
}

fn get_subscription_usage_sync(force_refresh: bool) -> SubscriptionUsageReport {
    let cache = CACHE.get_or_init(|| {
        let initial = load_persisted_cache().map(|report| CachedReport {
            stored_at: Instant::now() - CACHE_TTL,
            report,
        });
        Mutex::new(initial)
    });
    if !force_refresh {
        if let Ok(guard) = cache.lock() {
            if let Some(cached) = guard
                .as_ref()
                .filter(|cached| cached.stored_at.elapsed() < CACHE_TTL)
            {
                return cached.report.clone();
            }
        }
    }
    let report = if let Ok(guard) = cache.lock() {
        guard.as_ref().map(|cached| cached.report.clone())
    } else {
        None
    };
    start_background_scan();
    let mut snapshot = report.unwrap_or_else(|| placeholder_report("running"));
    if SCAN_RUNNING.load(Ordering::Acquire) {
        snapshot.scan_status = "running".into();
    }
    snapshot
}

#[tauri::command]
pub async fn get_subscription_usage(force_refresh: Option<bool>) -> SubscriptionUsageReport {
    let started = Instant::now();
    let report = tauri::async_runtime::spawn_blocking(move || {
        get_subscription_usage_sync(force_refresh.unwrap_or(false))
    })
    .await
    .unwrap_or_else(|_| placeholder_report("error"));
    let available = report
        .providers
        .iter()
        .filter(|provider| provider.status == "available")
        .count();
    crate::debug::record(
        "subscription_usage",
        started.elapsed().as_millis(),
        if available > 0 {
            Ok(())
        } else {
            Err("Nenhum provedor expôs cotas")
        },
    );
    report
}

fn mask_key(key: &str) -> String {
    let tail = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    format!("••••••••{tail}")
}
#[tauri::command]
pub async fn get_subscription_settings() -> SubscriptionSettings {
    tauri::async_runtime::spawn_blocking(get_subscription_settings_sync)
        .await
        .unwrap_or_else(|_| current_settings())
}

fn current_settings() -> SubscriptionSettings {
    let openrouter = openrouter_key();
    let opencode_go = opencode_go_key();
    SubscriptionSettings {
        openrouter_configured: openrouter.is_some(),
        openrouter_masked: openrouter.as_deref().map(mask_key),
        opencode_go_configured: opencode_go.is_some(),
        opencode_go_masked: opencode_go.as_deref().map(mask_key),
        disabled_providers: disabled_provider_ids(),
        provider_order: provider_order(),
    }
}

fn get_subscription_settings_sync() -> SubscriptionSettings {
    current_settings()
}

fn invalidate_cache_and_rescan() {
    if let Ok(mut guard) = CACHE.get_or_init(|| Mutex::new(None)).lock() {
        if let Some(cached) = guard.as_mut() {
            cached.stored_at = Instant::now() - CACHE_TTL;
        }
    }
    start_background_scan();
}

#[tauri::command]
pub async fn set_openrouter_api_key(api_key: String) -> Result<SubscriptionSettings, String> {
    tauri::async_runtime::spawn_blocking(move || set_openrouter_api_key_sync(&api_key))
        .await
        .map_err(|_| "Falha ao guardar a chave com segurança.".to_string())?
}

fn set_openrouter_api_key_sync(api_key: &str) -> Result<SubscriptionSettings, String> {
    let key = api_key.trim();
    if key.len() < 20 || !key.starts_with("sk-or-") || key.chars().any(char::is_whitespace) {
        return Err("Informe uma chave OpenRouter válida (sk-or-…).".into());
    }
    let entry = keyring::Entry::new(OPENROUTER_SERVICE, OPENROUTER_ACCOUNT)
        .map_err(|_| "O Credential Manager do Windows está indisponível.".to_string())?;
    entry
        .set_password(key)
        .map_err(|_| "Não foi possível guardar a chave no Credential Manager.".to_string())?;
    invalidate_cache_and_rescan();
    Ok(current_settings())
}

#[tauri::command]
pub async fn clear_openrouter_api_key() -> Result<SubscriptionSettings, String> {
    tauri::async_runtime::spawn_blocking(clear_openrouter_api_key_sync)
        .await
        .map_err(|_| "Falha ao remover a chave com segurança.".to_string())?
}

fn clear_openrouter_api_key_sync() -> Result<SubscriptionSettings, String> {
    let entry = keyring::Entry::new(OPENROUTER_SERVICE, OPENROUTER_ACCOUNT)
        .map_err(|_| "O Credential Manager do Windows está indisponível.".to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("Não foi possível remover a chave do Credential Manager.".into()),
    }
    invalidate_cache_and_rescan();
    Ok(current_settings())
}

#[tauri::command]
pub async fn set_opencode_go_api_key(api_key: String) -> Result<SubscriptionSettings, String> {
    tauri::async_runtime::spawn_blocking(move || set_opencode_go_api_key_sync(&api_key))
        .await
        .map_err(|_| "Falha ao guardar a chave com segurança.".to_string())?
}

pub(crate) fn is_valid_opencode_go_key(key: &str) -> bool {
    let trimmed = key.trim();
    if trimmed.len() < 16 || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("oc") || lower.starts_with("sk-")
}

fn set_opencode_go_api_key_sync(api_key: &str) -> Result<SubscriptionSettings, String> {
    let key = api_key.trim();
    if !is_valid_opencode_go_key(key) {
        return Err("Informe uma chave OpenCode Go válida (oc… ou sk-…).".into());
    }
    let entry = keyring::Entry::new(OPENCODE_GO_SERVICE, OPENCODE_GO_ACCOUNT)
        .map_err(|_| "O Credential Manager do Windows está indisponível.".to_string())?;
    entry
        .set_password(key)
        .map_err(|_| "Não foi possível guardar a chave no Credential Manager.".to_string())?;
    invalidate_cache_and_rescan();
    Ok(current_settings())
}

#[tauri::command]
pub async fn clear_opencode_go_api_key() -> Result<SubscriptionSettings, String> {
    tauri::async_runtime::spawn_blocking(clear_opencode_go_api_key_sync)
        .await
        .map_err(|_| "Falha ao remover a chave com segurança.".to_string())?
}

fn clear_opencode_go_api_key_sync() -> Result<SubscriptionSettings, String> {
    let entry = keyring::Entry::new(OPENCODE_GO_SERVICE, OPENCODE_GO_ACCOUNT)
        .map_err(|_| "O Credential Manager do Windows está indisponível.".to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("Não foi possível remover a chave do Credential Manager.".into()),
    }
    invalidate_cache_and_rescan();
    Ok(current_settings())
}

#[tauri::command]
pub async fn set_provider_enabled(
    provider_id: String,
    enabled: bool,
) -> Result<SubscriptionSettings, String> {
    tauri::async_runtime::spawn_blocking(move || set_provider_enabled_sync(&provider_id, enabled))
        .await
        .map_err(|_| "Falha ao atualizar o provedor.".to_string())?
}

fn set_provider_enabled_sync(
    provider_id: &str,
    enabled: bool,
) -> Result<SubscriptionSettings, String> {
    if !PROVIDER_IDS.contains(&provider_id) {
        return Err("Provedor de IA desconhecido.".into());
    }
    let mut preferences = load_preferences();
    preferences
        .disabled_providers
        .retain(|id| id != provider_id && PROVIDER_IDS.contains(&id.as_str()));
    if !enabled {
        preferences.disabled_providers.push(provider_id.to_owned());
        preferences.disabled_providers.dedup();
    }
    save_preferences(&preferences)?;
    refresh_disabled_flag(provider_id, !enabled);
    invalidate_cache_and_rescan();
    Ok(current_settings())
}

#[tauri::command]
pub async fn set_provider_order(order: Vec<String>) -> Result<SubscriptionSettings, String> {
    tauri::async_runtime::spawn_blocking(move || set_provider_order_sync(order))
        .await
        .map_err(|_| "Falha ao atualizar a ordem dos provedores.".to_string())?
}

fn set_provider_order_sync(order: Vec<String>) -> Result<SubscriptionSettings, String> {
    let mut sanitized = Vec::new();
    for id in order {
        if PROVIDER_IDS.contains(&id.as_str()) && !sanitized.contains(&id) {
            sanitized.push(id);
        }
    }
    let mut preferences = load_preferences();
    preferences.provider_order = sanitized;
    save_preferences(&preferences)?;
    let stored = provider_order();
    apply_order_to_cache(&stored);
    Ok(current_settings())
}

#[allow(dead_code)]
fn strip_terminal(raw: &str) -> String {
    let ansi = Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07]*(?:\x07|\x1b\\))")
        .expect("regex ANSI válida");
    ansi.replace_all(raw, "")
        .replace('\r', "\n")
        .chars()
        .filter(|character| *character == '\n' || *character == '\t' || !character.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        codex_from_rate_limits, is_valid_opencode_go_key, mask_key, now_unix_ms,
        parse_antigravity_cli_usage, parse_antigravity_credential, parse_claude_cli_usage,
        parse_claude_credential, parse_claude_oauth_windows, parse_cli_reset_at, quota_from_used,
        strip_terminal, CLAUDE_OAUTH_USAGE_URL,
    };
    use chrono::{DateTime, TimeZone};
    use serde_json::json;
    #[test]
    fn maps_codex_root_and_model_specific_limits() {
        let provider = codex_from_rate_limits(&json!({"rateLimits":{"planType":"plus","primary":{"usedPercent":18,"windowMinutes":300,"resetsAt":4_000_000_000_i64},"secondary":{"usedPercent":59,"windowMinutes":10080,"resetsAt":4_000_100_000_i64},"credits":{"hasCredits":false}},"rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":18}},"reserve":{"limitName":"GPT Reserve","primary":{"usedPercent":38,"resetsAt":4_000_200_000_i64}}}}), "teste").unwrap();
        assert_eq!(provider.plan.as_deref(), Some("plus"));
        assert_eq!(provider.windows.len(), 3);
        assert_eq!(provider.windows[0].remaining_percent, Some(82.0));
        assert_eq!(provider.credits_remaining, Some(0.0));
    }
    #[test]
    fn absent_percentage_never_becomes_fake_zero() {
        assert!(
            quota_from_used("session", "Sessão", Some(&json!({"windowMinutes":300}))).is_none()
        );
    }
    #[test]
    fn reads_official_wham_usage_shape_with_snake_case_windows() {
        let provider = codex_from_rate_limits(
            &json!({
                "plan_type": "plus",
                "rate_limit": {
                    "allowed": true,
                    "primary_window": {
                        "used_percent": 0,
                        "limit_window_seconds": 18000,
                        "reset_after_seconds": 18000,
                        "reset_at": 4_000_000_000_i64
                    },
                    "secondary_window": {
                        "used_percent": 98,
                        "limit_window_seconds": 604800,
                        "reset_after_seconds": 258700,
                        "reset_at": 4_000_100_000_i64
                    }
                },
                "credits": {"has_credits": false, "balance": "0"},
                "rate_limit_reset_credits": {"available_count": 2, "applicable_available_count": 0}
            }),
            "teste",
        )
        .unwrap();
        assert_eq!(provider.plan.as_deref(), Some("plus"));
        assert_eq!(provider.windows.len(), 2);
        assert_eq!(provider.windows[0].label, "Sessão");
        assert_eq!(provider.windows[0].window_minutes, Some(300));
        assert_eq!(provider.windows[0].remaining_percent, Some(100.0));
        assert_eq!(provider.windows[1].window_minutes, Some(10080));
        assert_eq!(provider.windows[1].remaining_percent, Some(2.0));
        assert_eq!(provider.reset_credits_available, Some(2));
    }
    #[test]
    fn relative_reset_seconds_are_used_when_absolute_timestamp_is_absent() {
        let window = quota_from_used(
            "session",
            "Sessão",
            Some(&json!({"used_percent": 10, "window_minutes": 300, "reset_after_seconds": 3600})),
        )
        .unwrap();
        assert_eq!(window.remaining_percent, Some(90.0));
        assert!(window.resets_at_unix_seconds.is_some());
        assert!(window.resets_at_unix_seconds.unwrap() * 1000 > now_unix_ms());
    }
    #[test]
    fn resets_expired_quota_to_full_remaining_and_indicates_renewal() {
        let expired_window = quota_from_used(
            "weekly",
            "Semanal",
            Some(&json!({"used_percent": 80, "window_minutes": 10080, "resets_at": 1_000_000_000_i64})),
        )
        .unwrap();
        assert_eq!(expired_window.used_percent, Some(0.0));
        assert_eq!(expired_window.remaining_percent, Some(100.0));
        assert_eq!(
            expired_window.reset_description.as_deref(),
            Some("Ciclo renovado")
        );
        assert!(expired_window.unavailable_reason.is_none());
    }
    #[test]
    fn terminal_escape_sequences_are_removed_before_parsing() {
        assert_eq!(strip_terminal("\u{1b}[31m42%\u{1b}[0m\r\n"), "42%\n\n");
    }
    #[test]
    fn masks_provider_keys_before_they_reach_the_ui() {
        assert_eq!(mask_key("sk-or-v1-abcdefghijkl7890"), "••••••••7890");
    }

    #[test]
    fn reads_claude_oauth_shape_with_refresh_metadata() {
        let credential = parse_claude_credential(&json!({
            "claudeAiOauth": {
                "accessToken": "access-token",
                "refreshToken": "refresh-token",
                "subscriptionType": "team",
                "expiresAt": 4_000_000_000_000_i64
            }
        }))
        .unwrap();
        assert_eq!(credential.access_token, "access-token");
        assert_eq!(credential.refresh_token.as_deref(), Some("refresh-token"));
        assert_eq!(credential.plan.as_deref(), Some("team"));
        assert_eq!(credential.expires_at_unix_ms, Some(4_000_000_000_000));
    }

    #[test]
    fn reads_antigravity_nested_wsl_token_shape() {
        let credential = parse_antigravity_credential(&json!({
            "token": {
                "access_token": "access-token",
                "refresh_token": "refresh-token",
                "expiry": "2099-01-02T03:04:05Z"
            },
            "auth_method": "consumer"
        }))
        .unwrap();
        assert_eq!(credential.access_token, "access-token");
        assert_eq!(credential.refresh_token.as_deref(), Some("refresh-token"));
        assert!(credential.expires_at_unix_ms.is_some());
    }

    #[test]
    fn parses_claude_usage_from_the_local_cli() {
        let windows = parse_claude_cli_usage(
            "Current session: 11% used · resets Sep 15, 4pm (America/Sao_Paulo)\nCurrent week (all models): 87% used · resets Sep 16, 8am (America/Sao_Paulo)",
        );
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].remaining_percent, Some(89.0));
        assert_eq!(windows[1].remaining_percent, Some(13.0));
        assert_eq!(
            windows[0].reset_description.as_deref(),
            Some("resets Sep 15, 4pm (America/Sao_Paulo)")
        );
    }

    #[test]
    fn converts_claude_cli_reset_text_into_timestamp() {
        let tz = chrono::FixedOffset::west_opt(3 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 11, 4, 10, 0, 0).unwrap();
        let at = |text: &str| parse_cli_reset_at(text, now);
        let expected = |d, h, m| {
            tz.with_ymd_and_hms(2026, 11, d, h, m, 0)
                .unwrap()
                .timestamp()
        };
        assert_eq!(
            at("resets Nov 4, 3pm (America/Sao_Paulo)"),
            Some(expected(4, 15, 0))
        );
        assert_eq!(
            at("resets Nov 11, 8am (America/Sao_Paulo)"),
            Some(expected(11, 8, 0))
        );
        assert_eq!(
            at("resets 3:30pm (America/Sao_Paulo)"),
            Some(expected(4, 15, 30))
        );
        // Horário já passado hoje sem data: próximo dia.
        assert_eq!(
            at("resets 9am (America/Sao_Paulo)"),
            Some(expected(5, 9, 0))
        );
        assert_eq!(
            at("resets 12am (America/Sao_Paulo)"),
            Some(expected(5, 0, 0))
        );
        assert_eq!(
            at("resets Nov 4, 6pm (UTC)"),
            Some(
                chrono::Utc
                    .with_ymd_and_hms(2026, 11, 4, 18, 0, 0)
                    .unwrap()
                    .timestamp()
            )
        );
        let december = tz.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();
        assert_eq!(
            parse_cli_reset_at("resets Jan 2, 8am (America/Sao_Paulo)", december),
            Some(
                tz.with_ymd_and_hms(2027, 1, 2, 8, 0, 0)
                    .unwrap()
                    .timestamp()
            )
        );
        assert_eq!(at("sem reset"), None);
    }

    #[test]
    fn parses_antigravity_usage_from_the_local_cli() {
        let windows = parse_antigravity_cli_usage(
            // Datas no futuro de propósito: o parser marca janela expirada
            // como 100% restante, e um carimbo no passado faria o teste passar
            // pelo motivo errado (ou falhar todo dia).
            "Gemini Models\tWeekly Limit Remaining\t52%\t2099-09-18T01:08:10Z\nGemini Models\tFive Hour Limit Remaining\t100%\t2099-09-15T20:22:49Z\nClaude and GPT models\tWeekly Limit Remaining\t66%\t2099-09-18T03:29:34Z",
        );
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[0].remaining_percent, Some(52.0));
        assert_eq!(windows[1].window_minutes, Some(300));
        assert!(windows[2].resets_at_unix_seconds.is_some());
    }

    #[test]
    fn parses_antigravity_premium_model_line_without_remaining_keyword() {
        let windows = parse_antigravity_cli_usage(
            "Gemini Models\tWeekly Limit Remaining\t92%\t2099-11-08T18:57:44Z\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t2099-11-04T21:32:20Z\nGemini 4 Argon\tGemini 4 Argon Weekly Limit\t81%\t2099-11-11T16:32:20Z\n",
        );
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[2].label, "Gemini 4 Argon · Semanal");
        assert_eq!(windows[2].window_minutes, Some(10080));
        assert_eq!(windows[2].remaining_percent, Some(81.0));
        assert_eq!(windows[2].id, "agy-2");
        assert_eq!(windows[1].label, "Claude and GPT models · 5 horas");
    }

    #[test]
    fn parses_antigravity_usage_without_tabs() {
        let windows = parse_antigravity_cli_usage(
            "Gemini Models Weekly Limit Remaining 52% 2099-09-18T01:08:10Z\nGemini 4 Argon Gemini 4 Argon Weekly Limit 70% 2099-09-18T01:08:10Z",
        );
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].label, "Gemini Models · Semanal");
        // Sem TAB o modelo é tudo antes de "Weekly": o nome repetido entra no rótulo,
        // mas a janela e o percentual continuam corretos.
        assert_eq!(windows[1].remaining_percent, Some(70.0));
        assert_eq!(windows[1].window_minutes, Some(10080));
    }

    #[test]
    fn validates_opencode_go_keys_with_oc_and_legacy_sk_prefixes() {
        assert!(is_valid_opencode_go_key("oc_sk_1234567890abcdef"));
        assert!(is_valid_opencode_go_key("oc-sk-1234567890abcdef"));
        assert!(is_valid_opencode_go_key("oc-1234567890abcdef"));
        assert!(is_valid_opencode_go_key("oc_1234567890abcdef"));
        assert!(is_valid_opencode_go_key("OC_SK_ABCDEFGHIJ123456"));
        assert!(is_valid_opencode_go_key("sk-1234567890abcdef"));
        assert!(!is_valid_opencode_go_key("sk-short"));
        assert!(!is_valid_opencode_go_key("oc_sk with space 123456"));
        assert!(!is_valid_opencode_go_key("invalid-prefix-1234567890"));
    }

    #[test]
    fn claude_oauth_usage_uses_api_host_and_parses_windows() {
        assert_eq!(
            CLAUDE_OAUTH_USAGE_URL,
            "https://api.anthropic.com/api/oauth/usage"
        );
        let body = json!({
            "five_hour": {
                "utilization": 2,
                "resets_at": "2026-11-20T05:10:00.323040+00:00"
            },
            "seven_day": {
                "utilization": 48,
                "resets_at": "2026-11-25T11:00:00.323060+00:00"
            },
            "seven_day_sonnet": null,
            "seven_day_opus": null
        });
        let now_ms = DateTime::parse_from_rfc3339("2026-11-20T01:50:00+00:00")
            .unwrap()
            .timestamp_millis();
        let windows = parse_claude_oauth_windows(&body, now_ms);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].id, "session");
        assert_eq!(windows[0].used_percent, Some(2.0));
        assert_eq!(windows[0].remaining_percent, Some(98.0));
        assert!(windows[0].resets_at_unix_seconds.is_some());
        assert_eq!(windows[1].id, "weekly");
        assert_eq!(windows[1].used_percent, Some(48.0));
        assert_eq!(windows[1].remaining_percent, Some(52.0));
    }
}
