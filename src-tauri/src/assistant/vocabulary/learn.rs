//! Aprende palavras a partir do histórico de ditados e das reuniões gravadas.
//! Cada ditado ou fala de reunião ainda não lido é retranscrito com um modelo
//! de voz local mais preciso (a referência); a IA do OpenRouter compara os
//! dois textos, e o revisado quando existe (o pós-processado do ditado, a
//! transcrição revisada da reunião), e aponta os termos que o modelo errou.
//! Só texto vai à IA, nunca áudio.
//!
//! O que a IA propõe é conferido contra os textos antes de ser guardado: a
//! palavra precisa estar na referência (ou no texto pós-processado) e faltar
//! no que o modelo escreveu. Cada palavra conta os trechos em que foi errada,
//! também depois de aprendida, para as mais fortes se destacarem.
//!
//! A IA também aponta termos que parecem errados no que o modelo escreveu mas
//! que nenhum texto corrige (um produto interno que nenhum modelo conhece).
//! Esses esperam como suspeitos, com contador, para o usuário nomear ou
//! dispensar.
//!
//! O aprendizado é um só: o que veio de ditados e de reuniões fica na mesma
//! lista por modelo de voz e vale nos dois (`dictation::finish_dictation`, a
//! transcrição ao vivo e a revisão da reunião).

use super::meetings::{self, MeetingSample};
use super::store::{self, contains_ignoring_case, Hit, SuspectHit};
use crate::assistant::meeting::writer::Channel;
use crate::assistant::{config, dictation, host, llm, models, usage_db};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

/// Ditados lidos por execução: múltiplos de `DICTATION_CHUNK_SIZE`.
const MAX_ENTRIES_PER_RUN: usize = 45;
/// Ditados processados e devolvidos por bloco (transcrição + IA + persistência).
const DICTATION_CHUNK_SIZE: usize = 15;
/// Fala de reunião relida por execução (15 min), dividida em blocos.
const MAX_MEETING_MS_PER_RUN: u64 = 15 * 60_000;
/// Falas úteis máximas por bloco de reunião devolvido à UI.
const MEETING_CHUNK_LINES: usize = 15;
/// Duração máxima de fala por bloco de reunião (5 min = 1 bloco WAV).
const MEETING_CHUNK_MS: u64 = 5 * 60_000;
/// Palavras aprendidas guardadas por modelo. Vocabulário demais piora a
/// correção (mais falsos positivos), então as mais fracas abrem espaço.
pub const MAX_WORDS_PER_MODEL: usize = 40;
/// Suspeitos guardados por modelo, contando os dispensados.
pub const MAX_SUSPECTS_PER_MODEL: usize = 40;
/// Caracteres do trecho de contexto de um suspeito.
const MAX_CONTEXT_CHARS: usize = 160;
/// Caracteres máximos de transcrição por pedido à IA.
const BATCH_CHARS: usize = 4_000;
/// Quantidade máxima de trechos por pedido à IA, para a resposta JSON nunca estourar.
const MAX_BATCH_PAIRS: usize = 15;
const MIN_WORD_CHARS: usize = 2;
const MAX_WORD_CHARS: usize = 50;

pub const PROGRESS_EVENT: &str = "pulse://vocabulary-progress";
/// Emitido ao final de cada bloco concluído (ditados ou bloco de reunião) com o
/// relatório acumulado e os pendentes restantes, sem esperar toda a fila.
pub const CHUNK_EVENT: &str = "pulse://vocabulary-chunk";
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
    /// Retranscrevendo ditados e falas de reunião com o modelo de referência.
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
    /// Bloco atual (1-indexed) dentro da execução em andamento.
    pub block: u32,
    /// Total de blocos planejados nesta execução.
    pub total_blocks: u32,
}

/// Resultado parcial devolvido ao final de cada bloco (ditados ou reunião).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnChunk {
    pub report: LearnReport,
    pub pending: u32,
    pub pending_meetings: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnReport {
    /// Ditados lidos nesta execução.
    pub analyzed: u32,
    /// Falas de reunião lidas nesta execução.
    pub meeting_lines: u32,
    /// Palavras novas por id de modelo.
    pub learned: BTreeMap<String, Vec<String>>,
    /// Palavras já aprendidas que o modelo errou de novo, por id de modelo.
    pub reinforced: BTreeMap<String, Vec<String>>,
    /// Termos que a IA não soube corrigir, novos ou vistos de novo, por modelo.
    pub suspects: BTreeMap<String, Vec<String>>,
    /// Modelos com ditados ou reuniões deixados sem ler: não há modelo mais
    /// preciso instalado para comparar e não há texto revisado.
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
    /// Reuniões com falas ainda não lidas.
    pub pending_meetings: u32,
}

