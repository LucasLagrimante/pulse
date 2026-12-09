//! Leitura local de bateria de periféricos conectados (mouse, teclado, fones,
//! controles e outros dispositivos sem fio).
//!
//! - Windows: SetupAPI (`DEVPKEY_Bluetooth_Battery`), WinRT Bluetooth LE GATT
//!   (`0x180F`/`0x2A19`), protocolo USB 2.4GHz / HID direto (Logitech HID++ 2.0,
//!   HyperX Wireless, Razer, SteelSeries, Corsair e DualSense/DualShock 4) e XInput.
//! - Linux: `/sys/class/power_supply/*` filtrado por `scope == Device`.
//! - macOS: `ioreg` para periféricos HID/Bluetooth.
//!
//! Princípio inviolável: nunca inventar `0%`. Quando um dispositivo não expõe
//! nível de bateria, `battery_percent` retorna `Capability { value: None, unavailable_reason }`.

use crate::performance::Capability;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
mod hid_windows;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
mod hidraw_linux;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "macos")]
mod macos;

const CACHE_TTL: Duration = Duration::from_secs(30);
const MAX_ALIAS_CHARS: usize = 60;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PeripheralKind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
    Stylus,
    Other,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PeripheralTransport {
    BluetoothClassic,
    BluetoothLe,
    UsbHid,
    Xinput,
    Sysfs,
    Ioreg,
    Unknown,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralBatteryDevice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    pub kind: PeripheralKind,
    pub transport: PeripheralTransport,
    pub connected: bool,
    pub charging: Option<bool>,
    pub battery_percent: Capability<u8>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralBatterySnapshot {
    pub devices: Vec<PeripheralBatteryDevice>,
    pub unavailable_reason: Option<String>,
    pub platform_note: Option<String>,
    pub collected_at_unix_ms: u64,
}

struct CachedSnapshot {
    collected_at: Instant,
    snapshot: PeripheralBatterySnapshot,
    hid_diagnostics: Vec<String>,
}

static CACHE: OnceLock<Mutex<Option<CachedSnapshot>>> = OnceLock::new();
static ALIASES_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn cache() -> &'static Mutex<Option<CachedSnapshot>> {
    CACHE.get_or_init(|| Mutex::new(None))
}

fn aliases_lock() -> &'static Mutex<()> {
    ALIASES_LOCK.get_or_init(|| Mutex::new(()))
}

fn aliases_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("peripheral-aliases.json")
}

fn kinds_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("peripheral-kinds.json")
}

fn load_kinds_from(path: &Path) -> BTreeMap<String, PeripheralKind> {
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    serde_json::from_str::<BTreeMap<String, PeripheralKind>>(&raw).unwrap_or_default()
}

fn save_kinds_to(path: &Path, kinds: &BTreeMap<String, PeripheralKind>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Não foi possível criar a pasta de tipos: {err}"))?;
    }
    let payload = serde_json::to_string_pretty(kinds)
        .map_err(|err| format!("Falha ao serializar ícones de periféricos: {err}"))?;
    fs::write(path, payload)
        .map_err(|err| format!("Não foi possível salvar os ícones de periféricos: {err}"))
}

fn load_kinds() -> BTreeMap<String, PeripheralKind> {
    let _guard = aliases_lock().lock().unwrap_or_else(|e| e.into_inner());
    load_kinds_from(&kinds_path())
}

fn apply_kinds_to_snapshot(
    snapshot: &mut PeripheralBatterySnapshot,
    kinds: &BTreeMap<String, PeripheralKind>,
) {
    for device in &mut snapshot.devices {
        if let Some(&custom_kind) = kinds.get(&device.id) {
            device.kind = custom_kind;
        }
    }
}

/// Sanitiza um nome personalizado: remove caracteres de controle, apara espaços
/// e limita a 60 caracteres. String vazia retorna `None` (remove o alias).
pub(crate) fn sanitize_alias(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|ch| {
            if matches!(ch, '\r' | '\n' | '\t') {
                ' '
            } else {
                ch
            }
        })
        .filter(|ch| !ch.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(MAX_ALIAS_CHARS).collect();
    let final_name = truncated.trim_end().to_owned();
    if final_name.is_empty() {
        None
    } else {
        Some(final_name)
    }
}

