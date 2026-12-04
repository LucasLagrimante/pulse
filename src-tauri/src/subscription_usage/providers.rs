//! Provedores Claude, Antigravity, OpenRouter e OpenCode Go.

use super::*;

pub(super) fn parse_claude_credential(value: &Value) -> Option<OAuthCredential> {
    let oauth = value
        .get("claudeAiOauth")
        .or_else(|| value.get("claude_ai_oauth"))
        .unwrap_or(value);
    let access_token = oauth
        .get("accessToken")
        .or_else(|| oauth.get("access_token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?
        .to_owned();
    let plan = oauth
        .get("subscriptionType")
        .or_else(|| oauth.get("subscription_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Some(OAuthCredential {
        access_token,
        refresh_token: oauth
            .get("refreshToken")
            .or_else(|| oauth.get("refresh_token"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        plan,
        expires_at_unix_ms: parse_expiry_ms(
            oauth.get("expiresAt").or_else(|| oauth.get("expires_at")),
        ),
    })
}

pub(super) fn load_json_file(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()
}

pub(super) fn choose_oauth_credential(
    mut credentials: Vec<OAuthCredential>,
) -> Option<OAuthCredential> {
    if let Some(credential) = credentials
        .iter()
        .find(|credential| !credential_expired(credential.expires_at_unix_ms))
    {
        return Some(credential.clone());
    }
    credentials.sort_by_key(|credential| credential.expires_at_unix_ms.unwrap_or(0));
    credentials.pop()
}

pub(super) fn claude_credentials() -> Option<OAuthCredential> {
    let mut paths = Vec::new();
    if let Some(home) = env::var_os("USERPROFILE") {
        paths.push(
            PathBuf::from(home)
                .join(".claude")
                .join(".credentials.json"),
        );
    }
    if let Some(home) = env::var_os("HOME") {
        paths.push(
            PathBuf::from(home)
                .join(".claude")
                .join(".credentials.json"),
        );
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = env::var_os("CLAUDE_CONFIG_DIR").filter(|value| !value.is_empty()) {
            paths.push(PathBuf::from(dir).join(".credentials.json"));
        }
        if let Some(config_dir) = dirs::config_dir() {
            paths.push(config_dir.join("claude").join(".credentials.json"));
        }
    }
    paths.extend(wsl_file_candidates(".claude/.credentials.json"));
    if let Some(token) = env::var("CLAUDE_CODE_OAUTH_TOKEN")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        return Some(OAuthCredential {
            access_token: token,
            refresh_token: None,
            plan: None,
            expires_at_unix_ms: None,
        });
    }
    let credentials = paths
        .iter()
        .filter_map(|path| load_json_file(path).and_then(|value| parse_claude_credential(&value)))
        .collect::<Vec<_>>();
    choose_oauth_credential(credentials)
}

pub(super) fn claude_unavailable_reason(
    credential: &OAuthCredential,
    status: StatusCode,
) -> String {
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
        || credential_expired(credential.expires_at_unix_ms)
    {
        if credential.refresh_token.is_some() {
            return "O access token local expirou; abra o Claude Code para renovar a sessão e atualize as cotas.".into();
        }
        return "A credencial local expirou; autentique novamente no Claude Code.".into();
    }
    format!(
        "A fonte oficial recusou a consulta (HTTP {}).",
        status.as_u16()
    )
}

pub(super) fn cli_percent(line: &str) -> Option<f64> {
    let captures = Regex::new(r"(?i)(\d+(?:[.,]\d+)?)\s*%")
        .ok()?
        .captures(line)?;
    captures
        .get(1)
        .and_then(|value| value.as_str().replace(',', ".").parse::<f64>().ok())
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 100.0))
}

pub(super) fn cli_reset_description(line: &str) -> Option<String> {
    line.split_once('·')
        .map(|(_, reset)| reset.trim().to_owned())
        .filter(|reset| !reset.is_empty())
}

/// Converte o reset textual do `claude /usage` ("resets Nov 4, 3pm (America/Sao_Paulo)",
/// "resets 3:30pm (UTC)") em timestamp. O CLI omite o ano e às vezes a data; o fuso
/// informado é o local da máquina (o mesmo do Windows), exceto quando vem "UTC".
pub(super) fn parse_cli_reset_at<Tz: TimeZone>(
    description: &str,
    now: DateTime<Tz>,
) -> Option<i64> {
    let captures = Regex::new(
        r"(?i)resets\s+(?:(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+(\d{1,2}),?\s+)?(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)?",
    )
    .ok()?
    .captures(description)?;
    let mut hour: u32 = captures.get(3)?.as_str().parse().ok()?;
    let minute: u32 = captures
        .get(4)
        .map_or(Some(0), |m| m.as_str().parse().ok())?;
    match captures
        .get(5)
        .map(|m| m.as_str().to_ascii_lowercase())
        .as_deref()
    {
        Some("pm") if hour < 12 => hour += 12,
        Some("am") if hour == 12 => hour = 0,
        Some(_) if hour > 12 => return None,
        _ => {}
    }
    let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
    let today = now.date_naive();
    let date = match (captures.get(1), captures.get(2)) {
        (Some(month), Some(day)) => {
            const MONTHS: [&str; 12] = [
                "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
            ];
            let month = MONTHS
                .iter()
                .position(|name| month.as_str().eq_ignore_ascii_case(name))?
                as u32
                + 1;
            let day: u32 = day.as_str().parse().ok()?;
            let candidate = NaiveDate::from_ymd_opt(today.year(), month, day)?;
            // Sem ano no texto: reset em janeiro lido em dezembro pertence ao ano seguinte.
            if candidate < today - chrono::Duration::days(180) {
                NaiveDate::from_ymd_opt(today.year() + 1, month, day)?
            } else {
                candidate
            }
        }
        _ => today,
    };
    let reset = |date: NaiveDate| -> Option<i64> {
        let naive = date.and_time(time);
        if description.to_ascii_lowercase().contains("(utc)") {
            Some(naive.and_utc().timestamp())
        } else {
            now.timezone()
                .from_local_datetime(&naive)
                .earliest()
                .map(|dt| dt.timestamp())
        }
    };
    let at = reset(date)?;
    // Só horário ("resets 3pm") já passado hoje significa amanhã.
    if captures.get(1).is_none() && at <= now.timestamp() {
        return reset(date.succ_opt()?);
    }
    Some(at)
}

pub(super) fn parse_claude_cli_usage(raw: &str) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();
    for line in strip_terminal(raw).lines() {
        let normalized = line.to_ascii_lowercase();
        let (id, label, minutes) = if normalized.contains("current session:") {
            ("session", "Sessão", 300)
        } else if normalized.contains("current week") {
            ("weekly", "Semanal", 10080)
        } else {
            continue;
        };
        let Some(used) = cli_percent(line) else {
            continue;
        };
        if windows.iter().any(|window: &QuotaWindow| window.id == id) {
            continue;
        }
        windows.push(QuotaWindow {
            id: id.into(),
            label: label.into(),
            used_percent: Some(used),
            remaining_percent: Some((100.0 - used).clamp(0.0, 100.0)),
            window_minutes: Some(minutes),
            resets_at_unix_seconds: cli_reset_description(line)
                .and_then(|reset| parse_cli_reset_at(&reset, Local::now())),
            reset_description: cli_reset_description(line),
            unavailable_reason: None,
        });
    }
    windows
}

