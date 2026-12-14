//! Cliente OpenRouter (chat completions com streaming SSE e tools).
//!
//! As regras de privacidade escolhidas pelo usuário viajam em todo pedido no
//! objeto `provider` (ZDR, coleta de dados negada, providers permitidos e
//! bloqueados). A chave vem do chaveiro e nunca é registrada em log.

use super::config::PrivacyConfig;
use super::secrets;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::time::Duration;

pub const ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";
pub const MAX_TOKENS: u32 = 600;

/// Objeto `provider` do OpenRouter a partir das preferências de privacidade.
pub fn provider_preferences(p: &PrivacyConfig) -> Value {
    let mut obj = serde_json::Map::new();
    if p.zero_data_retention {
        obj.insert("zdr".into(), Value::Bool(true));
    }
    obj.insert(
        "data_collection".into(),
        Value::String(
            if p.deny_data_collection {
                "deny"
            } else {
                "allow"
            }
            .into(),
        ),
    );
    if !p.allowed_providers.is_empty() {
        obj.insert("only".into(), json!(p.allowed_providers));
    }
    if !p.blocked_providers.is_empty() {
        obj.insert("ignore".into(), json!(p.blocked_providers));
    }
    obj.insert("allow_fallbacks".into(), Value::Bool(p.allow_fallbacks));
    Value::Object(obj)
}

pub struct ChatRequest<'a> {
    pub model: &'a str,
    pub messages: &'a [Value],
    pub tools: &'a [Value],
    pub privacy: &'a PrivacyConfig,
    pub stream: bool,
    pub max_tokens: u32,
    /// Plugins do OpenRouter (ex.: `[{"id":"web","max_results":3}]`).
    pub plugins: Option<Value>,
}

pub fn build_body(req: &ChatRequest) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": req.messages,
        "stream": req.stream,
        "max_tokens": req.max_tokens,
        "temperature": 0.4,
        "usage": { "include": true },
        "provider": provider_preferences(req.privacy),
    });
    if !req.tools.is_empty() {
        body["tools"] = json!(req.tools);
        body["tool_choice"] = json!("auto");
    }
    if let Some(plugins) = &req.plugins {
        body["plugins"] = plugins.clone();
    }
    secrets::sanitize_llm_body(&body).0
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub cost_usd: Option<f64>,
}

/// Estado acumulado de uma resposta em streaming.
#[derive(Debug, Clone, Default)]
pub struct StreamAccumulator {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    pub usage: Usage,
    pub provider: Option<String>,
    pub error: Option<String>,
    pub done: bool,
    /// Citações de busca web (`url_citation`).
    pub citations: Vec<(String, String)>,
    /// Trecho de conteúdo de cada citação (url, texto), quando o provedor manda.
    pub citation_snippets: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// Argumentos acumulados de uma tool mudaram.
    ToolArgs {
        index: usize,
        name: String,
    },
    Content,
    Done,
}

fn parse_usage(u: &Value) -> Usage {
    Usage {
        prompt_tokens: u.get("prompt_tokens").and_then(Value::as_i64),
        completion_tokens: u.get("completion_tokens").and_then(Value::as_i64),
        cost_usd: u.get("cost").and_then(Value::as_f64),
    }
}

fn collect_citations(acc: &mut StreamAccumulator, annotations: Option<&Value>) {
    let Some(list) = annotations.and_then(Value::as_array) else {
        return;
    };
    for a in list {
        if let Some(c) = a.get("url_citation") {
            let url = c
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let title = c
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let snippet = c
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            if !url.is_empty()
                && !snippet.is_empty()
                && !acc.citation_snippets.iter().any(|(u, _)| *u == url)
            {
                acc.citation_snippets.push((url.clone(), snippet));
            }
            if !url.is_empty() && !acc.citations.iter().any(|(u, _)| *u == url) {
                acc.citations.push((url, title));
            }
        }
    }
}