fn load_aliases_from(path: &Path) -> BTreeMap<String, String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(parsed) = serde_json::from_str::<BTreeMap<String, String>>(&raw) else {
        return BTreeMap::new();
    };
    parsed
        .into_iter()
        .filter_map(|(id, alias)| {
            let clean_id = id.trim().to_owned();
            if clean_id.is_empty() {
                return None;
            }
            let clean_alias = sanitize_alias(&alias)?;
            Some((clean_id, clean_alias))
        })
        .collect()
}

fn save_aliases_to(path: &Path, aliases: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Não foi possível criar a pasta de aliases: {err}"))?;
    }
    let payload = serde_json::to_string_pretty(aliases)
        .map_err(|err| format!("Falha ao serializar aliases de periféricos: {err}"))?;
    fs::write(path, payload)
        .map_err(|err| format!("Não foi possível salvar os aliases de periféricos: {err}"))
}

fn load_aliases() -> BTreeMap<String, String> {
    let _guard = aliases_lock().lock().unwrap_or_else(|e| e.into_inner());
    load_aliases_from(&aliases_path())
}

fn update_alias_in_path(
    path: &Path,
    device_id: &str,
    alias: &str,
) -> Result<BTreeMap<String, String>, String> {
    let clean_id = device_id.trim();
    if clean_id.is_empty() {
        return Err("Identificador do dispositivo inválido.".to_owned());
    }
    let mut aliases = load_aliases_from(path);
    match sanitize_alias(alias) {
        Some(clean_alias) => {
            aliases.insert(clean_id.to_owned(), clean_alias);
        }
        None => {
            aliases.remove(clean_id);
        }
    }
    save_aliases_to(path, &aliases)?;
    Ok(aliases)
}

/// Aplica aliases aos dispositivos de um snapshot de forma idempotente,
/// preservando o nome original do hardware em `hardware_name` enquanto houver alias.
pub(crate) fn apply_aliases_to_snapshot(
    snapshot: &mut PeripheralBatterySnapshot,
    aliases: &BTreeMap<String, String>,
) {
    for device in &mut snapshot.devices {
        let original = device
            .hardware_name
            .clone()
            .unwrap_or_else(|| device.name.clone());
        if let Some(custom) = aliases.get(&device.id) {
            device.hardware_name = Some(original);
            device.custom_name = Some(custom.clone());
            device.name = custom.clone();
        } else {
            device.name = original;
            device.hardware_name = None;
            device.custom_name = None;
        }
    }
}

pub(crate) fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn measured_percent(percent: u8) -> Capability<u8> {
    if percent <= 100 {
        Capability {
            value: Some(percent),
            unavailable_reason: None,
        }
    } else {
        Capability {
            value: None,
            unavailable_reason: Some(format!("Valor fora da faixa 0–100% ({percent}).")),
        }
    }
}

pub(crate) fn unavailable_percent(reason: impl Into<String>) -> Capability<u8> {
    Capability {
        value: None,
        unavailable_reason: Some(reason.into()),
    }
}