/// De onde vem um trecho: um ditado ou uma fala de reunião.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Dictation(i64),
    Meeting { dir: PathBuf, key: String },
}

/// Um bloco independente de trabalho (até 15 ditados ou 1 bloco de reunião).
struct WorkBlock {
    model_id: String,
    samples: Vec<Sample>,
    /// Falas curtas (`< MIN_WORDS`) puladas neste bloco de reunião, marcadas
    /// junto com o bloco para não ficarem pendentes.
    meeting_skipped: Option<(PathBuf, Vec<String>)>,
}

/// O áudio de um trecho, para a referência reler.
#[derive(Clone, Debug)]
enum Audio {
    /// Ditado guardado (PCM `f32` 16 kHz).
    File(PathBuf),
    /// Recorte de um canal da reunião.
    Meeting {
        dir: PathBuf,
        channel: Channel,
        start_ms: u64,
        end_ms: u64,
    },
}

impl Audio {
    fn exists(&self) -> bool {
        match self {
            Audio::File(path) => path.is_file(),
            Audio::Meeting { dir, channel, .. } => dir
                .join(format!("{}-001.wav", channel.file_prefix()))
                .is_file(),
        }
    }
}

/// Um trecho ainda não lido: o texto do modelo, o revisado e o áudio.
#[derive(Clone, Debug)]
struct Sample {
    source: Source,
    original: String,
    revised: Option<String>,
    audio: Option<Audio>,
}

/// Um trecho com a transcrição de referência e/ou o texto revisado.
#[derive(Clone, Debug)]
struct Pair {
    source: Source,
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
        pending_meetings: meetings::count_pending(),
    }
}

pub fn cancel() {
    CANCELLED.store(true, Ordering::Release);
}

fn cancelled() -> bool {
    CANCELLED.load(Ordering::Acquire)
}

fn emit_progress(
    app: &AppHandle,
    phase: LearnPhase,
    done: usize,
    total: usize,
    block: usize,
    total_blocks: usize,
) {
    let progress = LearnProgress {
        phase,
        done: done as u32,
        total: total as u32,
        block: block as u32,
        total_blocks: total_blocks as u32,
    };
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = Some(progress.clone());
    let _ = app.emit(PROGRESS_EVENT, progress);
}