/// Classifica a coluna de limite do `agy /usage` pela duração da janela.
/// Aceita tanto `Weekly Limit Remaining` quanto o formato novo dos modelos
/// premium (`Gemini 4 Argon Weekly Limit`, sem a palavra "Remaining").
pub(super) fn antigravity_window_kind(kind: &str) -> Option<(&'static str, u64)> {
    let normalized = kind.to_ascii_lowercase();
    if normalized.contains("weekly") {
        Some(("Semanal", 10080))
    } else if normalized.contains("five hour") || normalized.contains("5 hour") {
        Some(("5 horas", 300))
    } else {
        None
    }
}

/// Separa uma linha do `agy /usage` em (modelo, tipo de limite, percentual, reset).
/// A saída usa TAB entre colunas; sem TAB, cai no fatiamento por espaço
/// ancorado no primeiro campo terminado em `%`.
pub(super) fn split_antigravity_line(
    line: &str,
) -> Option<(String, String, String, Option<String>)> {
    if line.contains('\t') {
        let fields = line
            .split('\t')
            .map(str::trim)
            .filter(|field| !field.is_empty())
            .collect::<Vec<_>>();
        let percent_index = fields.iter().position(|field| field.ends_with('%'))?;
        if percent_index < 2 {
            return None;
        }
        return Some((
            fields[0].to_owned(),
            fields[1..percent_index].join(" "),
            fields[percent_index].to_owned(),
            fields
                .get(percent_index + 1)
                .map(|value| (*value).to_owned()),
        ));
    }
    let fields = line.split_whitespace().collect::<Vec<_>>();
    let percent_index = fields.iter().position(|field| field.ends_with('%'))?;
    let lower = fields[..percent_index]
        .iter()
        .map(|field| field.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let kind_start = lower
        .iter()
        .position(|field| field == "weekly")
        .or_else(|| {
            lower
                .windows(2)
                .position(|pair| pair[0] == "five" && pair[1] == "hour")
        })?;
    if kind_start == 0 {
        return None;
    }
    Some((
        fields[..kind_start].join(" "),
        fields[kind_start..percent_index].join(" "),
        fields[percent_index].to_owned(),
        fields
            .get(percent_index + 1)
            .map(|value| (*value).to_owned()),
    ))
}

pub(super) fn parse_antigravity_cli_usage(raw: &str) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();
    for line in strip_terminal(raw).lines() {
        let Some((model, kind, percent, reset)) = split_antigravity_line(line) else {
            continue;
        };
        let Some((label, minutes)) = antigravity_window_kind(&kind) else {
            continue;
        };
        // O nome do modelo pode se repetir na coluna do limite
        // ("Gemini 4 Argon Weekly Limit"); o rótulo usa só a coluna do modelo.
        let model = model.trim();
        if model.is_empty() {
            continue;
        }
        let Some(remaining) = percent
            .strip_suffix('%')
            .and_then(|value| value.replace(',', ".").parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 100.0))
        else {
            continue;
        };
        let reset = reset
            .as_deref()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|date| date.timestamp());
        let expired = reset.is_some_and(|reset| reset * 1000 <= now_unix_ms());
        let (used, rem, desc) = if expired {
            (Some(0.0), Some(100.0), Some("Ciclo renovado".into()))
        } else {
            (Some(100.0 - remaining), Some(remaining), None)
        };
        // Id posicional preservado: o histórico de 30 dias é indexado por ele.
        windows.push(QuotaWindow {
            id: format!("agy-{}", windows.len()),
            label: format!("{model} · {label}"),
            used_percent: used,
            remaining_percent: rem,
            window_minutes: Some(minutes),
            resets_at_unix_seconds: reset,
            reset_description: desc,
            unavailable_reason: None,
        });
    }
    windows
}