/// Classifica o tipo do periférico a partir do nome reportado pelo sistema.
pub fn classify_kind(name: &str) -> PeripheralKind {
    let lower = name.to_lowercase();

    if [
        "controller",
        "gamepad",
        "xbox",
        "dualsense",
        "dualshock",
        "wireless controller",
        "joy-con",
        "pro controller",
        "8bitdo",
        "controle",
        "joystick",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        return PeripheralKind::Controller;
    }

    if [
        "headset",
        "headphone",
        "earbud",
        "earphone",
        "airpods",
        "beats",
        "buds",
        "pods",
        "fone",
        "audio",
        "hands-free",
        "handsfree",
        "wh-1000",
        "wf-1000",
        "qc35",
        "qc45",
        "quietcomfort",
        "arctis",
        "nova 5",
        "nova 7",
        "nova pro",
        "cloud ",
        "cloud ii",
        "cloud iii",
        "cloud alpha",
        "cloud flight",
        "cloud mix",
        "stinger",
        "barracuda",
        "blackshark",
        "kraken",
        "nari",
        "kaira",
        "thresher",
        "virtuoso",
        "void",
        "hs55",
        "hs65",
        "hs70",
        "hs75",
        "hs80",
        "g435",
        "g533",
        "g535",
        "g733",
        "g735",
        "g933",
        "g935",
        "g522",
        "pro x 2",
        "a30",
        "a50",
        "jbl ",
        "bose ",
        "sennheiser",
        "momentum",
        "edifier",
        "anker",
        "soundcore",
        "qcy",
        "jabra",
        "marshall",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        return PeripheralKind::Headset;
    }

    if [
        "mouse",
        "mx master",
        "mx anywhere",
        "mx vertical",
        "lift",
        "deathadder",
        "viper",
        "basilisk",
        "cobra",
        "naga",
        "mamba",
        "orochi",
        "superlight",
        "g pro",
        "g304",
        "g305",
        "g502",
        "g602",
        "g603",
        "g604",
        "g703",
        "g903",
        "aerox",
        "rival",
        "prime wireless",
        "sensei",
        "harpoon",
        "katar",
        "dark core",
        "ironclaw",
        "sabre",
        "scimitar",
        "m65",
        "nightsabre",
        "pulsefire",
        "model o",
        "model d",
        "model i",
        "trackball",
        "trackpad",
        "magic trackpad",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        return PeripheralKind::Mouse;
    }

    if [
        "keyboard",
        "teclado",
        "keychron",
        "mx keys",
        "mx mechanical",
        "g915",
        "g715",
        "g515",
        "pro x tkl",
        "pro x 60",
        "huntsman",
        "blackwidow",
        "deathstalker",
        "ornata",
        "apex",
        "anne pro",
        "hhkb",
        "nuphy",
        "magic keyboard",
        "k57",
        "k63",
        "k65",
        "k70",
        "k100",
        "alloy",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        return PeripheralKind::Keyboard;
    }

    if ["pen", "stylus", "pencil", "caneta", "wacom", "surface slim"]
        .iter()
        .any(|kw| lower.contains(kw))
    {
        return PeripheralKind::Stylus;
    }

    PeripheralKind::Other
}