impl StreamAccumulator {
    /// Processa uma linha SSE. Devolve o que mudou.
    pub fn feed_line(&mut self, line: &str) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        let line = line.trim();
        let Some(data) = line.strip_prefix("data:") else {
            // Comentários SSE (": OPENROUTER PROCESSING") e linhas vazias.
            return events;
        };
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            events.push(StreamEvent::Done);
            return events;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            return events;
        };
        self.apply_chunk(&chunk, &mut events);
        events
    }

    fn apply_chunk(&mut self, chunk: &Value, events: &mut Vec<StreamEvent>) {
        if let Some(err) = chunk.get("error") {
            self.error = Some(
                err.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Erro do provedor")
                    .chars()
                    .take(300)
                    .collect(),
            );
        }
        if let Some(p) = chunk.get("provider").and_then(Value::as_str) {
            self.provider = Some(p.to_owned());
        }
        if let Some(u) = chunk.get("usage").filter(|u| u.is_object()) {
            self.usage = parse_usage(u);
        }
        let Some(choice) = chunk
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
        else {
            return;
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_owned());
        }
        // Streaming usa `delta`; resposta completa usa `message`.
        let delta = choice.get("delta").or_else(|| choice.get("message"));
        let Some(delta) = delta else { return };
        match delta.get("content") {
            Some(Value::String(text)) if !text.is_empty() => {
                self.content.push_str(text);
                events.push(StreamEvent::Content);
            }
            // Alguns provedores devolvem o conteúdo como lista de partes.
            Some(Value::Array(parts)) => {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            self.content.push_str(text);
                            events.push(StreamEvent::Content);
                        }
                    }
                }
            }
            _ => {}
        }
        collect_citations(self, delta.get("annotations"));
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for (pos, call) in calls.iter().enumerate() {
                let index = call
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|i| i as usize)
                    .unwrap_or(pos);
                while self.tool_calls.len() <= index {
                    self.tool_calls.push(ToolCall::default());
                }
                let slot = &mut self.tool_calls[index];
                if let Some(id) = call.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        slot.id = id.to_owned();
                    }
                }
                if let Some(f) = call.get("function") {
                    if let Some(name) = f.get("name").and_then(Value::as_str) {
                        if !name.is_empty() {
                            slot.name = name.to_owned();
                        }
                    }
                    if let Some(args) = f.get("arguments").and_then(Value::as_str) {
                        slot.arguments.push_str(args);
                    }
                }
                events.push(StreamEvent::ToolArgs {
                    index,
                    name: slot.name.clone(),
                });
            }
        }
    }

    /// Aplica uma resposta não-streaming inteira.
    pub fn from_full(body: &Value) -> Self {
        let mut acc = Self::default();
        let mut ev = Vec::new();
        acc.apply_chunk(body, &mut ev);
        acc.done = true;
        acc
    }

    /// Mensagem `assistant` para reenviar no histórico ao executar tools.
    pub fn assistant_message(&self) -> Value {
        let mut msg = json!({ "role": "assistant", "content": self.content });
        if !self.tool_calls.is_empty() {
            msg["tool_calls"] = Value::Array(
                self.tool_calls
                    .iter()
                    .map(|c| {
                        json!({
                            "id": c.id,
                            "type": "function",
                            "function": { "name": c.name, "arguments": c.arguments },
                        })
                    })
                    .collect(),
            );
        }
        msg
    }
}

/// Erro HTTP do OpenRouter em linguagem do usuário.
pub fn describe_http_error(status: u16, body: &str) -> String {
    let api_msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let lower = api_msg.to_lowercase();
    match status {
        401 => "Chave do OpenRouter inválida ou revogada.".into(),
        402 => "Sem créditos no OpenRouter para este pedido.".into(),
        404 if lower.contains("data policy") || lower.contains("no endpoints") => {
            "Nenhum provider deste modelo atende às regras de privacidade escolhidas. Troque o modelo ou ajuste os providers permitidos.".into()
        }
        404 => "Modelo não encontrado no OpenRouter.".into(),
        408 | 504 => "O provedor demorou demais para responder.".into(),
        429 => "Limite de requisições do OpenRouter atingido. Tente de novo em instantes.".into(),
        _ if !api_msg.is_empty() => format!(
            "OpenRouter respondeu {status}: {}",
            api_msg.chars().take(200).collect::<String>()
        ),
        _ => format!("OpenRouter respondeu HTTP {status}."),
    }
}

fn client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(timeout)
        .user_agent("Pulse")
        .build()
        .map_err(|e| format!("Cliente HTTP indisponível: {e}"))
}

