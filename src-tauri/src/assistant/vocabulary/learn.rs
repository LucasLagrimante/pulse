//! Aprende palavras a partir do histórico de ditados. Cada ditado ainda não
//! lido é retranscrito com um modelo de voz local mais preciso (a referência);
//! a IA do OpenRouter compara os dois textos, e o pós-processado quando
//! existe, e aponta os termos que o modelo do ditado errou. Só texto vai à
//! IA, nunca áudio.
//!
//! O que a IA propõe é conferido contra os textos antes de ser guardado: a
//! palavra precisa estar na referência (ou no texto pós-processado) e faltar
//! no que o modelo do ditado escreveu. Cada palavra conta os ditados em que
//! foi errada, também depois de aprendida, para as mais fortes se destacarem.
//!
//! A IA também aponta termos que parecem errados no que o modelo escreveu mas
//! que nenhum texto corrige (um produto interno que nenhum modelo conhece).
//! Esses esperam como suspeitos, com contador, para o usuário nomear ou
//! dispensar.
//!
//! Nunca reunião, nos dois sentidos: só lê `dictation_history` (a reunião
//! grava em outra pasta), e as palavras aprendidas só entram no ditado
//! (`dictation::finish_dictation`); a reunião usa só o vocabulário manual.

use super::store::{self, contains_ignoring_case, Hit, SuspectHit};
use crate::assistant::{config, dictation, host, llm, models, usage_db};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

/// Ditados lidos por execução: a referência é lenta, então uma execução fica
/// curta e a próxima continua de onde parou.
const MAX_ENTRIES_PER_RUN: usize = 40;
/// Palavras aprendidas guardadas por modelo. Vocabulário demais piora a
/// correção (mais falsos positivos), então as mais fracas abrem espaço.
pub const MAX_WORDS_PER_MODEL: usize = 40;
/// Suspeitos guardados por modelo, contando os dispensados.
pub const MAX_SUSPECTS_PER_MODEL: usize = 40;
/// Caracteres do trecho de contexto de um suspeito.
const MAX_CONTEXT_CHARS: usize = 160;
/// Caracteres de transcrição por pedido à IA.
const BATCH_CHARS: usize = 6_000;
const MIN_WORD_CHARS: usize = 2;
const MAX_WORD_CHARS: usize = 50;

pub const PROGRESS_EVENT: &str = "pulse://vocabulary-progress";
/// Emitido com um [`LearnOutcome`] quando uma execução termina, como quer que
/// termine.
pub const FINISHED_EVENT: &str = "pulse://vocabulary-finished";