fn emit_chunk(app: &AppHandle, report: &LearnReport) {
    let chunk = LearnChunk {
        report: report.clone(),
        pending: dictation::count_pending_vocabulary().unwrap_or(0),
        pending_meetings: meetings::count_pending(),
    };
    let _ = app.emit(CHUNK_EVENT, chunk);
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

    let dictations = dictation::entries_pending_vocabulary(MAX_ENTRIES_PER_RUN)?;
    let meeting_samples = meetings::pending(MAX_MEETING_MS_PER_RUN);
    let mut report = LearnReport::default();
    if dictations.is_empty() && meeting_samples.is_empty() {
        return Ok(report);
    }

    let current_stt = models::installed_of(models::ModelKind::Stt, Some(&cfg.stt_model))
        .map(|m| m.id.to_owned())
        .unwrap_or_default();
    let blocks = build_work_blocks(dictations, meeting_samples, &current_stt);
    if blocks.is_empty() {
        return Ok(report);
    }

    let preferred = store::load().reference_model;
    let installed = installed_stt();
    let llm_model = cfg.dictation_model_or_default().to_owned();
    let manual = cfg.dictation.custom_words.clone();
    let total_blocks = blocks.len();
    let mut active_ref_model: Option<String> = None;

    for (block_idx, block) in blocks.into_iter().enumerate() {
        if cancelled() {
            report.cancelled = true;
            break;
        }
        let block_num = block_idx + 1;
        let reference = pick_reference(&installed, preferred.as_deref(), &block.model_id)
            .and_then(|id| models::find(&id))
            .and_then(models::host_path);
        if active_ref_model.as_deref() != reference.as_deref() {
            host::release_reference_asr();
            active_ref_model = reference.clone();
        }

        let block_total = block.samples.len();
        let mut block_pairs = Vec::new();
        let mut unreadable_dictations: Vec<i64> = Vec::new();
        let mut unreadable_meetings: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
        let mut left_unread = false;

        for (done, sample) in block.samples.into_iter().enumerate() {
            if cancelled() {
                report.cancelled = true;
                break;
            }
            emit_progress(
                app,
                LearnPhase::Transcribing,
                done,
                block_total,
                block_num,
                total_blocks,
            );
            let reference_text = match (&reference, &sample.audio) {
                (Some(dir), Some(audio)) if audio.exists() => {
                    match transcribe_reference(audio, dir) {
                        Ok(text) => text,
                        // Só esta amostra fica sem ler: não trava as seguintes.
                        Err(_) => {
                            left_unread = true;
                            continue;
                        }
                    }
                }
                _ => None,
            };
            if reference_text.is_none() && sample.revised.is_none() {
                if reference.is_none() && sample.audio.as_ref().is_some_and(Audio::exists) {
                    // Sem modelo para comparar: o áudio espera um modelo mais
                    // preciso ser instalado.
                    left_unread = true;
                } else {
                    match &sample.source {
                        Source::Dictation(id) => unreadable_dictations.push(*id),
                        Source::Meeting { dir, key } => {
                            unreadable_meetings
                                .entry(dir.clone())
                                .or_default()
                                .push(key.clone());
                            report.meeting_lines += 1;
                        }
                    }
                }
                continue;
            }
            block_pairs.push(Pair {
                source: sample.source,
                original: sample.original,
                reference: reference_text,
                post_processed: sample.revised,
            });
        }

        if reference.is_none() && left_unread && !report.without_reference.contains(&block.model_id)
        {
            report.without_reference.push(block.model_id.clone());
        }

        if !unreadable_dictations.is_empty() {
            dictation::mark_vocabulary_reviewed(&unreadable_dictations)?;
            report.analyzed += unreadable_dictations.len() as u32;
        }
        for (dir, keys) in unreadable_meetings {
            meetings::mark_lines_reviewed(&dir, &keys)?;
        }

        if report.cancelled {
            if report.analyzed > 0 || report.meeting_lines > 0 {
                emit_chunk(app, &report);
            }
            break;
        }

        let batches = build_batches(block_pairs, BATCH_CHARS, MAX_BATCH_PAIRS);
        for (batch_idx, batch) in batches.iter().enumerate() {
            if cancelled() {
                report.cancelled = true;
                break;
            }
            emit_progress(
                app,
                LearnPhase::Comparing,
                batch_idx,
                batches.len(),
                block_num,
                total_blocks,
            );
            compare_batch(
                &key,
                &llm_model,
                &cfg,
                &manual,
                &block.model_id,
                batch,
                &mut report,
            )?;
            for pair in batch {
                match &pair.source {
                    Source::Dictation(_) => report.analyzed += 1,
                    Source::Meeting { .. } => report.meeting_lines += 1,
                }
            }
        }

        // Marca as falas curtas puladas deste bloco de reunião quando o bloco
        // concluiu sem cancelamento.
        if !report.cancelled {
            if let Some((dir, skipped)) = block.meeting_skipped {
                meetings::mark_lines_reviewed(&dir, &skipped)?;
            }
        }

        emit_progress(
            app,
            LearnPhase::Comparing,
            batches.len(),
            batches.len(),
            block_num,
            total_blocks,
        );
        emit_chunk(app, &report);

        if report.cancelled {
            break;
        }
    }

    host::release_reference_asr();
    report.cancelled |= cancelled();
    Ok(report)
}

/// Organiza ditados (blocos de até `DICTATION_CHUNK_SIZE`) e reuniões (blocos de
/// até `MEETING_CHUNK_LINES` falas ou `MEETING_CHUNK_MS` ms) em unidades
/// independentes de trabalho.
fn build_work_blocks(
    dictations: Vec<dictation::VocabularySample>,
    meeting_samples: Vec<MeetingSample>,
    current_stt: &str,
) -> Vec<WorkBlock> {
    let model_or_current = |model: Option<String>| {
        model
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| current_stt.to_owned())
    };
    let mut dict_groups: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    for sample in dictations {
        let model = model_or_current(sample.stt_model);
        if model.is_empty() {
            continue;
        }
        dict_groups.entry(model).or_default().push(Sample {
            source: Source::Dictation(sample.id),
            revised: sample
                .post_processed
                .filter(|text| text.trim() != sample.raw_text.trim()),
            original: sample.raw_text,
            audio: sample.audio_path.map(Audio::File),
        });
    }

    let mut blocks = Vec::new();
    for (model_id, samples) in dict_groups {
        let mut iter = samples.into_iter();
        loop {
            let chunk: Vec<Sample> = iter.by_ref().take(DICTATION_CHUNK_SIZE).collect();
            if chunk.is_empty() {
                break;
            }
            blocks.push(WorkBlock {
                model_id: model_id.clone(),
                samples: chunk,
                meeting_skipped: None,
            });
        }
    }

    for sample in meeting_samples {
        let model_id = model_or_current(sample.stt_model.clone());
        if model_id.is_empty() {
            continue;
        }
        blocks.extend(meeting_blocks(
            model_id,
            sample,
            MEETING_CHUNK_LINES,
            MEETING_CHUNK_MS,
        ));
    }
    blocks
}