pub(super) fn query_claude_from_wsl_cli() -> Option<ProviderUsage> {
    if !wsl_has_file(".claude/.credentials.json") {
        return None;
    }
    let (distro, output) = wsl_cli_output("claude -p '/usage' --output-format text")?;
    let windows = parse_claude_cli_usage(&output);
    if windows.is_empty() {
        return None;
    }
    Some(ProviderUsage {
        id: "claude".into(),
        provider: "Claude Code".into(),
        subtitle: "Assinatura Anthropic".into(),
        plan: claude_credentials().and_then(|credential| credential.plan),
        environment: Some(format!("WSL {distro} · Claude Code local")),
        status: "available".into(),
        windows,
        credits_remaining: None,
        credits_total: None,
        credits_used: None,
        reset_credits_available: None,
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: "Claude Code CLI · /usage".into(),
        unavailable_reason: None,
        disabled: false,
    })
}

pub(super) fn query_antigravity_from_wsl_cli() -> Option<ProviderUsage> {
    if !wsl_has_file(".gemini/antigravity-cli/antigravity-oauth-token") {
        return None;
    }
    let (distro, output) = wsl_cli_output("agy -p '/usage' --output-format text")?;
    let windows = parse_antigravity_cli_usage(&output);
    if windows.is_empty() {
        return None;
    }
    Some(ProviderUsage {
        id: "antigravity".into(),
        provider: "Antigravity".into(),
        subtitle: "Google AI Pro".into(),
        plan: None,
        environment: Some(format!("WSL {distro} · agy local")),
        status: "available".into(),
        windows,
        credits_remaining: None,
        credits_total: None,
        credits_used: None,
        reset_credits_available: None,
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: "Antigravity CLI · /usage".into(),
        unavailable_reason: None,
        disabled: false,
    })
}

