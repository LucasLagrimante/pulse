//! Coleta de bateria de periféricos no Linux via `/sys/class/power_supply/*`.
//!
//! O kernel Linux (hid-logitech-hidpp, hid-sony, hid-playstation, bluez/batt)
//! expõe periféricos sem fio com `scope == Device`, evitando confundir com a
//! bateria principal do notebook (`scope == System` ou `BAT*`).

use super::{
    classify_kind, hidraw_linux, measured_percent, normalize_devices, now_unix_ms,
    unavailable_percent, PeripheralBatteryDevice, PeripheralBatterySnapshot, PeripheralTransport,
};
use std::{fs, path::Path};

const POWER_SUPPLY_DIR: &str = "/sys/class/power_supply";

pub fn collect_with_diagnostics() -> (PeripheralBatterySnapshot, Vec<String>) {
    let mut diagnostics = Vec::new();
    let mut snapshot = collect_sysfs();
    let hid_devices = hidraw_linux::collect_hyperx(&mut diagnostics);
    if !hid_devices.is_empty() {
        snapshot.devices.extend(hid_devices);
        snapshot.devices = normalize_devices(std::mem::take(&mut snapshot.devices));
    }
    if hidraw_linux::has_inaccessible_supported_device() {
        let hint = " Há um headset compatível sem permissão de leitura: reinstale o pacote .deb do Pulse (regra udev) ou reconecte o dongle.";
        snapshot.platform_note = Some(format!(
            "{}{hint}",
            snapshot.platform_note.take().unwrap_or_default()
        ));
    }
    (snapshot, diagnostics)
}

fn collect_sysfs() -> PeripheralBatterySnapshot {
    let root = Path::new(POWER_SUPPLY_DIR);
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) => {
            return PeripheralBatterySnapshot {
                devices: Vec::new(),
                unavailable_reason: Some(format!(
                    "Não foi possível acessar {POWER_SUPPLY_DIR}: {err}"
                )),
                platform_note: None,
                collected_at_unix_ms: now_unix_ms(),
            };
        }
    };

    let mut devices = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let dir_name = entry.file_name().to_string_lossy().into_owned();

        let scope = read_trimmed(&path.join("scope")).unwrap_or_default();
        if !scope.eq_ignore_ascii_case("device") {
            continue;
        }

        let name = read_trimmed(&path.join("model_name"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| dir_name.clone());

        let online = read_trimmed(&path.join("online"))
            .map(|v| v != "0")
            .unwrap_or(true);

        let status = read_trimmed(&path.join("status")).unwrap_or_default();
        let charging = match status.to_lowercase().as_str() {
            "charging" => Some(true),
            "discharging" | "not charging" | "full" => Some(false),
            _ => None,
        };

        let capacity = read_trimmed(&path.join("capacity")).and_then(|raw| raw.parse::<u8>().ok());
        let level = read_trimmed(&path.join("capacity_level"));
        let mut estimated = false;
        let battery_percent = match capacity {
            Some(pct) => measured_percent(pct),
            // Alguns dispositivos (ex.: Logitech via hid-logitech-hidpp) só expõem
            // o nível discreto; vira uma estimativa em vez de "indisponível".
            None => match level.as_deref().and_then(percent_from_level) {
                Some(pct) => {
                    estimated = true;
                    measured_percent(pct)
                }
                None => unavailable_percent("O driver não reportou o percentual em capacity."),
            },
        };
        let source = if estimated {
            format!(
                "Linux power_supply ({dir_name}) — nível {}, valor estimado",
                level.as_deref().unwrap_or("?")
            )
        } else {
            format!("Linux power_supply ({dir_name})")
        };

        devices.push(PeripheralBatteryDevice {
            id: format!("sysfs-{dir_name}"),
            kind: classify_kind(&name),
            name,
            hardware_name: None,
            custom_name: None,
            transport: PeripheralTransport::Sysfs,
            connected: online,
            charging,
            battery_percent,
            source,
        });
    }

    PeripheralBatterySnapshot {
        devices: normalize_devices(devices),
        unavailable_reason: None,
        platform_note: Some(
            "Leitura direta de /sys/class/power_supply (scope=Device: Bluetooth, HID++, DualSense e afins)."
                .to_owned(),
        ),
        collected_at_unix_ms: now_unix_ms(),
    }
}

/// Converte `capacity_level` do kernel num percentual aproximado (ponto médio da faixa).
fn percent_from_level(level: &str) -> Option<u8> {
    match level.to_ascii_lowercase().as_str() {
        "critical" => Some(5),
        "low" => Some(15),
        "normal" => Some(50),
        "high" => Some(80),
        "full" => Some(100),
        _ => None,
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
