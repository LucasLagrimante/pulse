//! Lista de modelos do OpenRouter e sugestões de custo-benefício.
//!
//! `GET /api/v1/models` é público (sem chave). As sugestões são calculadas na
//! hora a partir do preço publicado, não fixadas no código: o custo estimado de
//! uma pergunta típica (1.500 tokens de entrada, 150 de saída) ordena modelos
//! recentes de famílias conhecidas que suportam tools e imagem.

use serde::Serialize;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
const TYPICAL_PROMPT: f64 = 1_500.0;
const TYPICAL_COMPLETION: f64 = 150.0;
const RECENT_DAYS: i64 = 540;

const KNOWN_FAMILIES: &[&str] = &[
    "anthropic/",
    "google/",
    "openai/",
    "x-ai/",
    "qwen/",
    "mistralai/",
    "z-ai/",
    "moonshotai/",
    "deepseek/",
    "meta-llama/",
];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    /// USD por milhão de tokens de entrada (`None` = não publicado).
    pub prompt_per_m: Option<f64>,
    pub completion_per_m: Option<f64>,
    pub context: Option<u64>,
    pub tools: bool,
    pub vision: bool,
    pub created: i64,
    /// Custo estimado de uma pergunta típica em USD.
    pub typical_cost: Option<f64>,
}

fn price(v: &Value, key: &str) -> Option<f64> {
    let raw = v.get(key)?;
    let n = raw
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| raw.as_f64())?;
    (n.is_finite() && n >= 0.0).then_some(n * 1_000_000.0)
}

pub fn parse_models(body: &Value) -> Vec<ModelInfo> {
    let Some(list) = body.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.to_owned();
            // Variantes batch não servem para conversa em tempo real.
            if id.ends_with(":batch") {
                return None;
            }
            let params: Vec<&str> = m
                .get("supported_parameters")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let inputs: Vec<&str> = m
                .get("architecture")
                .and_then(|a| a.get("input_modalities"))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let pricing = m.get("pricing").cloned().unwrap_or(Value::Null);
            let prompt = price(&pricing, "prompt");
            let completion = price(&pricing, "completion");
            let typical = match (prompt, completion) {
                (Some(p), Some(c)) => {
                    Some((p * TYPICAL_PROMPT + c * TYPICAL_COMPLETION) / 1_000_000.0)
                }
                _ => None,
            };
            Some(ModelInfo {
                name: m
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .to_owned(),
                id,
                prompt_per_m: prompt,
                completion_per_m: completion,
                context: m.get("context_length").and_then(Value::as_u64),
                tools: params.contains(&"tools"),
                vision: inputs.contains(&"image"),
                created: m.get("created").and_then(Value::as_i64).unwrap_or(0),
                typical_cost: typical,
            })
        })
        .collect()
}

/// Até `limit` sugestões: tools + imagem, famílias conhecidas, recentes,
/// pagas (as gratuitas costumam coletar dados) e ordenadas pelo custo típico.
pub fn suggestions(models: &[ModelInfo], now_unix: i64, limit: usize) -> Vec<ModelInfo> {
    let mut picked: Vec<ModelInfo> = models
        .iter()
        .filter(|m| m.tools && m.vision)
        .filter(|m| KNOWN_FAMILIES.iter().any(|f| m.id.starts_with(f)))
        .filter(|m| !m.id.contains(":free") && !m.id.starts_with('~'))
        .filter(|m| now_unix - m.created <= RECENT_DAYS * 86_400)
        .filter(|m| m.typical_cost.is_some_and(|c| c > 0.0))
        .cloned()
        .collect();
    picked.sort_by(|a, b| {
        a.typical_cost
            .unwrap_or(f64::MAX)
            .total_cmp(&b.typical_cost.unwrap_or(f64::MAX))
    });
    // Uma sugestão por família no topo, para variar o leque.
    let mut out: Vec<ModelInfo> = Vec::new();
    for m in &picked {
        let family = m.id.split('/').next().unwrap_or("");
        if !out.iter().any(|o| o.id.split('/').next() == Some(family)) {
            out.push(m.clone());
        }
        if out.len() >= limit {
            return out;
        }
    }
    for m in picked {
        if out.len() >= limit {
            break;
        }
        if !out.iter().any(|o| o.id == m.id) {
            out.push(m);
        }
    }
    out
}