pub(super) fn http_client() -> Result<Client, String> {
    // Single-client: reqwest::Client já é um pool Arc internamente; construir
    // um por chamada recriava pools de conexão e TLS a cada scan. O clone aqui
    // é barato (Arc) e preserva os mesmos timeouts em todas as chamadas.
    static HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(client) = HTTP_CLIENT.get() {
        return Ok(client.clone());
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|_| "cliente HTTP indisponível".to_owned())?;
    let _ = HTTP_CLIENT.set(client.clone());
    Ok(client)
}

pub(super) const CLAUDE_OAUTH_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";

pub(super) fn parse_claude_oauth_windows(body: &Value, now_ms: i64) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();
    for (id, label, key, minutes) in [
        ("session", "Sessão", "five_hour", 300),
        ("weekly", "Semanal", "seven_day", 10080),
        ("sonnet", "Sonnet", "seven_day_sonnet", 10080),
        ("opus", "Opus", "seven_day_opus", 10080),
    ] {
        if let Some(value) = body.get(key).and_then(Value::as_object) {
            if let Some(used) = number(value.get("utilization")) {
                let resets_at = parse_reset(value.get("resets_at"));
                let expired = resets_at.is_some_and(|reset| reset * 1000 <= now_ms);
                let (used, rem, desc) = if expired {
                    (Some(0.0), Some(100.0), Some("Ciclo renovado".into()))
                } else {
                    (
                        Some(used.clamp(0.0, 100.0)),
                        Some((100.0 - used).clamp(0.0, 100.0)),
                        None,
                    )
                };
                windows.push(QuotaWindow {
                    id: id.into(),
                    label: label.into(),
                    used_percent: used,
                    remaining_percent: rem,
                    window_minutes: Some(minutes),
                    resets_at_unix_seconds: resets_at,
                    reset_description: desc,
                    unavailable_reason: None,
                });
            }
        }
    }
    windows
}

