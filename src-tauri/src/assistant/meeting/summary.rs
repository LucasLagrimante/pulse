//! Pós-processamento de reuniões via OpenRouter:
//! 1. Revisão linha a linha em lotes de 6.000 chars (proteção MAX_LENGTH_RATIO = 1.5).
//! 2. Resolução de participantes (`Eu` -> 1º nome, `Outros`/`Pessoa N` -> demais nomes).
//! 3. Geração de `transcricao-revisada.md`, `transcricao-revisada.srt`, `resumo.md` e `ata.md`.

use super::super::{config, dictation, llm, usage_db};
use super::writer::{self, TranscriptEntry};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const BATCH_CHAR_LIMIT: usize = 6_000;
const MAX_LENGTH_RATIO: f64 = 1.5;

static RUNNING: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn running_set() -> &'static Mutex<HashSet<PathBuf>> {
    RUNNING.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn is_summarizing(dir: &Path) -> bool {
    running_set()
        .lock()
        .map(|s| s.contains(dir))
        .unwrap_or(false)
}

struct RunningGuard(PathBuf);
impl Drop for RunningGuard {
    fn drop(&mut self) {
        if let Ok(mut s) = running_set().lock() {
            s.remove(&self.0);
        }
    }
}

/// Arquivos gerados pela etapa de IA (removíveis sem perder áudio nem transcrição original).
pub const AI_FILES: &[&str] = &[
    "resumo.md",
    "ata.md",
    "transcricao-revisada.md",
    "transcricao-revisada.srt",
];

fn call_openrouter(
    cfg: &config::AssistantConfig,
    key: &str,
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> Result<String, String> {
    let messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": user }),
    ];
    let body = llm::build_body(&llm::ChatRequest {
        model,
        messages: &messages,
        tools: &[],
        privacy: &cfg.privacy,
        stream: false,
        max_tokens,
        plugins: None,
    });
    let started = Instant::now();
    let res = llm::complete(key, &body);
    let latency_ms = started.elapsed().as_millis() as i64;
    match res {
        Ok(acc) => {
            let _ = usage_db::record(&usage_db::UsageRecord {
                ts_ms: usage_db::now_ms(),
                model: model.to_owned(),
                provider: acc.provider.clone(),
                kind: "meeting".into(),
                prompt_tokens: acc.usage.prompt_tokens,
                completion_tokens: acc.usage.completion_tokens,
                images: 0,
                web_results: 0,
                cost_usd: acc.usage.cost_usd,
                latency_ms,
                tools: String::new(),
                ok: true,
                question_id: 0,
            });
            Ok(dictation::strip_think_blocks(&acc.content))
        }
        Err(e) => {
            let _ = usage_db::record(&usage_db::UsageRecord {
                ts_ms: usage_db::now_ms(),
                model: model.to_owned(),
                provider: None,
                kind: "meeting".into(),
                prompt_tokens: None,
                completion_tokens: None,
                images: 0,
                web_results: 0,
                cost_usd: None,
                latency_ms,
                tools: String::new(),
                ok: false,
                question_id: 0,
            });
            Err(e)
        }
    }
}