/// Divide as falas pendentes de uma reunião em blocos curtos (por número de
/// falas ou duração de fala), para devolver o resultado ao final de cada bloco.
fn meeting_blocks(
    model_id: String,
    sample: MeetingSample,
    max_lines: usize,
    max_ms: u64,
) -> Vec<WorkBlock> {
    let dir = sample.dir;
    let mut skipped_once = Some(sample.skipped_keys);
    let mut blocks = Vec::new();
    let mut current: Vec<Sample> = Vec::new();
    let mut current_ms = 0u64;

    for line in sample.lines {
        let dur = line.entry.end_ms.saturating_sub(line.entry.start_ms);
        if !current.is_empty()
            && (current.len() >= max_lines || current_ms.saturating_add(dur) > max_ms)
        {
            let skipped = skipped_once
                .take()
                .filter(|k| !k.is_empty())
                .map(|k| (dir.clone(), k));
            blocks.push(WorkBlock {
                model_id: model_id.clone(),
                samples: std::mem::take(&mut current),
                meeting_skipped: skipped,
            });
            current_ms = 0;
        }
        current_ms = current_ms.saturating_add(dur);
        current.push(Sample {
            source: Source::Meeting {
                dir: dir.clone(),
                key: line.key,
            },
            revised: line
                .revised
                .filter(|text| text.trim() != line.entry.text.trim()),
            audio: Some(Audio::Meeting {
                dir: dir.clone(),
                channel: line.entry.channel,
                start_ms: line.entry.start_ms,
                end_ms: line.entry.end_ms,
            }),
            original: line.entry.text,
        });
    }
    if !current.is_empty() {
        let skipped = skipped_once
            .take()
            .filter(|k| !k.is_empty())
            .map(|k| (dir.clone(), k));
        blocks.push(WorkBlock {
            model_id,
            samples: current,
            meeting_skipped: skipped,
        });
    }
    blocks
}

/// Relê `audio` com o modelo da pasta `asr_dir`. `Ok(None)` quando não há o
/// que reler (áudio vazio, referência sem texto).
fn transcribe_reference(audio: &Audio, asr_dir: &str) -> Result<Option<String>, String> {
    let text = match audio {
        Audio::File(path) => host::transcribe_pcm_file(path, Some(asr_dir.to_owned()))?,
        Audio::Meeting {
            dir,
            channel,
            start_ms,
            end_ms,
        } => {
            let samples = meetings::read_samples(dir, *channel, *start_ms, *end_ms);
            if samples.is_empty() {
                return Ok(None);
            }
            let tmp_dir = crate::storage::paths::pulse_local_dir();
            let _ = std::fs::create_dir_all(&tmp_dir);
            let path = tmp_dir.join(format!("vocab-meeting-{}.pcm", std::process::id()));
            meetings::write_pcm(&path, &samples)?;
            let result = host::transcribe_pcm_file(&path, Some(asr_dir.to_owned()));
            let _ = std::fs::remove_file(&path);
            result?
        }
    };
    Ok(Some(text).filter(|t| !t.trim().is_empty()))
}

fn push_unique_word(map: &mut BTreeMap<String, Vec<String>>, model_id: &str, word: String) {
    let list = map.entry(model_id.to_owned()).or_default();
    if !contains_ignoring_case(list, &word) {
        list.push(word);
    }
}

