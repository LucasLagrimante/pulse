//! Pós-processamento de reuniões via OpenRouter:
//! 1. Revisão linha a linha em lotes de 6.000 chars (proteção MAX_LENGTH_RATIO = 1.5).
//! 2. Resolução de participantes (`Eu` -> 1º nome, `Outros`/`Pessoa N` -> demais nomes).
//! 3. Geração de `transcricao-revisada.md`, `transcricao-revisada.srt`, `resumo.md` e `ata.md`.

use super::super::{config, dictation, llm, usage_db};
use super::writer::{self, TranscriptEntry};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const BATCH_CHAR_LIMIT: usize = 6_000;
const MAX_LENGTH_RATIO: f64 = 1.5;

// Tetos de saída por etapa. Incluem o raciocínio dos modelos que pensam antes de responder
// (Claude 5.x, Gemini 3 etc.): com 2.200 tokens o raciocínio consumia tudo e o conteúdo
// voltava vazio, gravando `resumo.md`/`ata.md` com uma linha em branco.
const REVISION_MAX_TOKENS: u32 = 6_000;
const SPEAKER_MAX_TOKENS: u32 = 2_000;
const SUMMARY_MAX_TOKENS: u32 = 8_000;
const MINUTES_MAX_TOKENS: u32 = 10_000;
/// Prazo por chamada: transcrição de 2h (~70 mil tokens) + ata de até 10 mil tokens.
const LLM_TIMEOUT: Duration = Duration::from_secs(240);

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
    let mut body = llm::build_body(&llm::ChatRequest {
        model,
        messages: &messages,
        tools: &[],
        privacy: &cfg.privacy,
        stream: false,
        max_tokens,
        plugins: None,
    });
    // Revisar e redigir não pede raciocínio longo: esforço baixo deixa a maior parte do teto
    // para o texto. Modelos sem raciocínio ignoram o campo.
    body["reasoning"] = json!({ "effort": "low", "exclude": true });
    let started = Instant::now();
    let res = llm::complete_with_timeout(key, &body, LLM_TIMEOUT).and_then(|acc| {
        let content = usable_content(&acc)?;
        Ok((acc, content))
    });
    let latency_ms = started.elapsed().as_millis() as i64;
    match res {
        Ok((acc, content)) => {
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
            Ok(content)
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

/// Texto útil da resposta: sem blocos `<think>` e nunca vazio. Resposta vazia vira erro para
/// não sobrescrever `resumo.md`/`ata.md` com uma linha em branco.
fn usable_content(acc: &llm::StreamAccumulator) -> Result<String, String> {
    let content = dictation::strip_think_blocks(&acc.content);
    if !content.trim().is_empty() {
        return Ok(content);
    }
    let detail = match acc.finish_reason.as_deref() {
        Some("length") => "o limite de tokens acabou antes do texto (raciocínio longo do modelo)",
        Some(reason) => reason,
        None => "sem motivo informado",
    };
    Err(format!(
        "O modelo devolveu uma resposta vazia ({detail}). Tente gerar novamente ou troque o modelo de reuniões."
    ))
}

/// Executa o pipeline completo de IA sobre a pasta de uma reunião.
pub fn summarize_meeting_dir(
    dir: &Path,
    participants_override: Option<&str>,
) -> Result<(), String> {
    let started = Instant::now();
    let result = run_pipeline(dir, participants_override);
    crate::debug::record_result(
        "meeting_summary",
        started.elapsed().as_millis(),
        &result,
        "Falha ao gerar resumo e ata da reunião",
    );
    result
}

fn run_pipeline(dir: &Path, participants_override: Option<&str>) -> Result<(), String> {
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

    // 1. Revisão linha a linha em lotes de até 6.000 chars.
    let stt_model = crate::assistant::vocabulary::meetings::meeting_model(dir);
    let mut revised_entries = revise_entries(
        &cfg,
        &key,
        &model,
        &entries,
        &participants,
        stt_model.as_deref(),
    );

    // 2. Resolve falantes com base nos participantes informados (1º nome = "Eu";
    // demais nomes mapeados sobre "Outros" / "Pessoa N").
    if !participants.is_empty() {
        resolve_speakers(&cfg, &key, &model, &mut revised_entries, &participants);
    }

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

    let title = title_from_dir(dir);
    let duration = writer::format_mmss(revised_entries.last().map_or(0, |e| e.end_ms));
    // Resumo e ata recebem a transcrição SEM rótulo de falante: a diarização erra, e um
    // erro de atribuição vira "fulano decidiu X" no documento final. Só a lista de
    // participantes informada por quem gravou segue para o modelo.
    let transcript_text = transcript_without_speakers(&revised_entries);
    let context = format!(
        "Título: {title}\nDuração: {duration}\n{}\nTranscrição:\n{transcript_text}",
        named_participants_line(&participants)
    );
    let sum_prompt = summary_prompt();
    let min_prompt = minutes_prompt();

    // 4 e 5. Gera Resumo Executivo (`resumo.md`) e Ata Formal (`ata.md`) em paralelo.
    let (summary_res, minutes_res) = std::thread::scope(|s| {
        let h_sum = s.spawn(|| {
            call_openrouter(
                &cfg,
                &key,
                &model,
                &sum_prompt,
                &context,
                SUMMARY_MAX_TOKENS,
            )
        });
        let h_min = s.spawn(|| {
            call_openrouter(
                &cfg,
                &key,
                &model,
                &min_prompt,
                &context,
                MINUTES_MAX_TOKENS,
            )
        });
        let sr = h_sum
            .join()
            .unwrap_or_else(|_| Err("Falha interna ao gerar resumo.".into()));
        let mr = h_min
            .join()
            .unwrap_or_else(|_| Err("Falha interna ao gerar ata.".into()));
        (sr, mr)
    });

    let summary_md = summary_res?;
    let minutes_md = minutes_res?;

    fs::write(dir.join("resumo.md"), format!("{}\n", summary_md.trim()))
        .map_err(|e| e.to_string())?;
    fs::write(dir.join("ata.md"), format!("{}\n", minutes_md.trim())).map_err(|e| e.to_string())?;

    Ok(())
}

fn title_from_dir(dir: &Path) -> String {
    let raw = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Reunião");
    // Formato "YYYY-MM-DD_HH-MM-SS" -> "Reunião YYYY-MM-DD HH:MM"
    if let Some((date, time)) = raw.split_once('_') {
        let hm: Vec<&str> = time.split('-').take(2).collect();
        if hm.len() == 2 {
            return format!("Reunião {date} {}:{}", hm[0], hm[1]);
        }
    }
    raw.to_owned()
}

fn named_participants_line(names: &[String]) -> String {
    if names.is_empty() {
        "Participantes: não informados\n".to_owned()
    } else {
        format!(
            "Participantes informados por quem gravou: {}\n",
            names.join(", ")
        )
    }
}

fn plain_transcript(entries: &[TranscriptEntry]) -> String {
    let mut out = String::new();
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

fn transcript_without_speakers(entries: &[TranscriptEntry]) -> String {
    let mut out = String::new();
    for e in entries {
        out.push_str(&format!(
            "[{}] {}\n",
            writer::format_mmss(e.start_ms),
            e.text.trim()
        ));
    }
    out
}

const PARTICIPANTS_RULE: &str = "Participantes: liste, na seção de participantes (ou logo no \
início do resumo), exatamente os nomes de \"Participantes informados\", sem acrescentar nem remover \
ninguém; se não foram informados, escreva \"Não informados\". A transcrição não identifica quem falou \
cada trecho: NUNCA atribua falas, opiniões, posições, decisões ou propostas a uma pessoa específica \
(nada de \"Fulano defendeu\", \"Beltrano decidiu\", \"segundo Ciclano\"). Escreva de forma impessoal: \
\"foi discutido\", \"decidiu-se\", \"foi proposto\", \"o grupo concordou\". Exceção: cite um nome \
somente quando o próprio conteúdo da fala o atribui de forma explícita, como uma designação \
(ex.: \"vamos designar isso para o Maurício\", \"o João vai enviar o relatório\"); nesse caso \
registre quem ficou responsável pela ação ou decisão. Nunca deduza o nome pelo tom, pelo assunto \
ou por quem parecia estar falando; na dúvida, use \"não definido\".";

const SUMMARY_PROMPT: &str = "Você recebe a transcrição de uma reunião em português do Brasil, \
com marcação de tempo (sem identificação de falante). Escreva um resumo executivo em Markdown, em português do Brasil.\n\
Formato:\n\
# Resumo — <assunto principal da reunião> — <data>\n\
Um parágrafo curto com o objetivo e o resultado geral da reunião.\n\
## 1. <tema>\n\
(uma seção numerada por tema discutido, na ordem em que aparecem, com os pontos principais em \
tópicos, de forma impessoal e sem dizer quem falou o quê, e o que ficou decidido)\n\
## Próxima reunião\n\
(somente se foi mencionada)\n\
Regras: use apenas o que está na transcrição, sem inventar nem completar. \
Não afirme que algo foi apresentado, explicado ou decidido se isso não aparece na transcrição; \
se ela terminar no meio de um assunto, diga isso. \
Ignore conversa social e trechos sem conteúdo. Responda só com o Markdown.";

const MINUTES_PROMPT: &str = "Você recebe a transcrição de uma reunião em português do Brasil, \
com marcação de tempo (sem identificação de falante). Redija a ata da reunião em Markdown, em português do Brasil, \
em linguagem formal e objetiva.\n\
Formato:\n\
# Ata de Reunião — <assunto principal>\n\
**Data:** <data> · **Duração:** <duração>\n\
## 1. Participantes\n\
## 2. Pauta\n\
## 3. Discussão e deliberações\n\
(### 3.1, 3.2, ... um subtítulo por item da pauta)\n\
## 4. Decisões tomadas\n\
(lista numerada)\n\
## 5. Encaminhamentos\n\
(tabela | Ação | Responsável | Prazo |; Responsável só quando a fala atribui a ação a alguém \
explicitamente, senão \"não definido\")\n\
## 6. Próxima reunião\n\
Regras: use apenas o que está na transcrição, sem inventar nem completar. \
Não afirme que algo foi apresentado, explicado ou decidido se isso não aparece na transcrição; \
se ela terminar no meio de um assunto, diga isso. \
Quando uma seção não tiver conteúdo, escreva \"Não houve.\". Responda só com o Markdown.";

fn summary_prompt() -> String {
    format!("{SUMMARY_PROMPT}\n{PARTICIPANTS_RULE}")
}

fn minutes_prompt() -> String {
    format!("{MINUTES_PROMPT}\n{PARTICIPANTS_RULE}")
}

#[derive(Deserialize)]
struct SpeakerMapResponse {
    mapa: Vec<SpeakerMapping>,
}

#[derive(Deserialize)]
struct SpeakerMapping {
    rotulo: String,
    nome: String,
}

const SPEAKER_ID_PROMPT: &str = "\
Você identifica quem é cada falante (\"Pessoa N\" ou \"Outros\") na transcrição de uma reunião em português do Brasil, \
usando a lista de participantes informada por quem gravou.\n\
Devolva SOMENTE um JSON {\"mapa\": [{\"rotulo\": \"Pessoa N\", \"nome\": \"<nome da lista>\"}]}.\n\
Regras:\n\
- Use apenas nomes de \"Demais participantes informados\", com a grafia exata da lista.\n\
- Identifique cada falante pelos indícios da conversa: quando a pessoa se apresenta, \
quando é chamada pelo nome (ex.: \"né, Fulano?\", \"ô, Fulana\") e responde logo em seguida, \
ou pelo papel/assunto que ela trata.\n\
- Use também eliminação entre os interlocutores principais: se foram informados K demais participantes \
e K-1 dos falantes principais (com muitas falas) já foram identificados, o falante principal restante \
corresponde ao nome que sobrou na lista.";

fn speaker_counts(entries: &[TranscriptEntry]) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for entry in entries {
        if entry.speaker.starts_with("Pessoa ") || entry.speaker == "Outros" {
            *counts.entry(entry.speaker.clone()).or_insert(0) += 1;
        }
    }
    let mut list: Vec<(String, usize)> = counts.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

fn parse_speaker_map(text: &str, others: &[String]) -> Option<HashMap<String, String>> {
    let parsed: SpeakerMapResponse = serde_json::from_value(extract_json_object(text)?).ok()?;
    let mut map = HashMap::new();
    for item in parsed.mapa {
        let label = item.rotulo.trim();
        if !label.starts_with("Pessoa ") && label != "Outros" {
            continue;
        }
        let target = item.nome.trim();
        if let Some(canonical) = others.iter().find(|n| n.eq_ignore_ascii_case(target)) {
            map.insert(label.to_string(), canonical.clone());
        }
    }
    Some(map)
}

fn fill_by_elimination(
    map: &mut HashMap<String, String>,
    counts: &[(String, usize)],
    others: &[String],
) {
    let unused_names: Vec<&String> = others
        .iter()
        .filter(|name| !map.values().any(|v| v.eq_ignore_ascii_case(name)))
        .collect();
    if unused_names.len() != 1 {
        return;
    }
    let unmapped: Vec<&(String, usize)> = counts
        .iter()
        .filter(|(speaker, _)| !map.contains_key(speaker))
        .collect();
    let Some((top_speaker, top_count)) = unmapped.first().copied() else {
        return;
    };
    let second_count = unmapped.get(1).map_or(0, |(_, c)| *c);
    let clear_single_main = unmapped.len() == 1
        || (*top_count >= 3 && (second_count == 0 || *top_count >= second_count * 3));
    if clear_single_main {
        map.insert(top_speaker.clone(), unused_names[0].clone());
    }
}

fn apply_speaker_map(entries: &mut [TranscriptEntry], map: &HashMap<String, String>) {
    for entry in entries {
        if let Some(name) = map.get(&entry.speaker) {
            entry.speaker = name.clone();
        }
    }
}

fn resolve_speakers(
    cfg: &config::AssistantConfig,
    key: &str,
    model: &str,
    entries: &mut [TranscriptEntry],
    named: &[String],
) {
    let Some((me, others)) = named.split_first() else {
        return;
    };
    for e in entries.iter_mut() {
        if e.speaker == "Eu" {
            e.speaker = me.clone();
        }
    }
    if others.is_empty() {
        return;
    }
    let counts = speaker_counts(entries);
    if counts.is_empty() {
        return;
    }
    // Caso 1:1 (apenas um outro participante informado e um único rótulo de outro falante).
    if others.len() == 1 && counts.len() == 1 {
        let mut map = HashMap::new();
        map.insert(counts[0].0.clone(), others[0].clone());
        apply_speaker_map(entries, &map);
        return;
    }
    // Múltiplos participantes: pede à IA para mapear rótulos pelos indícios da conversa.
    let counts_line = counts
        .iter()
        .map(|(s, c)| format!("{s} ({c} falas)"))
        .collect::<Vec<_>>()
        .join(", ");
    let user = format!(
        "Quem gravou (já nomeado): {me}\nDemais participantes informados: {}\nFalantes a identificar: {counts_line}\n\nTranscrição:\n{}",
        others.join(", "),
        plain_transcript(entries)
    );
    let mut map = call_openrouter(
        cfg,
        key,
        model,
        SPEAKER_ID_PROMPT,
        &user,
        SPEAKER_MAX_TOKENS,
    )
    .ok()
    .and_then(|raw| parse_speaker_map(&raw, others))
    .unwrap_or_default();
    fill_by_elimination(&mut map, &counts, others);
    if !map.is_empty() {
        apply_speaker_map(entries, &map);
    }
}

fn revise_entries(
    cfg: &config::AssistantConfig,
    key: &str,
    model: &str,
    entries: &[TranscriptEntry],
    participants: &[String],
    stt_model: Option<&str>,
) -> Vec<TranscriptEntry> {
    let mut out = entries.to_vec();
    // Manual e, ligadas, as palavras aprendidas com ditados e reuniões.
    let (mut vocab, _) = crate::assistant::vocabulary::for_model(&cfg.dictation, stt_model);
    for p in participants {
        if !vocab.iter().any(|w| w.eq_ignore_ascii_case(p)) {
            vocab.push(p.clone());
        }
    }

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
            .map(|&i| json!({ "i": i, "falante": out[i].speaker, "t": out[i].text }))
            .collect();
        let mut system = String::from(
            "Você revisa a transcrição automática de uma reunião em português do Brasil. \
Recebe um JSON {\"linhas\": [{\"i\", \"falante\", \"t\"}]} e devolve SOMENTE JSON válido \
{\"linhas\": [{\"i\", \"t\"}]} com o texto de cada linha revisado.\n\
Regras:\n\
- Faça apenas correções pequenas: pontuação, maiúsculas, acentuação, concordância evidente e \
palavras claramente mal reconhecidas pelo reconhecimento de fala (pelo contexto).\n\
- Mantenha o sentido, a ordem e o estilo falado. Não resuma, não reescreva, não junte nem divida \
linhas, não traduza e não acrescente informação.\n\
- Termos técnicos, nomes próprios e siglas: use a grafia correta quando for evidente.\n\
- Se não houver o que corrigir, devolva o texto igual. Devolva todas as linhas recebidas, com o mesmo \"i\".",
        );
        if !vocab.is_empty() {
            system.push_str("\n- Vocabulário frequente nestas reuniões (grafia correta): ");
            system.push_str(&vocab.join(", "));
            system.push('.');
        }
        let user = json!({ "linhas": payload }).to_string();
        if let Ok(raw) = call_openrouter(cfg, key, model, &system, &user, REVISION_MAX_TOKENS) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::meeting::writer::Channel;

    fn entry(speaker: &str, text: &str) -> TranscriptEntry {
        TranscriptEntry {
            start_ms: 0,
            end_ms: 1000,
            speaker: speaker.to_owned(),
            channel: Channel::System,
            text: text.to_owned(),
        }
    }

    #[test]
    fn empty_response_is_an_error_not_a_blank_file() {
        let acc = llm::StreamAccumulator {
            content: "  \n".into(),
            finish_reason: Some("length".into()),
            ..Default::default()
        };
        let err = usable_content(&acc).unwrap_err();
        assert!(err.contains("limite de tokens"), "{err}");

        let only_think = llm::StreamAccumulator {
            content: "<think>planejando o resumo".into(),
            ..Default::default()
        };
        assert!(usable_content(&only_think).is_err());

        let ok = llm::StreamAccumulator {
            content: "# Resumo\nTexto".into(),
            finish_reason: Some("stop".into()),
            ..Default::default()
        };
        assert_eq!(usable_content(&ok).unwrap(), "# Resumo\nTexto");
    }

    #[test]
    fn fills_remaining_speaker_by_elimination() {
        let mut map = HashMap::new();
        map.insert("Pessoa 1".to_owned(), "Ana".to_owned());
        let counts = vec![("Pessoa 1".to_owned(), 20), ("Pessoa 2".to_owned(), 15)];
        let others = vec!["Ana".to_owned(), "Carlos".to_owned()];
        fill_by_elimination(&mut map, &counts, &others);
        assert_eq!(map.get("Pessoa 2").map(String::as_str), Some("Carlos"));
    }

    #[test]
    fn parses_speaker_map_only_from_known_participants() {
        let raw = r#"{"mapa":[{"rotulo":"Pessoa 1","nome":"ana"},{"rotulo":"Pessoa 2","nome":"Invasor"}]}"#;
        let others = vec!["Ana".to_owned(), "Carlos".to_owned()];
        let map = parse_speaker_map(raw, &others).unwrap();
        assert_eq!(map.get("Pessoa 1").map(String::as_str), Some("Ana"));
        assert!(!map.contains_key("Pessoa 2"));
    }

    #[test]
    fn named_participants_line_lists_names_without_roles() {
        assert_eq!(
            named_participants_line(&[]),
            "Participantes: não informados\n"
        );
        assert_eq!(
            named_participants_line(&["Lucas".into(), "Ana".into(), "Carlos".into()]),
            "Participantes informados por quem gravou: Lucas, Ana, Carlos\n"
        );
    }

    #[test]
    fn transcript_for_summary_has_no_speaker_labels() {
        let text = transcript_without_speakers(&[entry("Ana", "Vamos subir hoje")]);
        assert!(text.contains("Vamos subir hoje"));
        assert!(!text.contains("Ana"));
    }

    #[test]
    fn applies_speaker_map_to_entries() {
        let mut entries = vec![entry("Outros", "Olá"), entry("Eu", "Oi")];
        let mut map = HashMap::new();
        map.insert("Outros".to_owned(), "Ana".to_owned());
        apply_speaker_map(&mut entries, &map);
        assert_eq!(entries[0].speaker, "Ana");
        assert_eq!(entries[1].speaker, "Eu");
    }
}
