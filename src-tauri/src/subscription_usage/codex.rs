//! Provedor Codex/ChatGPT: app-server, logs locais e API oficial.

use super::*;

pub(super) fn read_json_response(
    receiver: &mpsc::Receiver<Value>,
    request_id: i64,
    timeout: Duration,
) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining.min(Duration::from_millis(250))) {
            Ok(message) if message.get("id").and_then(Value::as_i64) == Some(request_id) => {
                if message.get("error").is_some() {
                    return Err("o app-server recusou a consulta".into());
                }
                return message
                    .get("result")
                    .cloned()
                    .ok_or_else(|| "resposta sem resultado".into());
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("o app-server encerrou antes de responder".into())
            }
        }
    }
    Err("tempo limite ao consultar o app-server".into())
}

pub(super) fn query_codex_app_server() -> Result<Value, String> {
    let executable = codex_executable().ok_or_else(|| "CLI não encontrada".to_string())?;
    let mut child = crate::process::hidden_command(executable.to_string_lossy().as_ref())
        .args(["-c", "service_tier=\"flex\"", "app-server"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "não foi possível iniciar o app-server".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "saída indisponível".to_string())?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(message) = serde_json::from_str::<Value>(&line) {
                let _ = sender.send(message);
            }
        }
    });
    let result = (|| {
        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| "entrada indisponível".to_string())?;
        writeln!(stdin, "{}", json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"pulse","version":env!("CARGO_PKG_VERSION")}}})).map_err(|_| "falha ao inicializar".to_string())?;
        stdin.flush().ok();
        read_json_response(&receiver, 1, Duration::from_secs(2))?;
        writeln!(
            stdin,
            "{}",
            json!({"id":2,"method":"account/rateLimits/read","params":null})
        )
        .map_err(|_| "falha ao solicitar".to_string())?;
        stdin.flush().ok();
        read_json_response(&receiver, 2, Duration::from_secs(3))
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

pub(super) fn codex_from_rate_limits(data: &Value, source: &str) -> Option<ProviderUsage> {
    let rate_limits = pick(
        data,
        &["rate_limits", "rateLimits", "rate_limit", "rateLimit"],
    )
    .unwrap_or(data);
    let primary = pick(rate_limits, &["primary", "primary_window", "primaryWindow"]);
    let secondary = pick(
        rate_limits,
        &["secondary", "secondary_window", "secondaryWindow"],
    );
    let mut windows = Vec::new();
    if let Some(window) = quota_from_used("session", "Sessão", primary) {
        windows.push(window);
    }
    if let Some(window) = quota_from_used("weekly", "Semanal", secondary) {
        windows.push(window);
    }
    if let Some(groups) = pick(
        data,
        &[
            "rate_limits_by_limit_id",
            "rateLimitsByLimitId",
            "additional_rate_limits",
            "additionalRateLimits",
        ],
    )
    .and_then(Value::as_object)
    {
        for (limit_id, value) in groups {
            if limit_id.eq_ignore_ascii_case("codex") {
                continue;
            }
            let name = pick(value, &["limit_name", "limitName"])
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(limit_id);
            if let Some(window) = quota_from_used(
                &format!("{limit_id}-session"),
                &format!("{name} · sessão"),
                pick(value, &["primary", "primary_window", "primaryWindow"]),
            ) {
                windows.push(window);
            }
            if let Some(window) = quota_from_used(
                &format!("{limit_id}-weekly"),
                &format!("{name} · semanal"),
                pick(value, &["secondary", "secondary_window", "secondaryWindow"]),
            ) {
                windows.push(window);
            }
        }
    }
    if windows.is_empty() {
        return None;
    }
    Some(ProviderUsage {
        id: "codex".into(),
        provider: "Codex".into(),
        subtitle: "ChatGPT".into(),
        plan: pick(data, &["plan_type", "planType"])
            .or_else(|| pick(rate_limits, &["plan_type", "planType"]))
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_owned),
        environment: Some(
            if cfg!(windows) {
                "Windows · assinatura única"
            } else if cfg!(target_os = "macos") {
                "macOS · assinatura única"
            } else {
                "Linux · assinatura única"
            }
            .into(),
        ),
        status: "available".into(),
        windows,
        credits_remaining: pick(rate_limits, &["credits"])
            .or_else(|| pick(data, &["credits"]))
            .and_then(|value| credits(Some(value))),
        credits_total: None,
        credits_used: None,
        reset_credits_available: pick(data, &["rate_limit_reset_credits", "rateLimitResetCredits"])
            .or_else(|| {
                pick(
                    rate_limits,
                    &["rate_limit_reset_credits", "rateLimitResetCredits"],
                )
            })
            .and_then(|value| pick(value, &["available_count", "availableCount"]))
            .and_then(Value::as_u64),
        sampled_at_unix_ms: Some(now_unix_ms()),
        source: source.into(),
        unavailable_reason: None,
        disabled: false,
    })
}