/// Chamada em streaming. `on_event` recebe o acumulado a cada mudança e pode
/// devolver `false` para cancelar.
pub fn stream_chat(
    key: &str,
    body: &Value,
    mut on_event: impl FnMut(&StreamAccumulator, &StreamEvent) -> bool,
) -> Result<StreamAccumulator, String> {
    let (safe_body, _) = secrets::sanitize_llm_body(body);
    let resp = client(Duration::from_secs(90))?
        .post(ENDPOINT)
        .bearer_auth(key)
        .json(&safe_body)
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                "O OpenRouter não respondeu a tempo.".to_owned()
            } else {
                "Sem conexão com o OpenRouter.".to_owned()
            }
        })?;
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        let text = resp.text().unwrap_or_default();
        return Err(describe_http_error(status, &text));
    }
    let mut acc = StreamAccumulator::default();
    let reader = BufReader::new(resp);
    for line in reader.lines() {
        let line = line.map_err(|_| "A resposta do OpenRouter foi interrompida.".to_owned())?;
        for ev in acc.feed_line(&line) {
            if !on_event(&acc, &ev) {
                return Err("cancelado".into());
            }
        }
        if acc.done {
            break;
        }
    }
    if let Some(err) = acc.error.clone() {
        return Err(format!("Erro do provedor: {err}"));
    }
    Ok(acc)
}

/// Chamada simples (sem streaming), usada pela busca web.
pub fn complete(key: &str, body: &Value) -> Result<StreamAccumulator, String> {
    complete_with_timeout(key, body, Duration::from_secs(60))
}