pub(super) fn query_claude() -> ProviderUsage {
    if let Some(usage) = query_claude_from_wsl_cli() {
        return usage;
    }
    let source = "Anthropic OAuth · /api/oauth/usage";
    let Some(credentials) = claude_credentials() else {
        return unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            source,
            if cfg!(windows) {
                "Credencial local não encontrada no Windows nem nas distros WSL."
            } else {
                // TODO(macos): o Claude Code guarda a credencial no Keychain; validar em hardware.
                "Credencial local não encontrada em ~/.claude/.credentials.json nem em CLAUDE_CODE_OAUTH_TOKEN."
            },
        );
    };
    let Ok(client) = http_client() else {
        return unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            source,
            "Cliente HTTP indisponível.",
        );
    };
    let response = client
        .get(CLAUDE_OAUTH_USAGE_URL)
        .bearer_auth(&credentials.access_token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("Accept", "application/json")
        .send();
    let Ok(response) = response else {
        return unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            source,
            "A fonte oficial não respondeu dentro do limite de 4s.",
        );
    };
    if !response.status().is_success() {
        let status = response.status();
        return unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            source,
            claude_unavailable_reason(&credentials, status),
        );
    }
    let Ok(body) = response.json::<Value>() else {
        return unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            source,
            "Resposta oficial inválida.",
        );
    };
    let windows = parse_claude_oauth_windows(&body, now_unix_ms());
    if windows.is_empty() {
        return unavailable_provider(
            "claude",
            "Claude Code",
            "Assinatura Anthropic",
            source,
            "A resposta não expôs janelas de assinatura.",
        );
    }
    let extra_usage = body.get("extra_usage").and_then(Value::as_object);
    let credits_used = extra_usage.and_then(|usage| {
        number(
            usage
                .get("used_credits")
                .or_else(|| usage.get("usedCredits")),
        )
    });
    let credits_total = extra_usage.and_then(|usage| {
        number(
            usage
                .get("total_credits")
                .or_else(|| usage.get("totalCredits")),
        )
    });
    let credits_remaining = match (credits_total, credits_used) {
        (Some(total), Some(used)) if total >= used => Some(total - used),
        (Some(total), None) => Some(total),
        _ => None,
    };
    ProviderUsage {
        id: "claude".into(),
        provider: "Claude Code".into(),
        subtitle: "Assinatura Anthropic".into(),
        plan: credentials.plan,
        environment: Some(
            if cfg!(windows) {
                "Windows/WSL · OAuth local"
            } else if cfg!(target_os = "macos") {
                "macOS · OAuth local"
            } else {
                "Linux · OAuth local"
            }
            .into(),
        ),
        status: "available".into(),
        windows,
        credits_remaining,
        credits_total,
        credits_used,
        reset_credits_available: None,
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: source.into(),
        unavailable_reason: None,
        disabled: false,
    }
}

pub(super) fn nested_string(value: &Value, keys: &[&str]) -> Option<String> {
    if let Some(object) = value.as_object() {
        for key in keys {
            if let Some(text) = object
                .get(*key)
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                return Some(text.trim().to_owned());
            }
        }
        for child in object.values() {
            if let Some(found) = nested_string(child, keys) {
                return Some(found);
            }
        }
    } else if let Some(items) = value.as_array() {
        for child in items {
            if let Some(found) = nested_string(child, keys) {
                return Some(found);
            }
        }
    }
    None
}

pub(super) fn nested_value<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    if let Some(object) = value.as_object() {
        for key in keys {
            if let Some(found) = object.get(*key) {
                return Some(found);
            }
        }
        for child in object.values() {
            if let Some(found) = nested_value(child, keys) {
                return Some(found);
            }
        }
    } else if let Some(items) = value.as_array() {
        for child in items {
            if let Some(found) = nested_value(child, keys) {
                return Some(found);
            }
        }
    }
    None
}

pub(super) fn parse_antigravity_credential(value: &Value) -> Option<OAuthCredential> {
    let access_token = value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            nested_string(
                value,
                &["access_token", "accessToken", "token", "bearerToken"],
            )
        })
        .or_else(|| nested_string(value, &["id_token", "idToken"]))?;
    Some(OAuthCredential {
        access_token,
        refresh_token: nested_string(value, &["refresh_token", "refreshToken"]),
        plan: None,
        expires_at_unix_ms: nested_value(
            value,
            &["expiry", "expiry_date", "expiresAt", "expires_at"],
        )
        .and_then(|value| parse_expiry_ms(Some(value))),
    })
}