pub(super) fn codex_home() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("CODEX_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let home_codex = env::var_os(HOME_VAR).map(|home| PathBuf::from(home).join(".codex"));
    #[cfg(not(windows))]
    if home_codex.as_ref().is_none_or(|path| !path.exists()) {
        if let Some(xdg) = dirs::config_dir()
            .map(|dir| dir.join("codex"))
            .filter(|path| path.exists())
        {
            return Some(xdg);
        }
    }
    home_codex
}

pub(super) fn collect_jsonl_files(
    root: &Path,
    depth: usize,
    started: Instant,
    checked: &mut usize,
    output: &mut Vec<Candidate>,
) {
    if depth > MAX_DEPTH || *checked >= MAX_FILES_TOTAL || started.elapsed() >= MAX_SCAN_DURATION {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut entries = entries.flatten().collect::<Vec<_>>();
    entries.sort_by_key(|entry| {
        Reverse(
            entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH),
        )
    });
    for entry in entries {
        if *checked >= MAX_FILES_TOTAL || started.elapsed() >= MAX_SCAN_DURATION {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_jsonl_files(&entry.path(), depth + 1, started, checked, output);
            continue;
        }
        *checked += 1;
        if (*checked).is_multiple_of(15) {
            thread::yield_now();
        }
        if entry.path().extension().and_then(|v| v.to_str()) != Some("jsonl") {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        output.push(Candidate {
            path: entry.path(),
            modified,
        });
    }
}

pub(super) fn codex_from_local_logs() -> Option<ProviderUsage> {
    let home = codex_home()?;
    let started = Instant::now();
    let mut checked = 0;
    let mut candidates = Vec::new();
    for root in [home.join("sessions"), home.join("archived_sessions")] {
        collect_jsonl_files(&root, 0, started, &mut checked, &mut candidates);
    }
    candidates.sort_by_key(|candidate| Reverse(candidate.modified));
    for candidate in candidates.iter().take(FILES_TO_INSPECT) {
        let reader = BufReader::new(File::open(&candidate.path).ok()?);
        let mut latest = None;
        for line in reader.lines().map_while(Result::ok) {
            if !line.contains("\"rate_limits\"") {
                continue;
            }
            let Ok(document) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(rate_limits) = document.pointer("/payload/rate_limits") {
                latest = codex_from_rate_limits(rate_limits, "Último registro local do Codex");
            }
        }
        if let Some(mut usage) = latest {
            usage.sampled_at_unix_ms = candidate
                .modified
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|d| d.as_millis().min(i64::MAX as u128) as i64);
            return Some(usage);
        }
    }
    None
}

pub(super) fn codex_auth_credentials() -> Option<(String, Option<String>)> {
    let home = codex_home()?;
    let path = home.join("auth.json");
    let bytes = fs::read(path).ok()?;
    let value = serde_json::from_slice::<Value>(&bytes).ok()?;
    let tokens = value.get("tokens").unwrap_or(&value);
    let token = tokens
        .get("access_token")
        .or_else(|| tokens.get("accessToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())?;
    let account_id = tokens
        .get("account_id")
        .or_else(|| tokens.get("accountId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    Some((token.to_owned(), account_id))
}

pub(super) fn query_codex_official_api() -> Result<Value, String> {
    let (token, account_id) =
        codex_auth_credentials().ok_or_else(|| "auth.json não encontrada".to_string())?;
    let client = http_client().map_err(|e| format!("HTTP indisponível: {e}"))?;
    let mut request = client
        .get("https://chatgpt.com/backend-api/wham/usage")
        .bearer_auth(&token)
        .header("User-Agent", "codex")
        .header("Accept", "application/json");
    if let Some(ref acc_id) = account_id {
        request = request.header("ChatGPT-Account-Id", acc_id);
    }
    let response = request
        .send()
        .map_err(|e| format!("Erro de requisição: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    response
        .json::<Value>()
        .map_err(|e| format!("JSON inválido: {e}"))
}

pub(super) fn query_codex() -> ProviderUsage {
    // 1. Tentar primeiro o endpoint oficial ChatGPT wham/usage se houver auth.json válido (dados mais recentes)
    if let Ok(data) = query_codex_official_api() {
        if let Some(usage) =
            codex_from_rate_limits(&data, "ChatGPT oficial · /backend-api/wham/usage")
        {
            return usage;
        }
    }
    // 2. Tentar logs locais de sessões se houverem leituras ativas
    if let Some(local) = codex_from_local_logs() {
        return local;
    }
    // 3. Tentar codex app-server local
    match query_codex_app_server() {
        Ok(data) => codex_from_rate_limits(&data, "Codex app-server · account/rateLimits/read")
            .unwrap_or_else(|| {
                unavailable_provider(
                    "codex",
                    "Codex",
                    "ChatGPT",
                    "Codex app-server",
                    "A conta respondeu, mas não expôs cotas de assinatura.",
                )
            }),
        Err(error) => unavailable_provider(
            "codex",
            "Codex",
            "ChatGPT",
            "Codex app-server",
            format!("Leitura não confirmada: {error}."),
        ),
    }
}