/// Como [`complete`], com prazo próprio: textos longos (ata de reunião) passam de 60 s.
pub fn complete_with_timeout(
    key: &str,
    body: &Value,
    timeout: Duration,
) -> Result<StreamAccumulator, String> {
    let (safe_body, _) = secrets::sanitize_llm_body(body);
    let resp = client(timeout)?
        .post(ENDPOINT)
        .bearer_auth(key)
        .json(&safe_body)
        .send()
        .map_err(|_| "Sem conexão com o OpenRouter.".to_owned())?;
    let status = resp.status().as_u16();
    let text = resp.text().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(describe_http_error(status, &text));
    }
    let v: Value =
        serde_json::from_str(&text).map_err(|_| "Resposta inválida do OpenRouter.".to_owned())?;
    let acc = StreamAccumulator::from_full(&v);
    if let Some(err) = acc.error.clone() {
        return Err(format!("Erro do provedor: {err}"));
    }
    Ok(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_preferences_follow_privacy_settings() {
        let p = PrivacyConfig {
            zero_data_retention: true,
            deny_data_collection: true,
            allowed_providers: vec!["anthropic".into()],
            blocked_providers: vec!["deepinfra".into()],
            allow_fallbacks: false,
        };
        let v = provider_preferences(&p);
        assert_eq!(v["zdr"], json!(true));
        assert_eq!(v["data_collection"], json!("deny"));
        assert_eq!(v["only"], json!(["anthropic"]));
        assert_eq!(v["ignore"], json!(["deepinfra"]));
        assert_eq!(v["allow_fallbacks"], json!(false));

        let open = provider_preferences(&PrivacyConfig {
            zero_data_retention: false,
            deny_data_collection: false,
            ..PrivacyConfig::default()
        });
        assert!(open.get("zdr").is_none());
        assert_eq!(open["data_collection"], json!("allow"));
        assert!(open.get("only").is_none());
    }

    #[test]
    fn body_includes_usage_and_tools_only_when_present() {
        let p = PrivacyConfig::default();
        let msgs = vec![json!({"role":"user","content":"oi"})];
        let body = build_body(&ChatRequest {
            model: "a/b",
            messages: &msgs,
            tools: &[],
            privacy: &p,
            stream: true,
            max_tokens: 100,
            plugins: None,
        });
        assert_eq!(body["usage"]["include"], json!(true));
        assert!(body.get("tools").is_none());
        assert!(body.get("plugins").is_none());
        let tools = vec![json!({"type":"function"})];
        let body = build_body(&ChatRequest {
            model: "a/b",
            messages: &msgs,
            tools: &tools,
            privacy: &p,
            stream: false,
            max_tokens: 100,
            plugins: Some(json!([{"id":"web"}])),
        });
        assert_eq!(body["tool_choice"], json!("auto"));
        assert_eq!(body["plugins"][0]["id"], json!("web"));
    }

    #[test]
    fn accumulates_streamed_tool_call_and_usage() {
        let mut acc = StreamAccumulator::default();
        let lines = [
            ": OPENROUTER PROCESSING",
            r#"data: {"provider":"Anthropic","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"responder","arguments":""}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"falado\":\"Oi"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":".\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":30,"cost":0.00042}}"#,
            "data: [DONE]",
        ];
        let mut tool_events = 0;
        for l in lines {
            for ev in acc.feed_line(l) {
                if matches!(ev, StreamEvent::ToolArgs { .. }) {
                    tool_events += 1;
                }
            }
        }
        assert!(acc.done);
        assert_eq!(tool_events, 3);
        assert_eq!(acc.provider.as_deref(), Some("Anthropic"));
        assert_eq!(acc.tool_calls.len(), 1);
        assert_eq!(acc.tool_calls[0].id, "call_1");
        assert_eq!(acc.tool_calls[0].name, "responder");
        assert_eq!(acc.tool_calls[0].arguments, r#"{"falado":"Oi."}"#);
        assert_eq!(acc.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(acc.usage.prompt_tokens, Some(120));
        assert_eq!(acc.usage.cost_usd, Some(0.00042));
        let msg = acc.assistant_message();
        assert_eq!(msg["tool_calls"][0]["function"]["name"], json!("responder"));
    }

    #[test]
    fn full_response_with_content_parts_and_citation_snippets() {
        let full = json!({"choices":[{"message":{
            "content":[{"type":"text","text":"Parte 1. "},{"type":"text","text":"Parte 2."}],
            "annotations":[{"type":"url_citation","url_citation":{
                "url":"https://exemplo.com/a","title":"A","content":"Trecho com o fato."}}]
        }}]});
        let acc = StreamAccumulator::from_full(&full);
        assert_eq!(acc.content, "Parte 1. Parte 2.");
        assert_eq!(
            acc.citation_snippets,
            vec![(
                "https://exemplo.com/a".to_owned(),
                "Trecho com o fato.".to_owned()
            )]
        );
    }

    #[test]
    fn captures_mid_stream_error_and_citations() {
        let mut acc = StreamAccumulator::default();
        acc.feed_line(r#"data: {"error":{"message":"overloaded"}}"#);
        assert_eq!(acc.error.as_deref(), Some("overloaded"));
        let full = json!({"choices":[{"message":{"content":"Resumo","annotations":[
            {"type":"url_citation","url_citation":{"url":"https://a.b","title":"A"}},
            {"type":"url_citation","url_citation":{"url":"https://a.b","title":"A"}}
        ]}}]});
        let acc = StreamAccumulator::from_full(&full);
        assert_eq!(acc.content, "Resumo");
        assert_eq!(
            acc.citations,
            vec![("https://a.b".to_owned(), "A".to_owned())]
        );
    }

    #[test]
    fn http_errors_are_human() {
        assert!(describe_http_error(401, "").contains("inválida"));
        assert!(describe_http_error(402, "").contains("créditos"));
        assert!(describe_http_error(
            404,
            r#"{"error":{"message":"No endpoints found matching your data policy"}}"#
        )
        .contains("privacidade"));
        assert!(describe_http_error(500, r#"{"error":{"message":"boom"}}"#).contains("boom"));
    }

    #[test]
    fn build_body_redacts_credentials_before_cloud_send() {
        let p = PrivacyConfig::default();
        let fake_or = concat!("sk", "-or-v1-", "1234567890abcdef1234567890abcdef");
        let fake_gh = concat!("ghp", "_", "1234567890abcdef1234567890abcdef1234");
        let msgs = vec![
            json!({"role":"user","content": format!("Meu CPF é 123.456.789-00 e minha chave {fake_or}")}),
            json!({"role":"tool","tool_call_id":"call_1","content": format!("TOKEN={fake_gh}")}),
        ];
        let body = build_body(&ChatRequest {
            model: "a/b",
            messages: &msgs,
            tools: &[],
            privacy: &p,
            stream: true,
            max_tokens: 100,
            plugins: None,
        });
        let raw = body.to_string();
        assert!(!raw.contains("123.456.789-00"));
        assert!(!raw.contains(fake_or));
        assert!(!raw.contains(fake_gh));
        assert!(raw.contains(secrets::REDACTED_CPF));
        assert!(raw.contains(secrets::REDACTED_CREDENTIAL));
    }
}