pub(super) fn antigravity_credentials() -> Option<OAuthCredential> {
    let mut values = Vec::new();
    if let Some(value) = keyring_secret("gemini", "antigravity") {
        values.push(value);
    }
    let mut paths = Vec::new();
    if let Some(home) = env::var_os("USERPROFILE") {
        paths.push(
            PathBuf::from(home)
                .join(".gemini")
                .join("antigravity-cli")
                .join("antigravity-oauth-token"),
        );
    }
    if let Some(home) = env::var_os("HOME") {
        paths.push(
            PathBuf::from(home)
                .join(".gemini")
                .join("antigravity-cli")
                .join("antigravity-oauth-token"),
        );
    }
    #[cfg(not(windows))]
    if let Some(config_dir) = dirs::config_dir() {
        paths.push(
            config_dir
                .join("gemini")
                .join("antigravity-cli")
                .join("antigravity-oauth-token"),
        );
    }
    paths.extend(wsl_file_candidates(
        ".gemini/antigravity-cli/antigravity-oauth-token",
    ));
    values.extend(paths.iter().filter_map(|path| load_json_file(path)));
    choose_oauth_credential(
        values
            .iter()
            .filter_map(parse_antigravity_credential)
            .collect(),
    )
}

pub(super) fn collect_antigravity_windows(
    value: &Value,
    output: &mut Vec<QuotaWindow>,
    path: &str,
) {
    if let Some(object) = value.as_object() {
        if let Some(fraction) = number(object.get("remainingFraction")) {
            let label = object
                .get("modelId")
                .or_else(|| object.get("label"))
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(path);
            output.push(quota_from_remaining(
                &format!("agy-{}", output.len()),
                label,
                fraction * 100.0,
                parse_reset(object.get("resetTime")),
            ));
        }
        for (key, child) in object {
            collect_antigravity_windows(child, output, key);
        }
    } else if let Some(items) = value.as_array() {
        for child in items {
            collect_antigravity_windows(child, output, path);
        }
    }
}