/// Pergunta à IA o que o modelo errou num lote, guarda o que passar no filtro e
/// marca imediatamente ditados e falas de reunião como revisados.
fn compare_batch(
    key: &str,
    llm_model: &str,
    cfg: &config::AssistantConfig,
    manual: &[String],
    model_id: &str,
    batch: &[Pair],
    report: &mut LearnReport,
) -> Result<(), String> {
    let known = store::custom_words_for(Some(model_id), manual);
    let answer = ask_llm(key, llm_model, &cfg.privacy, &render_batch(batch, &known))?;
    let findings = parse_findings(&answer)?;
    let hits = filter_candidates(&findings.words, batch, manual);
    let suspects = filter_suspects(&findings.unknown, batch, &known, &hits);
    if !hits.is_empty() || !suspects.is_empty() {
        let now = store::now();
        let mut learned_before = Vec::new();
        store::update(|vocabulary| {
            let model = vocabulary.models.entry(model_id.to_owned()).or_default();
            learned_before = model.words.iter().map(|w| w.word.clone()).collect();
            store::record_hits(model, &hits, now, MAX_WORDS_PER_MODEL);
            store::record_suspects(model, &suspects, now, MAX_SUSPECTS_PER_MODEL);
        })?;
        for hit in hits {
            let map = if contains_ignoring_case(&learned_before, &hit.word) {
                &mut report.reinforced
            } else {
                &mut report.learned
            };
            push_unique_word(map, model_id, hit.word);
        }
        for suspect in suspects {
            push_unique_word(&mut report.suspects, model_id, suspect.heard_as);
        }
    }
    let mut dictation_ids: Vec<i64> = Vec::new();
    let mut meeting_keys: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for pair in batch {
        match &pair.source {
            Source::Dictation(id) => dictation_ids.push(*id),
            Source::Meeting { dir, key } => {
                meeting_keys
                    .entry(dir.clone())
                    .or_default()
                    .push(key.clone());
            }
        }
    }
    dictation::mark_vocabulary_reviewed(&dictation_ids)?;
    for (dir, keys) in meeting_keys {
        meetings::mark_lines_reviewed(&dir, &keys)?;
    }
    Ok(())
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
        max_tokens: 4000,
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

/// Divide `pairs` em pedidos de no máximo `max_chars` caracteres e `max_pairs`
/// trechos cada, nunca vazios.
fn build_batches(pairs: Vec<Pair>, max_chars: usize, max_pairs: usize) -> Vec<Vec<Pair>> {
    let max_pairs = max_pairs.max(1);
    let mut batches: Vec<Vec<Pair>> = Vec::new();
    let mut size = 0;
    for pair in pairs {
        let pair_size = pair.size();
        let full = batches
            .last()
            .is_some_and(|b| b.len() >= max_pairs || (size + pair_size > max_chars && size > 0));
        if batches.is_empty() || full {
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

const SYSTEM_PROMPT: &str = "Você ajuda a calibrar um modelo de reconhecimento de fala (o modelo de voz). \
Cada trecho é um ditado ou uma fala de reunião, e para cada um você recebe:\n\
A: o que o modelo de voz transcreveu (pode ter erros);\n\
B (às vezes): a transcrição do mesmo áudio por um modelo mais preciso (referência);\n\
C (às vezes): o texto final revisado.\n\
1. Em \"words\", liste os termos que o modelo de voz escreveu errado e que valeria ensinar a ele como vocabulário: \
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
            "Trecho {}\nA: {}\n",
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
            source: Source::Dictation(id),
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
        let batches = build_batches(pairs, 16, 10);
        assert_eq!(
            batches.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![2, 2, 1]
        );

        // Respeita também o limite de quantidade de trechos mesmo com textos curtos.
        let many = (0..7).map(|i| pair(i, "a", Some("b"), None)).collect();
        let by_count = build_batches(many, 10_000, 3);
        assert_eq!(
            by_count.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![3, 3, 1]
        );
    }

    #[test]
    fn ditados_e_reunioes_viram_blocos_menores() {
        let dictations: Vec<dictation::VocabularySample> = (1..=35)
            .map(|id| dictation::VocabularySample {
                id,
                stt_model: Some("parakeet-ultra-int8".into()),
                raw_text: format!("ditado {id}"),
                post_processed: None,
                audio_path: None,
            })
            .collect();
        let lines: Vec<meetings::MeetingLine> = (0..32)
            .map(|i| {
                let entry = crate::assistant::meeting::writer::TranscriptEntry {
                    start_ms: (i as u64) * 10_000,
                    end_ms: (i as u64) * 10_000 + 5_000,
                    speaker: "Outros".into(),
                    channel: Channel::System,
                    text: format!("fala longa numero {i} da reuniao"),
                };
                meetings::MeetingLine {
                    index: i,
                    key: meetings::line_key(&entry),
                    entry,
                    revised: None,
                }
            })
            .collect();
        let meeting = MeetingSample {
            dir: PathBuf::from("/tmp/reuniao"),
            stt_model: Some("parakeet-ultra-int8".into()),
            lines,
            skipped_keys: vec!["outros:0-1000".into()],
        };

        let blocks = build_work_blocks(dictations, vec![meeting], "parakeet-ultra-int8");
        // 35 ditados -> 15 + 15 + 5 = 3 blocos; 32 falas -> 15 + 15 + 2 = 3 blocos.
        let sizes: Vec<usize> = blocks.iter().map(|b| b.samples.len()).collect();
        assert_eq!(sizes, vec![15, 15, 5, 15, 15, 2]);
        assert!(blocks[3].meeting_skipped.is_some());
        assert!(blocks[4].meeting_skipped.is_none());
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
