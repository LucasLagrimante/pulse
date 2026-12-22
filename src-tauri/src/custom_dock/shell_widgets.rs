//! Resumo dos widgets de Cotas de IA e Periféricos da Barra Superior.
//!
//! Lógica pura compartilhada pelo Pulse Shell Win32 (`telemetry_feed`) e pela
//! barra webview do Linux (`linux_topbar`). Nunca inventa zeros: janela sem
//! leitura vira `—`, periférico sem percentual não entra no resumo.

use crate::peripheral_battery::{PeripheralBatteryDevice, PeripheralKind};
use crate::subscription_usage::{ProviderUsage, QuotaWindow};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaAlertSummary {
    pub label: String,
    pub tooltip: String,
    /// `0` = normal, `1` = alerta laranja (<= 20%), `2` = crítico vermelho (esgotada / 0%).
    pub severity: u8,
    /// Mesma leitura em partes, para o medidor da Dock.
    pub gauge: QuotaGauge,
}

/// Linha de cota no widget da Dock: nome curto, valor e barra.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaGauge {
    pub name: String,
    pub value: String,
    /// `None` = saldo em dólares ou janela sem leitura: não há barra a pintar.
    pub remaining_percent: Option<f64>,
}

impl QuotaGauge {
    fn window(prefix: &str, short: &str, remaining: Option<f64>) -> Self {
        const MAX_PREFIX: usize = 7;
        let prefix = if prefix.chars().count() > MAX_PREFIX {
            let cut: String = prefix.chars().take(MAX_PREFIX - 1).collect();
            format!("{}…", cut.trim_end())
        } else {
            prefix.to_owned()
        };
        Self {
            name: format!("{prefix} {short}"),
            value: remaining.map_or_else(|| "—".to_owned(), |v| format!("{v:.0}%")),
            remaining_percent: remaining,
        }
    }

    fn credits(provider: &str, credits: f64) -> Self {
        Self {
            name: provider.chars().take(8).collect(),
            value: format!("${credits:.2}"),
            remaining_percent: None,
        }
    }
}

/// Cotas que cabem no widget da Dock.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockQuotas {
    pub rows: Vec<QuotaAlertSummary>,
    pub tooltip: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralSummary {
    pub label: String,
    pub tooltip: String,
    pub low_battery: bool,
    pub kind: PeripheralKind,
}