#[allow(clippy::possible_missing_else)]
pub(super) fn query_antigravity() -> ProviderUsage {
    if let Some(usage) = query_antigravity_from_wsl_cli() {
        return usage;
    }
    let source = "Google Cloud Code · retrieveUserQuotaSummary";
    let Some(credentials) = antigravity_credentials() else {
        return unavailable_provider(
            "antigravity",
            "Antigravity",
            "Google AI Pro",
            source,
            if cfg!(windows) {
                "Credencial local não encontrada no Credential Manager nem nas distros WSL."
            } else {
                "Credencial local não encontrada no chaveiro do sistema nem em ~/.gemini/antigravity-cli."
            },
        );
    };
    let Ok(client) = http_client() else {
        return unavailable_provider(
            "antigravity",
            "Antigravity",
            "Google AI Pro",
            source,
            "Cliente HTTP indisponível.",
        );
    };
    let mut token = credentials.access_token.clone();
    let mut refreshed = false;
    let mut body = None;
    'bases: for base in [
        "https://daily-cloudcode-pa.googleapis.com",
        "https://cloudcode-pa.googleapis.com",
    ] {
        let response = client
            .post(format!("{base}/v1internal:retrieveUserQuotaSummary"))
            .bearer_auth(&token)
            .header("User-Agent", "antigravity")
            .json(&json!({}))
            .send();
        let Ok(response) = response else {
            continue;
        };
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            if !refreshed {
                if let Some(refresh) = credentials
                    .refresh_token
                    .as_deref()
                    .and_then(|value| refresh_google_token(&client, value))
                {
                    token = refresh;
                    refreshed = true;
                    continue 'bases;
                }
            }
            return unavailable_provider(
                "antigravity",
                "Antigravity",
                "Google AI Pro",
                source,
                if credentials.refresh_token.is_some() && !google_refresh_configured() {
                    if cfg!(windows) {
                        "O login local foi encontrado, mas o access token expirou; abra o Antigravity/agy no WSL para renovar a sessão e atualize as cotas."
                    } else {
                        "O login local foi encontrado, mas o access token expirou; abra o Antigravity/agy para renovar a sessão e atualize as cotas."
                    }
                } else {
                    "A credencial local expirou; abra o Antigravity/agy para autenticar novamente."
                },
            );
        }
        if response.status().is_success() {
            if let Ok(value) = response.json::<Value>() {
                body = Some(value);
                break;
            }
        }
    }
    let Some(body) = body else {
        return unavailable_provider(
            "antigravity",
            "Antigravity",
            "Google AI Pro",
            source,
            "A fonte oficial não respondeu dentro do limite de 4s.",
        );
    };
    let mut windows = Vec::new();
    collect_antigravity_windows(&body, &mut windows, "Modelo");
    windows.sort_by(|a, b| {
        a.remaining_percent
            .unwrap_or(100.0)
            .partial_cmp(&b.remaining_percent.unwrap_or(100.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    windows.truncate(6);
    if windows.is_empty() {
        return unavailable_provider(
            "antigravity",
            "Antigravity",
            "Google AI Pro",
            source,
            "A resposta não expôs uma cota confirmada.",
        );
    }
    ProviderUsage {
        id: "antigravity".into(),
        provider: "Antigravity".into(),
        subtitle: "Google AI Pro".into(),
        plan: nested_string(&body, &["name", "displayName"]),
        environment: Some(
            if cfg!(windows) {
                "Windows/WSL · OAuth local"
            } else if cfg!(target_os = "macos") {
                "macOS · OAuth local"
            } else {
                "Linux · OAuth local"
            }
            .into(),
        ),
        status: "available".into(),
        windows,
        credits_remaining: None,
        credits_total: None,
        credits_used: None,
        reset_credits_available: None,
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: source.into(),
        unavailable_reason: None,
        disabled: false,
    }
}

pub(super) fn refresh_google_token(client: &Client, refresh_token: &str) -> Option<String> {
    let client_secret = env::var("GOOGLE_CLIENT_SECRET").ok()?;
    let client_id = env::var("GOOGLE_CLIENT_ID").ok()?;
    let response = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response
        .json::<Value>()
        .ok()?
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

pub(super) fn google_refresh_configured() -> bool {
    env::var("GOOGLE_CLIENT_ID")
        .ok()
        .is_some_and(|value| !value.trim().is_empty())
        && env::var("GOOGLE_CLIENT_SECRET")
            .ok()
            .is_some_and(|value| !value.trim().is_empty())
}

pub(super) fn keyring_secret(service: &str, account: &str) -> Option<Value> {
    let entry = keyring::Entry::new(service, account).ok()?;
    let raw = entry.get_password().ok()?;
    let raw = raw.trim();
    let decoded = raw.strip_prefix("go-keyring-base64:").and_then(|encoded| {
        BASE64
            .decode(encoded)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    });
    let text = decoded.as_deref().unwrap_or(raw);
    serde_json::from_str(text)
        .ok()
        .or_else(|| Some(Value::String(text.to_owned())))
}
pub(crate) fn openrouter_key() -> Option<String> {
    keyring::Entry::new(OPENROUTER_SERVICE, OPENROUTER_ACCOUNT)
        .ok()?
        .get_password()
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

pub(super) fn opencode_go_key() -> Option<String> {
    keyring::Entry::new(OPENCODE_GO_SERVICE, OPENCODE_GO_ACCOUNT)
        .ok()?
        .get_password()
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

pub(super) fn query_opencode_go() -> ProviderUsage {
    let source = "OpenCode Go API · /zen/go/v1/usage";
    let Some(key) = opencode_go_key() else {
        return unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            source,
            "Chave não configurada. Informe uma chave nas configurações de Cotas de IA para consultar a cota do OpenCode Go.",
        );
    };
    let Ok(client) = http_client() else {
        return unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            source,
            "Cliente HTTP indisponível.",
        );
    };
    let response = client
        .get("https://opencode.ai/zen/go/v1/usage")
        .bearer_auth(key)
        .header("Accept", "application/json")
        .header("x-opencode-session", "pulse")
        .send();
    let Ok(response) = response else {
        return unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            source,
            "A fonte oficial não respondeu dentro do limite de 4s.",
        );
    };
    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        return unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            source,
            "A chave OpenCode Go foi recusada.",
        );
    }
    let Ok(body) = response.json::<Value>() else {
        return unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            source,
            "Resposta oficial inválida.",
        );
    };
    let usage = body.get("usage").unwrap_or(&body);
    let mut windows = Vec::new();
    for (key, label, minutes, order) in [
        ("rolling", "Janela atual (5h)", 300u64, 0u8),
        ("weekly", "Semanal", 10080u64, 1u8),
        ("monthly", "Mensal", 43200u64, 2u8),
    ] {
        let Some(window) = usage.get(key) else {
            continue;
        };
        let used = percent(window.get("percent"));
        let Some(used) = used else { continue };
        let resets_at = parse_reset(window.get("resetsAt"));
        let expired = resets_at.is_some_and(|reset| reset * 1000 <= now_unix_ms());
        let (used, remaining, desc) = if expired {
            (Some(0.0), Some(100.0), Some("Ciclo renovado".into()))
        } else {
            (Some(used), Some((100.0 - used).clamp(0.0, 100.0)), None)
        };
        windows.push(QuotaWindow {
            id: format!("{key}-{order}"),
            label: label.into(),
            used_percent: used,
            remaining_percent: remaining,
            window_minutes: Some(minutes),
            resets_at_unix_seconds: resets_at,
            reset_description: desc,
            unavailable_reason: None,
        });
    }
    if windows.is_empty() {
        return unavailable_provider(
            "opencode-go",
            "OpenCode Go",
            "Assinatura de modelos Open (USD)",
            source,
            "A resposta não expôs uma cota confirmada.",
        );
    }
    ProviderUsage {
        id: "opencode-go".into(),
        provider: "OpenCode Go".into(),
        subtitle: "Assinatura de modelos Open (USD)".into(),
        plan: Some("Go · $10/mês".into()),
        environment: Some("HTTP oficial · chave no Credential Manager".into()),
        status: "available".into(),
        windows,
        credits_remaining: None,
        credits_total: None,
        credits_used: None,
        reset_credits_available: None,
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: source.into(),
        unavailable_reason: None,
        disabled: false,
    }
}