/// Executa o pipeline completo de IA sobre a pasta de uma reunião.
pub fn summarize_meeting_dir(
    dir: &Path,
    participants_override: Option<&str>,
) -> Result<(), String> {
    {
        let mut set = running_set()
            .lock()
            .map_err(|_| "estado de resumo indisponível")?;
        if set.contains(dir) {
            return Err("Esta reunião já está sendo processada pela IA.".into());
        }
        set.insert(dir.to_path_buf());
    }
    let _guard = RunningGuard(dir.to_path_buf());

    let cfg = config::load();
    let key = crate::subscription_usage::openrouter_key()
        .ok_or("Chave do OpenRouter não configurada. Configure na aba Assistente.")?;
    let model = cfg.meeting_model_or_default().to_owned();

    if let Some(raw) = participants_override {
        let _ = writer::save_participants(dir, raw);
    }
    let participants = writer::load_participants(dir);

    let mut entries = writer::load_jsonl(&dir.join("transcript-final.jsonl"));
    if entries.is_empty() {
        entries = writer::load_jsonl(&dir.join("transcript.jsonl"));
    }
    if entries.is_empty() {
        return Err("Nenhuma transcrição encontrada nesta reunião.".into());
    }

    // 1. Aplica o primeiro participante como nome de "Eu" quando informado.
    if let Some(first) = participants.first() {
        for e in &mut entries {
            if e.speaker == "Eu" {
                e.speaker = first.clone();
            }
        }
    }

    // 2. Revisão linha a linha em lotes de até 6.000 chars.
    let revised_entries = revise_entries(&cfg, &key, &model, &entries, &participants);

    // 3. Salva transcrição revisada (.md e .srt) preservando os originais intocados.
    fs::write(
        dir.join("transcricao-revisada.md"),
        writer::render_markdown(&revised_entries),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("transcricao-revisada.srt"),
        writer::render_srt(&revised_entries),
    )
    .map_err(|e| e.to_string())?;

    let transcript_text = build_plain_transcript(&revised_entries, &participants);

    // 4. Resumo executivo (`resumo.md`).
    let summary_prompt = "Você é um assistente de documentação de reuniões. \
Gere um resumo executivo claro em português brasileiro (Markdown), organizado por temas discutidos, \
finalizando com uma seção '## Próxima reunião' se houver menção a próximos passos. \
REGRAS ESTRITAS: use SOMENTE fatos explícitos na transcrição; nunca invente decisões, números ou responsáveis.";
    let summary_md = call_openrouter(&cfg, &key, &model, summary_prompt, &transcript_text, 1800)?;
    fs::write(dir.join("resumo.md"), summary_md).map_err(|e| e.to_string())?;

    // 5. Ata formal (`ata.md`).
    let minutes_prompt = "Você é um secretário técnico de reuniões. \
Gere uma ata formal em português brasileiro (Markdown) com exatamente estas 6 seções:\n\
## Participantes\n\
## Pauta\n\
## Discussão e deliberações\n\
## Decisões tomadas\n\
## Encaminhamentos\n\
(use uma tabela Markdown: | Ação | Responsável | Prazo |)\n\
## Próxima reunião\n\n\
REGRAS ESTRITAS: baseie-se exclusivamente na transcrição fornecida. Quando um campo não foi mencionado, escreva 'Não informado'.";
    let minutes_md = call_openrouter(&cfg, &key, &model, minutes_prompt, &transcript_text, 2200)?;
    fs::write(dir.join("ata.md"), minutes_md).map_err(|e| e.to_string())?;

    Ok(())
}

fn build_plain_transcript(entries: &[TranscriptEntry], participants: &[String]) -> String {
    let mut out = String::new();
    if !participants.is_empty() {
        out.push_str("Participantes informados: ");
        out.push_str(&participants.join(", "));
        out.push_str("\n\n");
    }
    for e in entries {
        out.push_str(&format!(
            "[{}] {}: {}\n",
            writer::format_mmss(e.start_ms),
            e.speaker,
            e.text.trim()
        ));
    }
    out
}

fn revise_entries(
    cfg: &config::AssistantConfig,
    key: &str,
    model: &str,
    entries: &[TranscriptEntry],
    participants: &[String],
) -> Vec<TranscriptEntry> {
    let mut out = entries.to_vec();
    let mut vocab = cfg.dictation.custom_words.clone();
    vocab.extend(participants.iter().cloned());

    let mut idx = 0usize;
    while idx < out.len() {
        let mut batch_indices = Vec::new();
        let mut chars = 0usize;
        while idx < out.len() {
            let len = out[idx].text.len() + 24;
            if !batch_indices.is_empty() && chars + len > BATCH_CHAR_LIMIT {
                break;
            }
            batch_indices.push(idx);
            chars += len;
            idx += 1;
        }

        let payload: Vec<Value> = batch_indices
            .iter()
            .map(|&i| json!({ "i": i, "s": out[i].speaker, "t": out[i].text }))
            .collect();
        let mut system = String::from(
            "Revise a ortografia, pontuação e termos técnicos das falas abaixo sem resumir, \
sem mudar o sentido e sem inventar texto. Responda SOMENTE com JSON válido no formato \
{\"linhas\":[{\"i\":0,\"t\":\"texto revisado\"}]}.",
        );
        if !vocab.is_empty() {
            system.push_str("\nTermos/nomes de referência: ");
            system.push_str(&vocab.join(", "));
        }
        let user = serde_json::to_string(&payload).unwrap_or_default();
        if let Ok(raw) = call_openrouter(cfg, key, model, &system, &user, 2200) {
            if let Some(parsed) = extract_json_object(&raw) {
                if let Some(lines) = parsed.get("linhas").and_then(Value::as_array) {
                    for item in lines {
                        let Some(i) = item.get("i").and_then(Value::as_u64).map(|v| v as usize)
                        else {
                            continue;
                        };
                        let Some(t) = item.get("t").and_then(Value::as_str) else {
                            continue;
                        };
                        let trimmed = t.trim();
                        if i < out.len() && !trimmed.is_empty() {
                            let orig_len = out[i].text.chars().count().max(1) as f64;
                            let new_len = trimmed.chars().count() as f64;
                            if new_len / orig_len <= MAX_LENGTH_RATIO {
                                out[i].text = trimmed.to_owned();
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

fn extract_json_object(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&trimmed[start..=end]).ok()
}