/// Remove duplicatas mantendo o registro mais informativo (com percentual
/// medido e conectado primeiro) e ordena por menor bateria para destacar alertas.
pub(crate) fn normalize_devices(
    mut devices: Vec<PeripheralBatteryDevice>,
) -> Vec<PeripheralBatteryDevice> {
    // Prioriza conectados, medições reais e estado de carga antes de deduplicar por nome.
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| {
                b.battery_percent
                    .value
                    .is_some()
                    .cmp(&a.battery_percent.value.is_some())
            })
            .then_with(|| b.charging.is_some().cmp(&a.charging.is_some()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let mut seen_keys = HashSet::new();
    let mut deduped = Vec::with_capacity(devices.len());
    for device in devices {
        let norm_name = normalize_name_key(&device.name);
        let key = if norm_name.is_empty() {
            device.id.to_lowercase()
        } else {
            norm_name
        };
        if seen_keys.insert(key) {
            deduped.push(device);
        }
    }

    // Ordenação final para exibição: conectados primeiro, depois menor bateria
    // primeiro (facilita identificar o que precisa carregar), indisponíveis no fim.
    deduped.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(
                || match (a.battery_percent.value, b.battery_percent.value) {
                    (Some(pa), Some(pb)) => pa.cmp(&pb),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
            )
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    deduped
}

fn normalize_name_key(name: &str) -> String {
    let trimmed = name
        .trim()
        .trim_end_matches(" Hands-Free AG Audio")
        .trim_end_matches(" Hands-Free")
        .trim_end_matches(" Stereo")
        .trim_end_matches(" Avrcp Transport")
        .trim();
    trimmed.to_lowercase()
}

fn collect_fresh() -> (PeripheralBatterySnapshot, Vec<String>) {
    #[cfg(windows)]
    {
        windows::collect_with_diagnostics()
    }
    #[cfg(target_os = "linux")]
    {
        linux::collect_with_diagnostics()
    }
    #[cfg(target_os = "macos")]
    {
        (macos::collect(), Vec::new())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        (
            PeripheralBatterySnapshot {
                devices: Vec::new(),
                unavailable_reason: Some(
                    "Leitura de bateria de periféricos ainda não suportada nesta plataforma."
                        .to_owned(),
                ),
                platform_note: None,
                collected_at_unix_ms: now_unix_ms(),
            },
            Vec::new(),
        )
    }
}

fn get_snapshot_with_diagnostics(force_refresh: bool) -> (PeripheralBatterySnapshot, Vec<String>) {
    let aliases = load_aliases();
    let kinds = load_kinds();
    if !force_refresh {
        if let Ok(mut guard) = cache().lock() {
            if let Some(cached) = guard.as_mut() {
                if cached.collected_at.elapsed() < CACHE_TTL {
                    apply_aliases_to_snapshot(&mut cached.snapshot, &aliases);
                    apply_kinds_to_snapshot(&mut cached.snapshot, &kinds);
                    return (cached.snapshot.clone(), cached.hid_diagnostics.clone());
                }
            }
        }
    }

    let (mut snapshot, hid_diagnostics) = collect_fresh();
    apply_aliases_to_snapshot(&mut snapshot, &aliases);
    apply_kinds_to_snapshot(&mut snapshot, &kinds);
    if let Ok(mut guard) = cache().lock() {
        *guard = Some(CachedSnapshot {
            collected_at: Instant::now(),
            snapshot: snapshot.clone(),
            hid_diagnostics: hid_diagnostics.clone(),
        });
    }
    (snapshot, hid_diagnostics)
}

fn get_snapshot(force_refresh: bool) -> PeripheralBatterySnapshot {
    get_snapshot_with_diagnostics(force_refresh).0
}

#[tauri::command]
pub async fn set_peripheral_alias(
    device_id: String,
    alias: String,
) -> Result<PeripheralBatterySnapshot, String> {
    let started = Instant::now();
    let result: Result<PeripheralBatterySnapshot, String> =
        tauri::async_runtime::spawn_blocking(move || {
            let aliases = {
                let _guard = aliases_lock().lock().unwrap_or_else(|e| e.into_inner());
                update_alias_in_path(&aliases_path(), &device_id, &alias)?
            };
            let kinds = load_kinds();

            // Aplica imediatamente no cache atual sem re-escanear HID/BLE.
            let out = if let Ok(mut guard) = cache().lock() {
                if let Some(cached) = guard.as_mut() {
                    apply_aliases_to_snapshot(&mut cached.snapshot, &aliases);
                    apply_kinds_to_snapshot(&mut cached.snapshot, &kinds);
                    Some(cached.snapshot.clone())
                } else {
                    None
                }
            } else {
                None
            };

            #[cfg(windows)]
            crate::custom_dock::telemetry_feed::invalidate_peripherals();

            Ok(out.unwrap_or_else(|| get_snapshot(false)))
        })
        .await
        .map_err(|_| "Falha ao salvar o nome personalizado do periférico.".to_owned())?;

    let outcome = match &result {
        Ok(_) => Ok(()),
        Err(reason) => Err(reason.as_str()),
    };
    crate::debug::record(
        "peripheral_battery_alias",
        started.elapsed().as_millis(),
        outcome,
    );
    result
}

#[tauri::command]
pub async fn set_peripheral_kind(
    device_id: String,
    kind: Option<PeripheralKind>,
) -> Result<PeripheralBatterySnapshot, String> {
    let started = Instant::now();
    let result: Result<PeripheralBatterySnapshot, String> =
        tauri::async_runtime::spawn_blocking(move || {
            let clean_id = device_id.trim().to_owned();
            if clean_id.is_empty() {
                return Err("Identificador do dispositivo inválido.".to_owned());
            }
            let kinds = {
                let _guard = aliases_lock().lock().unwrap_or_else(|e| e.into_inner());
                let path = kinds_path();
                let mut map = load_kinds_from(&path);
                match kind {
                    Some(k) => {
                        map.insert(clean_id.clone(), k);
                    }
                    None => {
                        map.remove(&clean_id);
                    }
                }
                save_kinds_to(&path, &map)?;
                map
            };

            let out = if let Ok(mut guard) = cache().lock() {
                if let Some(cached) = guard.as_mut() {
                    apply_kinds_to_snapshot(&mut cached.snapshot, &kinds);
                    Some(cached.snapshot.clone())
                } else {
                    None
                }
            } else {
                None
            };

            #[cfg(windows)]
            crate::custom_dock::telemetry_feed::invalidate_peripherals();

            Ok(out.unwrap_or_else(|| get_snapshot(false)))
        })
        .await
        .map_err(|_| "Falha ao salvar o ícone personalizado do periférico.".to_owned())?;

    let outcome = match &result {
        Ok(_) => Ok(()),
        Err(reason) => Err(reason.as_str()),
    };
    crate::debug::record(
        "peripheral_battery_kind",
        started.elapsed().as_millis(),
        outcome,
    );
    result
}

#[tauri::command]
pub async fn get_peripheral_batteries() -> PeripheralBatterySnapshot {
    let started = Instant::now();
    let snapshot = tauri::async_runtime::spawn_blocking(|| get_snapshot(false))
        .await
        .unwrap_or_else(|_| PeripheralBatterySnapshot {
            devices: Vec::new(),
            unavailable_reason: Some(
                "Falha ao executar a coleta de periféricos em segundo plano.".to_owned(),
            ),
            platform_note: None,
            collected_at_unix_ms: now_unix_ms(),
        });
    let outcome = match snapshot.unavailable_reason.as_deref() {
        Some(reason) => Err(reason),
        None => Ok(()),
    };
    crate::debug::record("peripheral_battery", started.elapsed().as_millis(), outcome);
    snapshot
}

#[tauri::command]
pub async fn refresh_peripheral_batteries() -> PeripheralBatterySnapshot {
    let started = Instant::now();
    let snapshot = tauri::async_runtime::spawn_blocking(|| get_snapshot(true))
        .await
        .unwrap_or_else(|_| PeripheralBatterySnapshot {
            devices: Vec::new(),
            unavailable_reason: Some(
                "Falha ao atualizar a leitura de periféricos em segundo plano.".to_owned(),
            ),
            platform_note: None,
            collected_at_unix_ms: now_unix_ms(),
        });
    let outcome = match snapshot.unavailable_reason.as_deref() {
        Some(reason) => Err(reason),
        None => Ok(()),
    };
    crate::debug::record(
        "peripheral_battery_refresh",
        started.elapsed().as_millis(),
        outcome,
    );
    snapshot
}

#[tauri::command]
pub async fn export_peripheral_diagnostics() -> String {
    let started = Instant::now();
    let report = tauri::async_runtime::spawn_blocking(|| {
        let (snapshot, hid_diagnostics) = get_snapshot_with_diagnostics(true);
        let mut lines = Vec::new();
        lines.push(format!(
            "Pulse — Diagnóstico de Bateria de Periféricos (SO: {}, {})",
            std::env::consts::OS,
            crate::plural::contar(snapshot.devices.len(), "dispositivo", "dispositivos")
        ));
        if let Some(note) = &snapshot.platform_note {
            lines.push(format!("Nota: {note}"));
        }
        if let Some(reason) = &snapshot.unavailable_reason {
            lines.push(format!("Indisponibilidade geral: {reason}"));
        }
        for device in &snapshot.devices {
            let pct = match (
                &device.battery_percent.value,
                &device.battery_percent.unavailable_reason,
            ) {
                (Some(v), _) => format!("{v}%"),
                (None, Some(r)) => format!("Indisponível ({r})"),
                (None, None) => "Indisponível".to_owned(),
            };
            let charging = match device.charging {
                Some(true) => "carregando",
                Some(false) => "descarregando",
                None => "estado de carga desconhecido",
            };
            let display_name = match &device.hardware_name {
                Some(hw) if hw != &device.name => format!("{} (hardware: {hw})", device.name),
                _ => device.name.clone(),
            };
            lines.push(format!(
                "- {} [{:?} | {:?}] conectado={} | bateria={} | {} | fonte={}",
                display_name,
                device.kind,
                device.transport,
                device.connected,
                pct,
                charging,
                device.source
            ));
        }
        if snapshot.devices.is_empty() {
            lines.push(
                "- Nenhum periférico sem fio com telemetria de bateria detectado.".to_owned(),
            );
        }
        if !hid_diagnostics.is_empty() {
            lines.push(String::new());
            lines.push(format!(
                "Interfaces HID inspecionadas ({}):",
                hid_diagnostics.len()
            ));
            for entry in &hid_diagnostics {
                lines.push(format!("  - {entry}"));
            }
        }
        lines.join("\n")
    })
    .await
    .unwrap_or_else(|_| "Não foi possível gerar o diagnóstico de periféricos.".to_owned());

    crate::debug::record(
        "peripheral_battery_diagnostics",
        started.elapsed().as_millis(),
        Ok(()),
    );
    report
}

#[cfg(any(windows, target_os = "linux", test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod hid_protocol;

#[cfg(test)]
mod tests;