/// Compacta o nome (personalizado ou original) do periférico para caber
/// confortavelmente na Barra Superior sem crescer demais.
fn short_device_label(name: &str, kind: PeripheralKind) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return match kind {
            PeripheralKind::Mouse => "Mouse".to_owned(),
            PeripheralKind::Keyboard => "Teclado".to_owned(),
            PeripheralKind::Headset => "Fone".to_owned(),
            PeripheralKind::Controller => "Controle".to_owned(),
            PeripheralKind::Stylus => "Caneta".to_owned(),
            PeripheralKind::Other => "Perif.".to_owned(),
        };
    }
    const MAX_CHARS: usize = 12;
    let count = trimmed.chars().count();
    if count <= MAX_CHARS {
        trimmed.to_owned()
    } else {
        let cut: String = trimmed.chars().take(MAX_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Resume os periféricos conectados com leitura real de bateria: os escolhidos
/// pelo usuário na ordem dele ou, por padrão, o de menor bateria.
pub fn summarize_peripherals(
    devices: &[PeripheralBatteryDevice],
    selected_ids: &[String],
) -> Vec<PeripheralSummary> {
    let mut connected: Vec<&PeripheralBatteryDevice> = Vec::new();
    let mut all_lines: Vec<String> = Vec::new();

    for dev in devices {
        if !dev.connected {
            continue;
        }
        if let Some(pct) = dev.battery_percent.value {
            all_lines.push(format!("{}: {pct}%", dev.name));
            connected.push(dev);
        }
    }

    if connected.is_empty() {
        return Vec::new();
    }

    // Se o usuário escolheu dispositivos específicos, exibe cada um deles na ordem escolhida.
    if !selected_ids.is_empty() {
        let mut out = Vec::new();
        for want_id in selected_ids {
            if let Some(dev) = connected.iter().find(|d| d.id == *want_id) {
                if let Some(pct) = dev.battery_percent.value {
                    let short = short_device_label(&dev.name, dev.kind);
                    out.push(PeripheralSummary {
                        label: format!("{short} {pct}%"),
                        tooltip: format!("{}: {pct}%", dev.name),
                        low_battery: pct <= 20,
                        kind: dev.kind,
                    });
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    // Padrão automático: exibe o dispositivo conectado com menor bateria.
    let lowest = connected
        .iter()
        .min_by_key(|d| d.battery_percent.value.unwrap_or(101));
    if let Some(dev) = lowest {
        if let Some(pct) = dev.battery_percent.value {
            let short = short_device_label(&dev.name, dev.kind);
            return vec![PeripheralSummary {
                label: format!("{short} {pct}%"),
                tooltip: all_lines.join("\n"),
                low_battery: pct <= 20,
                kind: dev.kind,
            }];
        }
    }
    Vec::new()
}

/// Lê o último snapshot cacheado de cotas de IA sem disparar requisições HTTP.
pub fn sample_cached_quotas(
    selected_windows: &[String],
    legacy_provider_ids: &[String],
) -> Vec<QuotaAlertSummary> {
    let providers = crate::subscription_usage::cached_providers_snapshot();
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default();
    summarize_quotas_list(&providers, now_secs, selected_windows, legacy_provider_ids)
}

/// Linhas de cota que cabem na altura de um ícone.
const DOCK_QUOTA_ROWS: usize = 2;
/// Leitura mais velha que isso tem a idade declarada na dica.
const DOCK_QUOTA_STALE_MINUTES: i64 = 15;

/// Cotas do widget da Dock, da última leitura em cache. Não dispara varredura:
/// a consulta de cotas pode ligar o WSL, e isso só acontece por ação do usuário
/// (abrir o popup ou o módulo). Por isso a dica declara a idade da leitura.
pub fn sample_dock_quotas(
    selected_windows: &[String],
    legacy_provider_ids: &[String],
) -> DockQuotas {
    let providers = crate::subscription_usage::cached_providers_snapshot();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or_default();
    let age_minutes = crate::subscription_usage::cached_sampled_at_unix_ms()
        .map(|at| now_ms.saturating_sub(at).max(0) / 60_000);
    let rows = summarize_dock_quotas(
        &providers,
        now_ms / 1000,
        selected_windows,
        legacy_provider_ids,
    );
    DockQuotas {
        tooltip: dock_quotas_tooltip(&rows, age_minutes),
        rows,
    }
}

/// Cotas fixadas na Barra Superior, na ordem do usuário; sem escolha, uma por
/// provedor, das mais apertadas para as mais folgadas.
fn summarize_dock_quotas(
    providers: &[ProviderUsage],
    now_unix_seconds: i64,
    selected_windows: &[String],
    legacy_provider_ids: &[String],
) -> Vec<QuotaAlertSummary> {
    let mut rows = if selected_windows.is_empty() && legacy_provider_ids.is_empty() {
        let mut all: Vec<QuotaAlertSummary> = providers
            .iter()
            .filter_map(|provider| summarize_single_provider(provider, now_unix_seconds))
            .collect();
        // Saldo em dólares não se compara com percentual: fica depois.
        let rank = |row: &QuotaAlertSummary| row.gauge.remaining_percent.unwrap_or(f64::MAX);
        all.sort_by(|a, b| rank(a).total_cmp(&rank(b)));
        all
    } else {
        summarize_quotas_list(
            providers,
            now_unix_seconds,
            selected_windows,
            legacy_provider_ids,
        )
    };
    rows.truncate(DOCK_QUOTA_ROWS);
    rows
}

fn dock_quotas_tooltip(rows: &[QuotaAlertSummary], age_minutes: Option<i64>) -> String {
    if rows.is_empty() {
        return "Cotas de IA: sem leitura".to_owned();
    }
    let mut parts: Vec<String> = rows
        .iter()
        .map(|row| format!("{} {}", row.gauge.name, row.gauge.value))
        .collect();
    if let Some(minutes) = age_minutes.filter(|m| *m >= DOCK_QUOTA_STALE_MINUTES) {
        parts.push(match minutes {
            m if m < 60 => format!("há {m} min"),
            m if m < 24 * 60 => format!("há {} h", m / 60),
            m => format!("há {} d", m / (24 * 60)),
        });
    }
    parts.join(" · ")
}

fn provider_short_name(provider: &str) -> String {
    provider
        .split_whitespace()
        .next()
        .unwrap_or("IA")
        .chars()
        .take(14)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn quota_severity(remaining: f64) -> u8 {
    if remaining <= 0.5 {
        2
    } else if remaining <= 20.0 {
        1
    } else {
        0
    }
}

/// Duração curta da janela: `5h`, `7d`, `30d`, `45min`.
fn window_short_label(window: &QuotaWindow) -> String {
    if let Some(minutes) = window.window_minutes.filter(|minutes| *minutes > 0) {
        if minutes % 1440 == 0 {
            return format!("{}d", minutes / 1440);
        }
        if minutes % 60 == 0 {
            return format!("{}h", minutes / 60);
        }
        return format!("{minutes}min");
    }
    let label = window.label.to_lowercase();
    let id = window.id.to_lowercase();
    if label.contains("sess")
        || id.contains("sess")
        || label.contains("5h")
        || label.contains("5 hora")
    {
        return "5h".to_owned();
    }
    if label.contains("sem")
        || id.contains("week")
        || label.contains("7d")
        || label.contains("7 dia")
    {
        return "7d".to_owned();
    }
    if label.contains("mensal") || id.contains("month") || label.contains("30d") {
        return "30d".to_owned();
    }
    let trimmed = window.label.trim();
    if trimmed.is_empty() {
        "—".to_owned()
    } else {
        trimmed.chars().take(8).collect()
    }
}

fn window_remaining_percent(window: &QuotaWindow, now_unix_seconds: i64) -> Option<f64> {
    let raw = window.remaining_percent.filter(|value| value.is_finite())?;
    let expired = window
        .resets_at_unix_seconds
        .is_some_and(|reset| reset <= now_unix_seconds);
    Some(if expired {
        100.0
    } else {
        raw.clamp(0.0, 100.0)
    })
}

fn is_generic_window_label(label: &str) -> bool {
    let label = label.trim().to_lowercase();
    label.is_empty()
        || matches!(
            label.as_str(),
            "sessão"
                | "sessao"
                | "semanal"
                | "mensal"
                | "session"
                | "weekly"
                | "monthly"
                | "5h"
                | "7d"
                | "30d"
        )
        || label.starts_with("janela atual")
}

/// Prefixo do chip: usa o modelo quando o rótulo separa "Modelo · Janela"
/// (Antigravity, limites extras do Codex); para janelas nomeadas por modelo
/// dentro do mesmo provedor (Sonnet/Opus), inclui o nome; e para janelas
/// genéricas de duração (Sessão/Semanal/Mensal), usa só o provedor.
fn window_prefix(provider: &str, window: &QuotaWindow) -> String {
    let provider_name = provider.split_whitespace().next().unwrap_or("IA");
    let model = window
        .label
        .split_once(" · ")
        .map(|(model, _)| model.trim())
        .filter(|model| !model.is_empty());
    let source = if let Some(model) = model {
        model.to_owned()
    } else if is_generic_window_label(&window.label) {
        provider_name.to_owned()
    } else {
        format!("{provider_name} {}", window.label.trim())
    };
    source
        .chars()
        .take(20)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn plan_tooltip_line(provider: &ProviderUsage) -> Option<String> {
    provider
        .plan
        .as_deref()
        .map(str::trim)
        .filter(|plan| !plan.is_empty())
        .map(|plan| format!("Plano: {plan}"))
}

fn summarize_window(
    provider: &ProviderUsage,
    window: &QuotaWindow,
    now_unix_seconds: i64,
) -> QuotaAlertSummary {
    let prefix = window_prefix(&provider.provider, window);
    let short = window_short_label(window);
    let mut tooltip = Vec::new();
    if let Some(plan) = plan_tooltip_line(provider) {
        tooltip.push(plan);
    }
    tooltip.push(format!("{} · {}", provider.provider, window.label));
    match window_remaining_percent(window, now_unix_seconds) {
        Some(remaining) => {
            tooltip.push(format!("{remaining:.0}% restante"));
            if let Some(reset) = window
                .reset_description
                .as_deref()
                .map(str::trim)
                .filter(|reset| !reset.is_empty())
            {
                tooltip.push(reset.to_owned());
            }
            QuotaAlertSummary {
                label: format!("{prefix} {short} {remaining:.0}%"),
                tooltip: tooltip.join("\n"),
                severity: quota_severity(remaining),
                gauge: QuotaGauge::window(&prefix, &short, Some(remaining)),
            }
        }
        None => {
            let reason = window
                .unavailable_reason
                .as_deref()
                .unwrap_or("O provedor não informou esta janela.");
            tooltip.push(reason.to_owned());
            QuotaAlertSummary {
                label: format!("{prefix} {short} —"),
                tooltip: tooltip.join("\n"),
                severity: 0,
                gauge: QuotaGauge::window(&prefix, &short, None),
            }
        }
    }
}

fn summarize_provider_credits(provider: &ProviderUsage) -> Option<QuotaAlertSummary> {
    let credits = provider
        .credits_remaining
        .filter(|value| value.is_finite() && *value >= 0.0)?;
    let severity = if credits <= 0.01 {
        2
    } else if credits < 1.0 {
        1
    } else {
        0
    };
    let mut tooltip = Vec::new();
    if let Some(plan) = plan_tooltip_line(provider) {
        tooltip.push(plan);
    }
    tooltip.push(format!("{}: ${credits:.2}", provider.provider));
    Some(QuotaAlertSummary {
        label: format!("{} ${credits:.2}", provider_short_name(&provider.provider)),
        tooltip: tooltip.join("\n"),
        severity,
        gauge: QuotaGauge::credits(&provider_short_name(&provider.provider), credits),
    })
}

/// Provedor inteiro: chip da janela com a menor cota restante.
fn summarize_single_provider(
    provider: &ProviderUsage,
    now_unix_seconds: i64,
) -> Option<QuotaAlertSummary> {
    if provider.disabled || provider.status != "available" {
        return None;
    }
    let short_name = provider_short_name(&provider.provider);

    let mut min_window: Option<(&QuotaWindow, f64)> = None;
    let mut tip_lines: Vec<String> = Vec::new();
    for window in &provider.windows {
        let Some(remaining) = window_remaining_percent(window, now_unix_seconds) else {
            continue;
        };
        tip_lines.push(format!(
            "{} ({}): {:.0}%",
            provider.provider, window.label, remaining
        ));
        if min_window.is_none_or(|(_, best)| remaining < best) {
            min_window = Some((window, remaining));
        }
    }

    if let Some((window, remaining)) = min_window {
        let mut tooltip = Vec::new();
        if let Some(plan) = plan_tooltip_line(provider) {
            tooltip.push(plan);
        }
        tooltip.extend(tip_lines);
        return Some(QuotaAlertSummary {
            label: format!(
                "{short_name} {} {remaining:.0}%",
                window_short_label(window)
            ),
            tooltip: tooltip.join("\n"),
            severity: quota_severity(remaining),
            gauge: QuotaGauge::window(&short_name, &window_short_label(window), Some(remaining)),
        });
    }

    summarize_provider_credits(provider)
}

fn summarize_quota_selection(
    providers: &[ProviderUsage],
    now_unix_seconds: i64,
    key: &str,
) -> Option<QuotaAlertSummary> {
    let (provider_id, selector) = key.trim().split_once("::")?;
    let provider = providers
        .iter()
        .find(|provider| provider.id.eq_ignore_ascii_case(provider_id.trim()))?;
    if provider.disabled || provider.status != "available" {
        return None;
    }
    match selector.trim() {
        "auto" | "*" => summarize_single_provider(provider, now_unix_seconds),
        "credits" => summarize_provider_credits(provider),
        selector if selector.starts_with("window::") => {
            let wanted = selector["window::".len()..].trim().to_lowercase();
            let window = provider
                .windows
                .iter()
                .find(|window| window.label.trim().to_lowercase() == wanted)
                .or_else(|| {
                    provider
                        .windows
                        .iter()
                        .find(|window| window.id.trim().to_lowercase() == wanted)
                })?;
            Some(summarize_window(provider, window, now_unix_seconds))
        }
        _ => None,
    }
}

pub fn summarize_quotas_list(
    providers: &[ProviderUsage],
    now_unix_seconds: i64,
    selected_windows: &[String],
    legacy_provider_ids: &[String],
) -> Vec<QuotaAlertSummary> {
    if !selected_windows.is_empty() {
        let mut out = Vec::new();
        for key in selected_windows {
            if let Some(summary) = summarize_quota_selection(providers, now_unix_seconds, key) {
                out.push(summary);
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    if !legacy_provider_ids.is_empty() {
        let mut out = Vec::new();
        for want_id in legacy_provider_ids {
            if let Some(provider) = providers
                .iter()
                .find(|provider| provider.id.eq_ignore_ascii_case(want_id))
            {
                if let Some(summary) = summarize_single_provider(provider, now_unix_seconds) {
                    out.push(summary);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    summarize_quotas(providers, now_unix_seconds)
        .into_iter()
        .collect()
}

pub fn summarize_quotas(
    providers: &[crate::subscription_usage::ProviderUsage],
    now_unix_seconds: i64,
) -> Option<QuotaAlertSummary> {
    let mut min_entry: Option<(f64, String, &QuotaWindow)> = None;
    let mut credits_entry: Option<(f64, String)> = None;
    let mut tip_lines: Vec<String> = Vec::new();

    for p in providers {
        if p.disabled || p.status != "available" {
            continue;
        }
        for w in &p.windows {
            if w.unavailable_reason.is_some() {
                continue;
            }
            let Some(raw_rem) = w.remaining_percent.filter(|v| v.is_finite()) else {
                continue;
            };
            let expired = w
                .resets_at_unix_seconds
                .is_some_and(|r| r <= now_unix_seconds);
            let rem = if expired {
                100.0
            } else {
                raw_rem.clamp(0.0, 100.0)
            };
            tip_lines.push(format!("{} ({}): {:.0}%", p.provider, w.label, rem));
            if min_entry.as_ref().is_none_or(|(best, _, _)| rem < *best) {
                min_entry = Some((rem, p.provider.clone(), w));
            }
        }

        if p.windows.is_empty() {
            if let Some(credits) = p.credits_remaining.filter(|v| v.is_finite() && *v >= 0.0) {
                tip_lines.push(format!("{}: ${credits:.2}", p.provider));
                if credits_entry
                    .as_ref()
                    .is_none_or(|(best, _)| credits < *best)
                {
                    credits_entry = Some((credits, p.provider.clone()));
                }
            }
        }
    }

    if let Some((rem, provider_name, window)) = min_entry {
        let severity = if rem <= 0.5 {
            2
        } else if rem <= 20.0 {
            1
        } else {
            0
        };
        let short_name: String = provider_name
            .split_whitespace()
            .next()
            .unwrap_or("IA")
            .chars()
            .take(10)
            .collect();
        let label = if severity > 0 {
            format!("{short_name} {:.0}%", rem)
        } else {
            format!("IA {:.0}%", rem)
        };
        return Some(QuotaAlertSummary {
            label,
            tooltip: tip_lines.join("\n"),
            severity,
            gauge: QuotaGauge::window(&short_name, &window_short_label(window), Some(rem)),
        });
    }

    if let Some((credits, provider_name)) = credits_entry {
        let severity = if credits <= 0.01 {
            2
        } else if credits < 1.0 {
            1
        } else {
            0
        };
        let short_name: String = provider_name
            .split_whitespace()
            .next()
            .unwrap_or("IA")
            .chars()
            .take(10)
            .collect();
        return Some(QuotaAlertSummary {
            label: format!("{short_name} ${credits:.2}"),
            tooltip: tip_lines.join("\n"),
            severity,
            gauge: QuotaGauge::credits(&short_name, credits),
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_device(
        id: &str,
        name: &str,
        percent: Option<u8>,
        connected: bool,
    ) -> PeripheralBatteryDevice {
        PeripheralBatteryDevice {
            id: id.into(),
            name: name.into(),
            hardware_name: None,
            custom_name: None,
            kind: PeripheralKind::Mouse,
            transport: crate::peripheral_battery::PeripheralTransport::Sysfs,
            connected,
            charging: None,
            battery_percent: crate::performance::Capability {
                value: percent,
                unavailable_reason: None,
            },
            source: "sysfs".into(),
        }
    }

    #[test]
    fn peripherals_default_to_lowest_connected_reading_and_respect_selection() {
        let devices = vec![
            make_device("a", "Logitech MX Master 3S", Some(64), true),
            make_device("b", "Teclado", Some(18), true),
            make_device("c", "Fone", None, true),
            make_device("d", "Controle", Some(5), false),
        ];
        let auto = summarize_peripherals(&devices, &[]);
        assert_eq!(auto.len(), 1);
        assert_eq!(auto[0].label, "Teclado 18%");
        assert!(auto[0].low_battery);
        assert!(auto[0].tooltip.contains("Logitech MX Master 3S: 64%"));

        let chosen = summarize_peripherals(&devices, &["a".into(), "c".into()]);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].label, "Logitech MX… 64%");
        assert!(!chosen[0].low_battery);

        assert!(summarize_peripherals(&[], &[]).is_empty());
    }

    fn make_window(id: &str, label: &str, minutes: u64, remaining: f64) -> QuotaWindow {
        QuotaWindow {
            id: id.into(),
            label: label.into(),
            used_percent: Some(100.0 - remaining),
            remaining_percent: Some(remaining),
            window_minutes: Some(minutes),
            resets_at_unix_seconds: Some(2_000_000),
            reset_description: None,
            unavailable_reason: None,
        }
    }

    fn make_provider(id: &str, name: &str, rem: f64) -> ProviderUsage {
        ProviderUsage {
            id: id.into(),
            provider: name.into(),
            subtitle: String::new(),
            plan: None,
            environment: None,
            status: "available".into(),
            windows: vec![QuotaWindow {
                id: "5h".into(),
                label: "5h".into(),
                used_percent: Some(100.0 - rem),
                remaining_percent: Some(rem),
                window_minutes: Some(300),
                resets_at_unix_seconds: Some(2_000_000),
                reset_description: None,
                unavailable_reason: None,
            }],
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

    #[test]
    fn summarize_quotas_highlights_low_and_exhausted_without_fake_data() {
        assert!(summarize_quotas(&[], 1_000_000).is_none());

        let healthy = summarize_quotas(&[make_provider("claude", "Claude", 65.0)], 1_000_000)
            .expect("quota disponível");
        assert_eq!(healthy.severity, 0);
        assert_eq!(healthy.label, "IA 65%");

        let low = summarize_quotas(
            &[
                make_provider("claude", "Claude", 65.0),
                make_provider("codex", "Codex", 14.0),
            ],
            1_000_000,
        )
        .expect("alerta laranja");
        assert_eq!(low.severity, 1);
        assert_eq!(low.label, "Codex 14%");

        let exhausted = summarize_quotas(&[make_provider("codex", "Codex", 0.0)], 1_000_000)
            .expect("alerta crítico");
        assert_eq!(exhausted.severity, 2);
        assert_eq!(exhausted.label, "Codex 0%");
    }

    #[test]
    fn dock_mostra_as_duas_cotas_mais_apertadas_e_respeita_as_fixadas() {
        let providers = [
            make_provider("claude", "Claude", 65.0),
            make_provider("codex", "Codex", 12.0),
            make_provider("antigravity", "Antigravity", 40.0),
        ];
        let auto = summarize_dock_quotas(&providers, 1_000_000, &[], &[]);
        let percents: Vec<_> = auto.iter().map(|r| r.gauge.remaining_percent).collect();
        assert_eq!(percents, vec![Some(12.0), Some(40.0)]);
        assert_eq!(auto[0].severity, 1);
        assert!(auto[1].gauge.name.starts_with("Antigr… "));

        let pinned = summarize_dock_quotas(&providers, 1_000_000, &["claude::auto".into()], &[]);
        assert_eq!(pinned.len(), 1);
        assert_eq!(pinned[0].gauge.value, "65%");
        assert!(summarize_dock_quotas(&[], 1_000_000, &[], &[]).is_empty());
    }

    #[test]
    fn dica_da_dock_declara_a_idade_da_leitura() {
        assert_eq!(dock_quotas_tooltip(&[], None), "Cotas de IA: sem leitura");
        let row = QuotaAlertSummary {
            gauge: QuotaGauge::window("Claude", "5h", Some(42.0)),
            ..QuotaAlertSummary::default()
        };
        let rows = [row];
        assert_eq!(dock_quotas_tooltip(&rows, Some(3)), "Claude 5h 42%");
        assert_eq!(
            dock_quotas_tooltip(&rows, Some(130)),
            "Claude 5h 42% · há 2 h"
        );
        assert_eq!(QuotaGauge::window("X", "5h", None).value, "—");
    }

    fn quota_providers() -> Vec<ProviderUsage> {
        let mut claude = make_provider("claude", "Claude Code", 65.0);
        claude.windows = vec![
            make_window("session", "Sessão", 300, 65.0),
            make_window("weekly", "Semanal", 10_080, 42.0),
        ];
        let mut opencode = make_provider("opencode-go", "OpenCode Go", 82.0);
        opencode.plan = Some("Go · $10/mês".into());
        opencode.windows = vec![
            make_window("rolling-0", "Janela atual (5h)", 300, 82.0),
            make_window("weekly-1", "Semanal", 10_080, 60.0),
            make_window("monthly-2", "Mensal", 43_200, 30.0),
        ];
        let mut openrouter = make_provider("openrouter", "OpenRouter", 0.0);
        openrouter.windows.clear();
        openrouter.credits_remaining = Some(12.5);
        vec![claude, opencode, openrouter]
    }

    #[test]
    fn selected_windows_show_provider_duration_and_remaining_percent() {
        let providers = quota_providers();
        let summaries = summarize_quotas_list(
            &providers,
            1_000_000,
            &[
                "claude::window::semanal".into(),
                "opencode-go::window::mensal".into(),
            ],
            &[],
        );
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].label, "Claude 7d 42%");
        assert_eq!(summaries[0].severity, 0);
        assert_eq!(summaries[1].label, "OpenCode 30d 30%");
        assert!(summaries[1].tooltip.contains("Plano: Go · $10/mês"));
    }

    #[test]
    fn named_windows_keep_their_name_in_chip() {
        let mut claude = make_provider("claude", "Claude Code", 65.0);
        claude.windows = vec![
            make_window("sonnet", "Sonnet", 10_080, 42.0),
            make_window("opus", "Opus", 10_080, 30.0),
        ];
        let summaries = summarize_quotas_list(
            &[claude],
            1_000_000,
            &[
                "claude::window::sonnet".into(),
                "claude::window::opus".into(),
            ],
            &[],
        );
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].label, "Claude Sonnet 7d 42%");
        assert_eq!(summaries[1].label, "Claude Opus 7d 30%");
    }

    #[test]
    fn provider_auto_uses_lowest_window_and_credits_keep_dollar_label() {
        let providers = quota_providers();
        let summaries = summarize_quotas_list(
            &providers,
            1_000_000,
            &["claude::auto".into(), "openrouter::credits".into()],
            &[],
        );
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].label, "Claude 7d 42%");
        assert_eq!(summaries[1].label, "OpenRouter $12.50");
        assert_eq!(summaries[1].severity, 0);
    }

    #[test]
    fn legacy_provider_selection_still_works_when_windows_are_empty() {
        let providers = quota_providers();
        let summaries = summarize_quotas_list(&providers, 1_000_000, &[], &["claude".into()]);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].label, "Claude 7d 42%");
    }

    #[test]
    fn unavailable_selected_window_is_shown_without_fake_zero() {
        let mut claude = make_provider("claude", "Claude Code", 65.0);
        claude.windows = vec![QuotaWindow {
            id: "weekly".into(),
            label: "Semanal".into(),
            used_percent: None,
            remaining_percent: None,
            window_minutes: Some(10_080),
            resets_at_unix_seconds: None,
            reset_description: None,
            unavailable_reason: Some("O provedor não informou esta janela.".into()),
        }];
        let summaries = summarize_quotas_list(
            &[claude],
            1_000_000,
            &["claude::window::semanal".into()],
            &[],
        );
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].label, "Claude 7d —");
        assert_eq!(summaries[0].severity, 0);
        assert!(summaries[0].tooltip.contains("não informou"));
    }
}