pub(super) fn query_openrouter() -> ProviderUsage {
    let source = "OpenRouter API · /api/v1/credits";
    let Some(key) = openrouter_key() else {
        return unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            source,
            "Chave não configurada. Informe uma chave nas configurações de Cotas de IA para consultar o saldo em dólares.",
        );
    };
    let Ok(client) = http_client() else {
        return unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            source,
            "Cliente HTTP indisponível.",
        );
    };
    let response = client
        .get("https://openrouter.ai/api/v1/credits")
        .bearer_auth(key)
        .header("Accept", "application/json")
        .send();
    let Ok(response) = response else {
        return unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            source,
            "A fonte oficial não respondeu dentro do limite de 4s.",
        );
    };
    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        return unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            source,
            "A chave OpenRouter foi recusada.",
        );
    }
    let Ok(body) = response.json::<Value>() else {
        return unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            source,
            "Resposta oficial inválida.",
        );
    };
    let data = body.get("data").unwrap_or(&body);
    let total = number(data.get("total_credits"));
    let used = number(data.get("total_usage"));
    let remaining = match (total, used) {
        (Some(total), Some(used)) if total >= used => Some(total - used),
        (Some(total), None) => Some(total),
        _ => None,
    };
    let Some(remaining) = remaining else {
        return unavailable_provider(
            "openrouter",
            "OpenRouter",
            "Saldo em Dólares (USD)",
            source,
            "A resposta não expôs o saldo em dólares.",
        );
    };
    ProviderUsage {
        id: "openrouter".into(),
        provider: "OpenRouter".into(),
        subtitle: "Saldo em Dólares (USD)".into(),
        plan: None,
        environment: Some("HTTP oficial · chave no Credential Manager".into()),
        status: "available".into(),
        windows: Vec::new(),
        credits_remaining: Some(remaining.max(0.0)),
        credits_total: total,
        credits_used: used,
        reset_credits_available: None,
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: source.into(),
        unavailable_reason: None,
        disabled: false,
    }
}