static CACHE: Mutex<Option<(Instant, Vec<ModelInfo>)>> = Mutex::new(None);

/// Lista com cache de 1 hora. Bloqueante.
pub fn fetch_models() -> Result<Vec<ModelInfo>, String> {
    if let Ok(guard) = CACHE.lock() {
        if let Some((at, list)) = guard.as_ref() {
            if at.elapsed() < Duration::from_secs(3600) {
                return Ok(list.clone());
            }
        }
    }
    let resp = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .user_agent("Pulse")
        .build()
        .map_err(|e| e.to_string())?
        .get(MODELS_URL)
        .send()
        .map_err(|_| "Sem conexão com o OpenRouter.".to_owned())?;
    if !resp.status().is_success() {
        return Err(format!(
            "OpenRouter respondeu HTTP {} ao listar modelos.",
            resp.status().as_u16()
        ));
    }
    let body: Value = resp
        .json()
        .map_err(|_| "Lista de modelos inválida.".to_owned())?;
    let list: Vec<ModelInfo> = parse_models(&body)
        .into_iter()
        .filter(|m| m.tools)
        .collect();
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Instant::now(), list.clone()));
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(now: i64) -> Value {
        json!({"data":[
            {"id":"anthropic/claude-haiku-5.5","name":"Haiku","created":now-86400,"context_length":1000000,
             "supported_parameters":["tools","max_tokens"],"architecture":{"input_modalities":["text","image"]},
             "pricing":{"prompt":"0.0000001","completion":"0.0000005"}},
            {"id":"anthropic/claude-haiku-5.5:batch","created":now,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["image"]},"pricing":{"prompt":"0.00000005","completion":"0.0000002"}},
            {"id":"google/gemini-x-flash","created":now-86400,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.00000015","completion":"0.0000006"}},
            {"id":"google/gemini-y-flash","created":now-86400,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.0000003","completion":"0.000001"}},
            {"id":"acme/cheap","created":now,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.00000001","completion":"0.00000001"}},
            {"id":"openai/old","created":now-900*86400,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.0000001","completion":"0.0000001"}},
            {"id":"qwen/text-only","created":now,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["text"]},"pricing":{"prompt":"0.0000001","completion":"0.0000001"}},
            {"id":"google/free:free","created":now,"supported_parameters":["tools"],
             "architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0","completion":"0"}}
        ]})
    }

    #[test]
    fn parses_prices_per_million_and_skips_batch() {
        let now = 1_800_000_000;
        let models = parse_models(&sample(now));
        assert!(models.iter().all(|m| !m.id.ends_with(":batch")));
        let haiku = models
            .iter()
            .find(|m| m.id == "anthropic/claude-haiku-5.5")
            .unwrap();
        assert!((haiku.prompt_per_m.unwrap() - 0.1).abs() < 1e-9);
        assert!((haiku.completion_per_m.unwrap() - 0.5).abs() < 1e-9);
        assert!(haiku.tools && haiku.vision);
        // 1500*0.1/1e6 + 150*0.5/1e6
        assert!((haiku.typical_cost.unwrap() - 0.000225).abs() < 1e-12);
    }

    #[test]
    fn suggestions_filter_and_diversify() {
        let now = 1_800_000_000;
        let models = parse_models(&sample(now));
        let s = suggestions(&models, now, 3);
        let ids: Vec<&str> = s.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "anthropic/claude-haiku-5.5",
                "google/gemini-x-flash",
                "google/gemini-y-flash"
            ]
        );
        assert!(!ids.contains(&"acme/cheap"));
        assert!(!ids.contains(&"openai/old"));
        assert!(!ids.contains(&"qwen/text-only"));
        assert!(!ids.iter().any(|i| i.contains(":free")));
    }
}