static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
/// Onde está a execução em andamento e como a última terminou: a aba pode ser
/// fechada e aberta de novo durante uma execução e precisa achar os dois.
static PROGRESS: Mutex<Option<LearnProgress>> = Mutex::new(None);
static LAST_OUTCOME: Mutex<Option<LearnOutcome>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum LearnPhase {
    /// Retranscrevendo ditados com o modelo de referência.
    Transcribing,
    /// Perguntando à IA o que foi errado.
    Comparing,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnProgress {
    pub phase: LearnPhase,
    pub done: u32,
    pub total: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnReport {
    /// Ditados lidos nesta execução.
    pub analyzed: u32,
    /// Palavras novas por id de modelo.
    pub learned: BTreeMap<String, Vec<String>>,
    /// Palavras já aprendidas que o modelo errou de novo, por id de modelo.
    pub reinforced: BTreeMap<String, Vec<String>>,
    /// Termos que a IA não soube corrigir, novos ou vistos de novo, por modelo.
    pub suspects: BTreeMap<String, Vec<String>>,
    /// Modelos com ditados deixados sem ler: não há modelo mais preciso
    /// instalado para comparar e o ditado não tem texto pós-processado.
    pub without_reference: Vec<String>,
    pub cancelled: bool,
}

/// Como uma execução terminou: o relatório, ou por que falhou.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnOutcome {
    pub report: Option<LearnReport>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnStatus {
    pub running: bool,
    /// Onde está a execução; `None` antes do primeiro passo.
    pub progress: Option<LearnProgress>,
    /// Como terminou a última execução desde que o Pulse abriu.
    pub last: Option<LearnOutcome>,
    /// Ditados ainda não lidos pelo aprendizado.
    pub pending: u32,
}

/// Um ditado com a transcrição de referência e/ou o texto pós-processado.
#[derive(Clone, Debug)]
struct Pair {
    id: i64,
    original: String,
    reference: Option<String>,
    post_processed: Option<String>,
}

impl Pair {
    fn size(&self) -> usize {
        self.original.len()
            + self.reference.as_ref().map_or(0, String::len)
            + self.post_processed.as_ref().map_or(0, String::len)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Finding {
    word: String,
    #[serde(default)]
    heard_as: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Unknown {
    heard_as: String,
    #[serde(default)]
    context: String,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
struct Findings {
    #[serde(default)]
    words: Vec<Finding>,
    #[serde(default)]
    unknown: Vec<Unknown>,
}

struct RunningGuard;

impl RunningGuard {
    fn acquire() -> Result<Self, String> {
        if RUNNING.swap(true, Ordering::AcqRel) {
            return Err("O aprendizado de palavras já está em andamento.".into());
        }
        CANCELLED.store(false, Ordering::Release);
        *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(Self)
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

pub fn status() -> LearnStatus {
    LearnStatus {
        running: RUNNING.load(Ordering::Acquire),
        progress: PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        last: LAST_OUTCOME
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
        pending: dictation::count_pending_vocabulary().unwrap_or(0),
    }
}

pub fn cancel() {
    CANCELLED.store(true, Ordering::Release);
}

fn cancelled() -> bool {
    CANCELLED.load(Ordering::Acquire)
}

fn emit_progress(app: &AppHandle, phase: LearnPhase, done: usize, total: usize) {
    let progress = LearnProgress {
        phase,
        done: done as u32,
        total: total as u32,
    };
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = Some(progress.clone());
    let _ = app.emit(PROGRESS_EVENT, progress);
}

/// Precisão relativa dos modelos de voz do catálogo, para escolher a
/// referência: o Parakeet sem compressão erra menos que o int8, e o Whisper,
/// de outra família, erra palavras diferentes das do Parakeet.
pub fn stt_accuracy(id: &str) -> u8 {
    match id {
        "parakeet-ultra-int8" => 1,
        "whisper-turbo" => 2,
        "parakeet-ultra-fp32" => 3,
        _ => 0,
    }
}

/// O modelo que retranscreve os ditados de `target`: a escolha do usuário,
/// quando instalada; senão o modelo instalado mais preciso que `target`.
pub fn pick_reference(installed: &[&str], preferred: Option<&str>, target: &str) -> Option<String> {
    let usable = |id: &&&str| **id != target && stt_accuracy(id) > 0;
    if let Some(preferred) = preferred {
        if let Some(id) = installed.iter().filter(usable).find(|id| **id == preferred) {
            return Some((*id).to_owned());
        }
    }
    let target_accuracy = stt_accuracy(target);
    installed
        .iter()
        .filter(usable)
        .filter(|id| stt_accuracy(id) > target_accuracy)
        .max_by_key(|id| stt_accuracy(id))
        .map(|id| (*id).to_owned())
}

fn installed_stt() -> Vec<&'static str> {
    models::CATALOG
        .iter()
        .filter(|m| m.kind == models::ModelKind::Stt && models::is_installed(m))
        .map(|m| m.id)
        .collect()
}

/// Lê os ditados não lidos e aprende as palavras que os modelos erraram. O
/// resultado também fica guardado e é emitido, para a aba aberta no meio.
pub fn learn(app: AppHandle) -> Result<LearnReport, String> {
    let guard = RunningGuard::acquire()?;
    let result = run(&app);
    host::release_reference_asr();
    let outcome = match &result {
        Ok(report) => LearnOutcome {
            report: Some(report.clone()),
            error: None,
        },
        Err(e) => LearnOutcome {
            report: None,
            error: Some(e.clone()),
        },
    };
    *LAST_OUTCOME.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome.clone());
    // Já não está em andamento quando a aba fica sabendo que terminou.
    drop(guard);
    let _ = app.emit(FINISHED_EVENT, outcome);
    result
}

fn run(app: &AppHandle) -> Result<LearnReport, String> {
    let cfg = config::load();
    if !cfg.dictation.learned_words_enabled {
        return Err("Ative as palavras aprendidas na configuração do ditado.".into());
    }
    let key = crate::subscription_usage::openrouter_key()
        .ok_or("Configure a chave do OpenRouter para aprender palavras.")?;
    let budget = usage_db::current_budget(cfg.daily_budget_usd, cfg.monthly_budget_usd)?;
    if budget.blocked {
        return Err(budget
            .message
            .unwrap_or_else(|| "Orçamento do assistente atingido.".into()));
    }

    let samples = dictation::entries_pending_vocabulary(MAX_ENTRIES_PER_RUN)?;
    let mut report = LearnReport::default();
    if samples.is_empty() {
        return Ok(report);
    }

    let current_stt = models::installed_of(models::ModelKind::Stt, Some(&cfg.stt_model))
        .map(|m| m.id.to_owned())
        .unwrap_or_default();
    let mut groups: BTreeMap<String, Vec<dictation::VocabularySample>> = BTreeMap::new();
    for sample in samples {
        let model = sample
            .stt_model
            .clone()
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| current_stt.clone());
        if model.is_empty() {
            continue;
        }
        groups.entry(model).or_default().push(sample);
    }

    // Retranscreve tudo primeiro: a referência carrega uma vez por grupo e
    // sai da memória antes da etapa da IA, que é mais lenta.
    let preferred = store::load().reference_model;
    let installed = installed_stt();
    let total: usize = groups.values().map(Vec::len).sum();
    let mut done = 0;
    let mut pairs: BTreeMap<String, Vec<Pair>> = BTreeMap::new();
    let mut unreadable: Vec<i64> = Vec::new();
    for (model_id, samples) in groups {
        if cancelled() {
            break;
        }
        let reference = pick_reference(&installed, preferred.as_deref(), &model_id)
            .and_then(|id| models::find(&id))
            .and_then(models::host_path);
        let mut group_pairs = Vec::new();
        let mut left_unread = false;
        for sample in samples {
            if cancelled() {
                break;
            }
            emit_progress(app, LearnPhase::Transcribing, done, total);
            done += 1;
            let post_processed = sample
                .post_processed
                .clone()
                .filter(|text| text.trim() != sample.raw_text.trim());
            let reference_text = match (&reference, &sample.audio_path) {
                (Some(dir), Some(path)) if path.is_file() => {
                    match host::transcribe_pcm_file(path, Some(dir.clone())) {
                        Ok(text) if !text.trim().is_empty() => Some(text),
                        Ok(_) => None,
                        // Fica sem ler: a próxima execução tenta de novo.
                        Err(_) => {
                            left_unread = true;
                            continue;
                        }
                    }
                }
                _ => None,
            };
            if reference_text.is_none() && post_processed.is_none() {
                if reference.is_none() && sample.audio_path.as_ref().is_some_and(|p| p.is_file()) {
                    // Sem modelo para comparar: o áudio espera um modelo mais
                    // preciso ser instalado.
                    left_unread = true;
                } else {
                    unreadable.push(sample.id);
                }
                continue;
            }
            group_pairs.push(Pair {
                id: sample.id,
                original: sample.raw_text,
                reference: reference_text,
                post_processed,
            });
        }
        if reference.is_none() && left_unread {
            report.without_reference.push(model_id.clone());
        }
        if !group_pairs.is_empty() {
            pairs.insert(model_id, group_pairs);
        }
    }
    host::release_reference_asr();
    dictation::mark_vocabulary_reviewed(&unreadable)?;
    report.analyzed += unreadable.len() as u32;

    let batches: Vec<(String, Vec<Pair>)> = pairs
        .into_iter()
        .flat_map(|(model_id, pairs)| {
            build_batches(pairs, BATCH_CHARS)
                .into_iter()
                .map(move |batch| (model_id.clone(), batch))
        })
        .collect();
    let llm_model = cfg.dictation_model_or_default().to_owned();
    let manual = cfg.dictation.custom_words.clone();
    for (index, (model_id, batch)) in batches.iter().enumerate() {
        if cancelled() {
            report.cancelled = true;
            break;
        }
        emit_progress(app, LearnPhase::Comparing, index, batches.len());
        let known = store::custom_words_for(Some(model_id), &manual);
        let answer = ask_llm(&key, &llm_model, &cfg.privacy, &render_batch(batch, &known))?;
        let findings = parse_findings(&answer)?;
        let hits = filter_candidates(&findings.words, batch, &manual);
        let suspects = filter_suspects(&findings.unknown, batch, &known, &hits);
        if !hits.is_empty() || !suspects.is_empty() {
            let now = store::now();
            let mut learned_before = Vec::new();
            store::update(|vocabulary| {
                let model = vocabulary.models.entry(model_id.clone()).or_default();
                learned_before = model.words.iter().map(|w| w.word.clone()).collect();
                store::record_hits(model, &hits, now, MAX_WORDS_PER_MODEL);
                store::record_suspects(model, &suspects, now, MAX_SUSPECTS_PER_MODEL);
            })?;
            for hit in hits {
                let list = if contains_ignoring_case(&learned_before, &hit.word) {
                    &mut report.reinforced
                } else {
                    &mut report.learned
                };
                list.entry(model_id.clone()).or_default().push(hit.word);
            }
            if !suspects.is_empty() {
                report
                    .suspects
                    .entry(model_id.clone())
                    .or_default()
                    .extend(suspects.into_iter().map(|s| s.heard_as));
            }
        }
        let ids: Vec<i64> = batch.iter().map(|pair| pair.id).collect();
        dictation::mark_vocabulary_reviewed(&ids)?;
        report.analyzed += ids.len() as u32;
    }
    report.cancelled |= cancelled();
    emit_progress(app, LearnPhase::Comparing, batches.len(), batches.len());
    Ok(report)
}

fn ask_llm(
    key: &str,
    model: &str,
    privacy: &config::PrivacyConfig,
    user: &str,
) -> Result<String, String> {
    let messages = vec![
        json!({ "role": "system", "content": SYSTEM_PROMPT }),
        json!({ "role": "user", "content": user }),
    ];
    let body = llm::build_body(&llm::ChatRequest {
        model,
        messages: &messages,
        tools: &[],
        privacy,
        stream: false,
        max_tokens: 2000,
        plugins: None,
    });
    let started = Instant::now();
    let res = llm::complete(key, &body);
    let latency_ms = started.elapsed().as_millis() as i64;
    let (ok, provider, prompt_tokens, completion_tokens, cost_usd) = match &res {
        Ok(acc) => (
            true,
            acc.provider.clone(),
            acc.usage.prompt_tokens,
            acc.usage.completion_tokens,
            acc.usage.cost_usd,
        ),
        Err(_) => (false, None, None, None, None),
    };
    let _ = usage_db::record(&usage_db::UsageRecord {
        ts_ms: usage_db::now_ms(),
        model: model.to_owned(),
        provider,
        kind: "vocabulary".into(),
        prompt_tokens,
        completion_tokens,
        images: 0,
        web_results: 0,
        cost_usd,
        latency_ms,
        tools: String::new(),
        ok,
        question_id: 0,
    });
    res.map(|acc| dictation::strip_think_blocks(&acc.content))
}

/// Divide `pairs` em pedidos de cerca de `max_chars` cada, nunca vazios.
fn build_batches(pairs: Vec<Pair>, max_chars: usize) -> Vec<Vec<Pair>> {
    let mut batches: Vec<Vec<Pair>> = Vec::new();
    let mut size = 0;
    for pair in pairs {
        let pair_size = pair.size();
        if batches.is_empty() || (size + pair_size > max_chars && size > 0) {
            batches.push(Vec::new());
            size = 0;
        }
        size += pair_size;
        if let Some(last) = batches.last_mut() {
            last.push(pair);
        }
    }
    batches
}

const SYSTEM_PROMPT: &str = "Você ajuda a calibrar um modelo de reconhecimento de fala (o modelo de ditado). \
Para cada ditado você recebe:\n\
A: o que o modelo de ditado transcreveu (pode ter erros);\n\
B (às vezes): a transcrição do mesmo áudio por um modelo mais preciso (referência);\n\
C (às vezes): o texto final revisado.\n\
1. Em \"words\", liste os termos que o modelo de ditado escreveu errado e que valeria ensinar a ele como vocabulário: \
nomes próprios, nomes de produtos e empresas, siglas, termos técnicos, jargões, palavras estrangeiras ou incomuns. \
Dê a grafia correta como aparece em B ou C, e em heard_as como A escreveu. \
Inclua também os termos da lista de já conhecidos que A escreveu errado de novo: isso conta quantas vezes o modelo erra cada um.\n\
2. Em \"unknown\", liste os termos de A que parecem errados ou fora de contexto (provavelmente um nome, produto interno ou sigla \
que o modelo não conhece), mas cuja forma certa nem B nem C mostram. Dê heard_as exatamente como aparece em A \
e context com um trecho curto de A em volta dele. Não repita aqui o que já está em \"words\".\n\
Ignore nos dois: diferenças só de pontuação, maiúsculas ou acentos; palavras comuns do idioma usadas no sentido certo; números; \
trechos em que B também parece errado mas A está certo.\n\
Responda só com JSON no formato \
{\"words\":[{\"word\":\"grafia correta\",\"heard_as\":[\"como A escreveu\"]}],\"unknown\":[{\"heard_as\":\"como A escreveu\",\"context\":\"trecho de A\"}]}. \
Sem nada a apontar, responda {\"words\":[],\"unknown\":[]}.";

fn render_batch(batch: &[Pair], known: &[String]) -> String {
    let mut out = String::new();
    if !known.is_empty() {
        out.push_str(&format!("Já conhecidos: {}\n\n", known.join(", ")));
    }
    for (index, pair) in batch.iter().enumerate() {
        out.push_str(&format!(
            "Ditado {}\nA: {}\n",
            index + 1,
            pair.original.trim()
        ));
        if let Some(reference) = &pair.reference {
            out.push_str(&format!("B: {}\n", reference.trim()));
        }
        if let Some(post_processed) = &pair.post_processed {
            out.push_str(&format!("C: {}\n", post_processed.trim()));
        }
        out.push('\n');
    }
    out
}

/// As conclusões da IA, tolerando cerca de código ou texto em volta do JSON.
fn parse_findings(answer: &str) -> Result<Findings, String> {
    let start = answer.find('{');
    let end = answer.rfind('}');
    let json = match (start, end) {
        (Some(start), Some(end)) if start < end => &answer[start..=end],
        _ => return Err("A IA não respondeu no formato esperado.".into()),
    };
    serde_json::from_str(json).map_err(|e| format!("A IA não respondeu no formato esperado: {e}"))
}

fn usable_length(word: &str) -> bool {
    (MIN_WORD_CHARS..=MAX_WORD_CHARS).contains(&word.chars().count())
}

/// As palavras propostas que valem guardar, cada uma com os ditados em que
/// foi errada: na referência ou no texto pós-processado e ausente do que o
/// modelo do ditado escreveu. As palavras manuais ficam de fora; as
/// aprendidas contam de novo. Repetições se juntam.
fn filter_candidates(proposed: &[Finding], batch: &[Pair], manual: &[String]) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    for finding in proposed {
        let word = clean_word(&finding.word);
        if !usable_length(&word) || contains_ignoring_case(manual, &word) {
            continue;
        }
        let misheard = batch
            .iter()
            .filter(|pair| {
                let corrected = pair
                    .reference
                    .as_deref()
                    .is_some_and(|text| contains_term(text, &word))
                    || pair
                        .post_processed
                        .as_deref()
                        .is_some_and(|text| contains_term(text, &word));
                corrected && !contains_term(&pair.original, &word)
            })
            .count() as u32;
        if misheard == 0 {
            continue;
        }
        let heard_as: Vec<String> = finding
            .heard_as
            .iter()
            .map(|h| clean_word(h))
            .filter(|h| usable_length(h))
            .collect();
        let lower = word.to_lowercase();
        match hits.iter_mut().find(|h| h.word.to_lowercase() == lower) {
            // A mesma palavra duas vezes numa resposta são os mesmos ditados.
            Some(hit) => {
                for spelling in heard_as {
                    if !contains_ignoring_case(&hit.heard_as, &spelling) {
                        hit.heard_as.push(spelling);
                    }
                }
            }
            None => hits.push(Hit {
                word,
                heard_as,
                dictations: misheard,
            }),
        }
    }
    hits
}

/// Os termos que a IA não soube corrigir, cada um com os ditados em que o
/// modelo o escreveu. Palavras conhecidas e o que `hits` já explica ficam de
/// fora.
fn filter_suspects(
    unknown: &[Unknown],
    batch: &[Pair],
    known: &[String],
    hits: &[Hit],
) -> Vec<SuspectHit> {
    let mut suspects: Vec<SuspectHit> = Vec::new();
    for finding in unknown {
        let heard_as = clean_word(&finding.heard_as);
        let explained = hits.iter().any(|hit| {
            hit.word.to_lowercase() == heard_as.to_lowercase()
                || contains_ignoring_case(&hit.heard_as, &heard_as)
        });
        if !usable_length(&heard_as)
            || explained
            || contains_ignoring_case(known, &heard_as)
            || suspects
                .iter()
                .any(|s| s.heard_as.to_lowercase() == heard_as.to_lowercase())
        {
            continue;
        }
        let dictations = batch
            .iter()
            .filter(|pair| contains_term(&pair.original, &heard_as))
            .count() as u32;
        if dictations == 0 {
            continue;
        }
        let context: String = finding
            .context
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_CONTEXT_CHARS)
            .collect();
        suspects.push(SuspectHit {
            heard_as,
            context,
            dictations,
        });
    }
    suspects
}

/// Mesma normalização do campo de vocabulário manual.
fn clean_word(word: &str) -> String {
    word.chars()
        .filter(|c| !matches!(c, '<' | '>' | '"' | '\''))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Se `text` tem `term` como palavras inteiras, sem diferenciar maiúsculas.
fn contains_term(text: &str, term: &str) -> bool {
    let text = text.to_lowercase();
    let term = term.to_lowercase();
    if term.is_empty() {
        return false;
    }
    text.match_indices(&term).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + term.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(
        id: i64,
        original: &str,
        reference: Option<&str>,
        post_processed: Option<&str>,
    ) -> Pair {
        Pair {
            id,
            original: original.into(),
            reference: reference.map(Into::into),
            post_processed: post_processed.map(Into::into),
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    fn found(list: &[&str]) -> Vec<Finding> {
        list.iter()
            .map(|w| Finding {
                word: w.to_string(),
                heard_as: Vec::new(),
            })
            .collect()
    }

    fn kept_words(hits: &[Hit]) -> Vec<String> {
        hits.iter().map(|h| h.word.clone()).collect()
    }

    fn unknown(heard_as: &str, context: &str) -> Unknown {
        Unknown {
            heard_as: heard_as.into(),
            context: context.into(),
        }
    }

    #[test]
    fn guarda_termo_que_a_referencia_tem_e_o_ditado_errou() {
        let batch = [pair(1, "abre o jay que grid", Some("abre o jqGrid"), None)];
        let kept = filter_candidates(&found(&["jqGrid"]), &batch, &[]);
        assert_eq!(kept_words(&kept), words(&["jqGrid"]));
        assert_eq!(kept[0].dictations, 1);
    }

    #[test]
    fn conta_os_ditados_em_que_a_palavra_foi_errada() {
        let batch = [
            pair(1, "abre o jay que grid", Some("abre o jqGrid"), None),
            pair(2, "o jqGrid travou", Some("o jqGrid travou"), None),
            pair(3, "fecha o jota que grid", Some("fecha o jqGrid"), None),
        ];
        let proposed = [Finding {
            word: "jqGrid".into(),
            heard_as: words(&["jay que grid", "jota que grid"]),
        }];
        let kept = filter_candidates(&proposed, &batch, &[]);
        assert_eq!(kept[0].dictations, 2);
        assert_eq!(kept[0].heard_as, words(&["jay que grid", "jota que grid"]));
    }

    #[test]
    fn descarta_termo_que_o_ditado_ja_escreveu_ou_sem_evidencia() {
        let batch = [pair(1, "o siplan caiu", Some("o Siplan caiu"), None)];
        assert!(filter_candidates(&found(&["Siplan"]), &batch, &[]).is_empty());
        let batch = [pair(1, "abre o arquivo", Some("abre o arquivo"), None)];
        assert!(filter_candidates(&found(&["Kubernetes"]), &batch, &[]).is_empty());
    }

    #[test]
    fn texto_pos_processado_vale_como_evidencia_mesmo_sem_referencia() {
        let batch = [pair(
            1,
            "roda o cloud code",
            None,
            Some("roda o Claude Code"),
        )];
        let kept = filter_candidates(&found(&["Claude Code"]), &batch, &[]);
        assert_eq!(kept_words(&kept), words(&["Claude Code"]));
        assert!(!render_batch(&batch, &[]).contains("B:"));
    }

    #[test]
    fn descarta_palavras_do_usuario_repeticoes_e_tamanhos_ruins() {
        let batch = [pair(1, "x", Some("Pulse jqGrid Z"), None)];
        let kept = filter_candidates(
            &found(&["pulse", "jqGrid", "JQGRID", "Z", "\"jqGrid\""]),
            &batch,
            &words(&["Pulse"]),
        );
        assert_eq!(kept_words(&kept), words(&["jqGrid"]));
        assert_eq!(kept[0].dictations, 1);
    }

    #[test]
    fn suspeito_precisa_estar_no_que_o_modelo_escreveu() {
        let batch = [
            pair(
                1,
                "abre o sisplan agora",
                Some("abre o sisplan agora"),
                None,
            ),
            pair(2, "o sisplan caiu", Some("o sisplan caiu"), None),
        ];
        let suspects = filter_suspects(
            &[
                unknown("sisplan", "abre o sisplan agora"),
                unknown("Sisplan", "repetido"),
                unknown("inventado", "não está em A"),
            ],
            &batch,
            &[],
            &[],
        );
        assert_eq!(suspects.len(), 1);
        assert_eq!(suspects[0].heard_as, "sisplan");
        assert_eq!(suspects[0].dictations, 2);
        assert_eq!(suspects[0].context, "abre o sisplan agora");
    }

    #[test]
    fn suspeito_ja_explicado_ou_conhecido_e_descartado() {
        let batch = [pair(
            1,
            "o jay que grid e o pulse",
            Some("o jqGrid e o Pulse"),
            None,
        )];
        let hits = [Hit {
            word: "jqGrid".into(),
            heard_as: words(&["jay que grid"]),
            dictations: 1,
        }];
        let suspects = filter_suspects(
            &[unknown("jay que grid", ""), unknown("pulse", "")],
            &batch,
            &words(&["Pulse"]),
            &hits,
        );
        assert!(suspects.is_empty());
    }

    #[test]
    fn termo_dentro_de_outra_palavra_nao_conta() {
        assert!(!contains_term("o transcrição", "trans"));
        assert!(contains_term("usa o React, ok", "react"));
        assert!(contains_term("ação", "ação"));
    }

    #[test]
    fn le_a_resposta_dentro_de_cerca_de_codigo() {
        let answer = "```json\n{\"words\":[{\"word\":\"jqGrid\",\"heard_as\":[\"jay que grid\"]}],\
            \"unknown\":[{\"heard_as\":\"sisplan\",\"context\":\"o sisplan caiu\"}]}\n```";
        let findings = parse_findings(answer).unwrap();
        assert_eq!(findings.words[0].word, "jqGrid");
        assert_eq!(findings.unknown, vec![unknown("sisplan", "o sisplan caiu")]);
        assert!(parse_findings("não sei").is_err());
        assert!(parse_findings(r#"{"words":[]}"#)
            .unwrap()
            .unknown
            .is_empty());
    }

    #[test]
    fn lotes_ficam_perto_do_limite() {
        let pairs = (0..5)
            .map(|i| pair(i, "aaaa", Some("bbbb"), None))
            .collect();
        let batches = build_batches(pairs, 16);
        assert_eq!(
            batches.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![2, 2, 1]
        );
    }

    #[test]
    fn referencia_e_o_modelo_instalado_mais_preciso_acima_do_alvo() {
        let installed = [
            "parakeet-ultra-int8",
            "whisper-turbo",
            "parakeet-ultra-fp32",
        ];
        assert_eq!(
            pick_reference(&installed, None, "parakeet-ultra-int8").as_deref(),
            Some("parakeet-ultra-fp32")
        );
        assert_eq!(
            pick_reference(&installed, None, "parakeet-ultra-fp32"),
            None
        );
        assert_eq!(
            pick_reference(&installed, Some("whisper-turbo"), "parakeet-ultra-fp32").as_deref(),
            Some("whisper-turbo")
        );
        assert_eq!(
            pick_reference(
                &["parakeet-ultra-int8"],
                Some("whisper-turbo"),
                "parakeet-ultra-int8"
            ),
            None
        );
    }
}
