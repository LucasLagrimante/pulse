//! Reuniões como fonte do aprendizado de palavras. Cada reunião já guarda o
//! áudio dos dois canais (`eu-NNN.wav`, `outros-NNN.wav`, em blocos de 5 min)
//! e as falas com início e fim, então cada fala pode ser recortada e relida
//! pelo modelo de referência, como um ditado.
//!
//! O quanto de cada reunião já foi lido fica em `vocabulario.json`, na pasta
//! dela, junto com o modelo de voz que a transcreveu: uma reunião longa é lida
//! aos poucos, em várias execuções, sempre de onde parou.

use crate::assistant::meeting::history;
use crate::assistant::meeting::segmenter::SAMPLE_RATE;
use crate::assistant::meeting::writer::{self, Channel, TranscriptEntry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const PROGRESS_FILE: &str = "vocabulario.json";
/// Mesmo tamanho de bloco de `writer::ChunkedWavWriter`.
const CHUNK_SAMPLES: u64 = 300 * SAMPLE_RATE as u64;
const WAV_HEADER_BYTES: u64 = 44;
/// Falas mais curtas não valem a releitura: "sim", "tá bom", "pode ser".
const MIN_WORDS: usize = 4;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Progress {
    /// Modelo de voz que transcreveu a reunião ao vivo.
    stt_model: Option<String>,
    /// Falas lidas, na ordem de início (as primeiras `reviewed`).
    reviewed: usize,
    /// Chaves estáveis (`canal:inicio-fim`) das falas já revisadas, para nunca
    /// reenviar uma fala ou bloco já aprendido mesmo com falhas pontuais.
    #[serde(default)]
    reviewed_keys: BTreeSet<String>,
}

/// Identificador estável de uma fala de reunião (canal + intervalo em ms).
pub fn line_key(entry: &TranscriptEntry) -> String {
    format!(
        "{}:{}-{}",
        entry.channel.file_prefix(),
        entry.start_ms,
        entry.end_ms
    )
}

fn is_reviewed(progress: &Progress, index: usize, entry: &TranscriptEntry) -> bool {
    index < progress.reviewed || progress.reviewed_keys.contains(&line_key(entry))
}

fn read_progress(dir: &Path) -> Progress {
    fs::read_to_string(dir.join(PROGRESS_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_progress(dir: &Path, progress: &Progress) -> Result<(), String> {
    let text = serde_json::to_string_pretty(progress).map_err(|e| e.to_string())?;
    fs::write(dir.join(PROGRESS_FILE), text).map_err(|e| e.to_string())
}

/// Anota o modelo de voz da reunião que começa a gravar em `dir`.
pub fn record_model(dir: &Path, model_id: &str) {
    let mut progress = read_progress(dir);
    progress.stt_model = Some(model_id.to_owned());
    let _ = write_progress(dir, &progress);
}

/// O modelo de voz que transcreveu a reunião, quando anotado.
pub fn meeting_model(dir: &Path) -> Option<String> {
    read_progress(dir).stt_model.filter(|m| !m.is_empty())
}

/// Marca como lidas as falas identificadas por `keys`, salvando imediatamente
/// no `vocabulario.json` da reunião e avançando `reviewed` onde for contíguo.
pub fn mark_lines_reviewed(dir: &Path, keys: &[String]) -> Result<(), String> {
    if keys.is_empty() {
        return Ok(());
    }
    let mut progress = read_progress(dir);
    let mut changed = false;
    for key in keys {
        if progress.reviewed_keys.insert(key.clone()) {
            changed = true;
        }
    }
    let entries = load_entries(dir);
    while progress.reviewed < entries.len()
        && progress
            .reviewed_keys
            .contains(&line_key(&entries[progress.reviewed]))
    {
        progress.reviewed += 1;
        changed = true;
    }
    if changed {
        write_progress(dir, &progress)?;
    }
    Ok(())
}

/// Uma fala de reunião a reler.
#[derive(Clone, Debug)]
pub struct MeetingLine {
    pub index: usize,
    pub key: String,
    pub entry: TranscriptEntry,
    /// A mesma fala na transcrição revisada pela IA, quando existe.
    pub revised: Option<String>,
}

/// As falas de uma reunião ainda não lidas, a partir de onde parou.
#[derive(Clone, Debug)]
pub struct MeetingSample {
    pub dir: PathBuf,
    pub stt_model: Option<String>,
    pub lines: Vec<MeetingLine>,
    /// Chaves das falas curtas (`< MIN_WORDS`) puladas no caminho, para marcar
    /// como revisadas junto com os blocos da reunião.
    pub skipped_keys: Vec<String>,
}

/// As falas da reunião em ordem de início: a transcrição final quando existe.
fn load_entries(dir: &Path) -> Vec<TranscriptEntry> {
    let final_path = dir.join("transcript-final.jsonl");
    let mut entries = if final_path.is_file() {
        writer::load_jsonl(&final_path)
    } else {
        writer::load_jsonl(&dir.join("transcript.jsonl"))
    };
    entries.sort_by_key(|e| e.start_ms);
    entries
}

/// O texto de cada fala em `transcricao-revisada.md`, na mesma ordem das
/// falas. `None` se a revisão não existe ou não bate fala a fala: só a que
/// partiu da transcrição final (já em ordem de início) bate.
fn load_revised(dir: &Path, count: usize) -> Option<Vec<String>> {
    if !dir.join("transcript-final.jsonl").is_file() {
        return None;
    }
    let text = fs::read_to_string(dir.join("transcricao-revisada.md")).ok()?;
    let lines: Vec<String> = text
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("- **[")?;
            let (_, text) = rest.split_once(":** ")?;
            Some(text.trim().to_owned())
        })
        .collect();
    (lines.len() == count).then_some(lines)
}

fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

fn has_audio(dir: &Path) -> bool {
    dir.join("eu-001.wav").is_file() || dir.join("outros-001.wav").is_file()
}

/// Pastas de reunião, da mais recente para a mais antiga, sem a que grava.
fn meeting_dirs(root: &Path, active: Option<&str>) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .filter(|p| active.is_none_or(|name| p.file_name().and_then(|n| n.to_str()) != Some(name)))
        .collect();
    dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    dirs
}

/// O que falta ler de uma reunião, até `budget_ms` de fala. `None` quando não
/// há nada a ler (ou não há com o que comparar).
fn pending_in(dir: &Path, budget_ms: u64) -> Option<MeetingSample> {
    let progress = read_progress(dir);
    let entries = load_entries(dir);
    if progress.reviewed >= entries.len() {
        return None;
    }
    let revised = load_revised(dir, entries.len());
    if !has_audio(dir) && revised.is_none() {
        return None;
    }
    let mut lines = Vec::new();
    let mut skipped_keys = Vec::new();
    let mut spent = 0u64;
    for (index, entry) in entries.into_iter().enumerate() {
        if is_reviewed(&progress, index, &entry) {
            continue;
        }
        if spent >= budget_ms {
            break;
        }
        let key = line_key(&entry);
        if word_count(&entry.text) < MIN_WORDS {
            skipped_keys.push(key);
            continue;
        }
        spent += entry.end_ms.saturating_sub(entry.start_ms);
        lines.push(MeetingLine {
            index,
            key,
            revised: revised.as_ref().and_then(|r| r.get(index).cloned()),
            entry,
        });
    }
    if lines.is_empty() {
        return None;
    }
    Some(MeetingSample {
        dir: dir.to_path_buf(),
        stt_model: progress.stt_model.filter(|m| !m.is_empty()),
        lines,
        skipped_keys,
    })
}

fn pending_in_root(root: &Path, active: Option<&str>, budget_ms: u64) -> Vec<MeetingSample> {
    let mut out = Vec::new();
    let mut left = budget_ms;
    for dir in meeting_dirs(root, active) {
        if left == 0 {
            break;
        }
        if let Some(sample) = pending_in(&dir, left) {
            let spent: u64 = sample
                .lines
                .iter()
                .map(|l| l.entry.end_ms.saturating_sub(l.entry.start_ms))
                .sum();
            left = left.saturating_sub(spent);
            out.push(sample);
        }
    }
    out
}

/// Reuniões com falas a ler, até `budget_ms` de fala no total.
pub fn pending(budget_ms: u64) -> Vec<MeetingSample> {
    let active = crate::assistant::meeting::recording_name();
    pending_in_root(&history::meetings_root(), active.as_deref(), budget_ms)
}

/// Quantas reuniões ainda têm falas a ler.
pub fn count_pending() -> u32 {
    let active = crate::assistant::meeting::recording_name();
    meeting_dirs(&history::meetings_root(), active.as_deref())
        .iter()
        .filter(|dir| pending_in(dir, 1).is_some())
        .count() as u32
}

/// As amostras de `start_ms` a `end_ms` de um canal da reunião, juntando os
/// blocos de 5 min em que a fala cair.
pub fn read_samples(dir: &Path, channel: Channel, start_ms: u64, end_ms: u64) -> Vec<f32> {
    let rate = SAMPLE_RATE as u64;
    let mut at = start_ms * rate / 1000;
    let end = end_ms * rate / 1000;
    let mut out = Vec::with_capacity(end.saturating_sub(at) as usize);
    while at < end {
        let chunk = at / CHUNK_SAMPLES;
        let offset = at % CHUNK_SAMPLES;
        let take = (end - at).min(CHUNK_SAMPLES - offset);
        let path = dir.join(format!("{}-{:03}.wav", channel.file_prefix(), chunk + 1));
        let Ok(mut file) = File::open(&path) else {
            break;
        };
        if file
            .seek(SeekFrom::Start(WAV_HEADER_BYTES + offset * 2))
            .is_err()
        {
            break;
        }
        let mut bytes = Vec::with_capacity(take as usize * 2);
        if file.take(take * 2).read_to_end(&mut bytes).is_err() {
            break;
        }
        out.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b) as f32 / i16::MAX as f32),
        );
        if (bytes.len() as u64) < take * 2 {
            break;
        }
        at += take;
    }
    out
}

/// Grava `samples` como PCM `f32` em `path`, o formato que o processo de voz relê.
pub fn write_pcm(path: &Path, samples: &[f32]) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    fs::write(path, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use writer::ChunkedWavWriter;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pulse-vocab-meeting-{tag}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
        TranscriptEntry {
            start_ms,
            end_ms,
            speaker: "Outros".into(),
            channel: Channel::System,
            text: text.into(),
        }
    }

    fn write_transcript(dir: &Path, entries: &[TranscriptEntry]) {
        let body: String = entries
            .iter()
            .map(|e| serde_json::to_string(e).unwrap() + "\n")
            .collect();
        fs::write(dir.join("transcript.jsonl"), body).unwrap();
    }

    #[test]
    fn le_a_fala_que_atravessa_dois_blocos_de_audio() {
        let dir = temp_dir("wav");
        let mut wav = ChunkedWavWriter::new(dir.clone(), "outros");
        // Cada amostra guarda de que segundo ela é, para conferir o recorte.
        let total = CHUNK_SAMPLES + 2 * SAMPLE_RATE as u64;
        let samples: Vec<f32> = (0..total)
            .map(|i| (i / SAMPLE_RATE as u64) as f32 / 1000.0)
            .collect();
        for block in samples.chunks(4000) {
            wav.write_samples(block).unwrap();
        }
        wav.finish_current();
        assert!(dir.join("outros-002.wav").is_file());

        let read = read_samples(&dir, Channel::System, 299_000, 301_000);
        assert_eq!(read.len(), 2 * SAMPLE_RATE as usize);
        assert!((read[0] - 0.299).abs() < 0.001);
        assert!((read[read.len() - 1] - 0.300).abs() < 0.001);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn continua_de_onde_parou_e_pula_falas_curtas() {
        let root = temp_dir("root");
        let dir = root.join("2026-12-14_10-00-00");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("outros-001.wav"), b"").unwrap();
        write_transcript(
            &dir,
            &[
                entry(0, 1_000, "sim"),
                entry(2_000, 6_000, "o jay que grid travou de novo hoje"),
                entry(7_000, 9_000, "tá bom"),
                entry(10_000, 14_000, "abre o pulse e confere o relatório"),
            ],
        );
        record_model(&dir, "parakeet-ultra-int8");

        let pending = pending_in_root(&root, None, 60_000);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].stt_model.as_deref(), Some("parakeet-ultra-int8"));
        let indexes: Vec<usize> = pending[0].lines.iter().map(|l| l.index).collect();
        assert_eq!(indexes, vec![1, 3]);
        assert_eq!(pending[0].skipped_keys.len(), 2);

        // Com pouco orçamento, lê só a primeira fala longa e para nela.
        let short = pending_in_root(&root, None, 1_000);
        assert_eq!(short[0].lines.len(), 1);
        assert_eq!(short[0].lines[0].index, 1);

        // Marca a primeira fala longa (e a curta anterior): na próxima vez vem só a fala 3.
        let mut first_keys = short[0].skipped_keys.clone();
        first_keys.push(short[0].lines[0].key.clone());
        mark_lines_reviewed(&dir, &first_keys).unwrap();
        let rest = pending_in_root(&root, None, 60_000);
        assert_eq!(rest[0].lines.len(), 1);
        assert_eq!(rest[0].lines[0].index, 3);

        let mut rest_keys = rest[0].skipped_keys.clone();
        rest_keys.push(rest[0].lines[0].key.clone());
        mark_lines_reviewed(&dir, &rest_keys).unwrap();
        assert!(pending_in_root(&root, None, 60_000).is_empty());
        assert_eq!(meeting_model(&dir).as_deref(), Some("parakeet-ultra-int8"));

        // A reunião que está gravando fica de fora.
        fs::write(dir.join(PROGRESS_FILE), "{}").unwrap();
        assert!(pending_in_root(&root, Some("2026-12-14_10-00-00"), 60_000).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fala_nao_revisada_no_meio_nao_faz_reenviar_as_que_ja_foram_aprendidas() {
        let dir = temp_dir("gap");
        fs::write(dir.join("outros-001.wav"), b"").unwrap();
        let e0 = entry(0, 4_000, "primeira fala longa que falhou no meio");
        let e1 = entry(5_000, 9_000, "segunda fala longa que ja foi aprendida");
        let e2 = entry(10_000, 14_000, "terceira fala longa que tambem aprendeu");
        write_transcript(&dir, &[e0.clone(), e1.clone(), e2.clone()]);

        // Mesmo sem marcar e0, marcar e1 e e2 impede que elas voltem.
        mark_lines_reviewed(&dir, &[line_key(&e1), line_key(&e2)]).unwrap();
        let pending = pending_in(&dir, 60_000).unwrap();
        let indexes: Vec<usize> = pending.lines.iter().map(|l| l.index).collect();
        assert_eq!(indexes, vec![0]);

        // Ao marcar e0, a reunião zera completamente e avança `reviewed`.
        mark_lines_reviewed(&dir, &[line_key(&e0)]).unwrap();
        assert!(pending_in(&dir, 60_000).is_none());
        assert_eq!(read_progress(&dir).reviewed, 3);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reuniao_so_com_falas_curtas_nao_conta_como_pendente() {
        let dir = temp_dir("short-only");
        fs::write(dir.join("outros-001.wav"), b"").unwrap();
        write_transcript(&dir, &[entry(0, 1_000, "sim"), entry(2_000, 3_000, "ok")]);
        assert!(pending_in(&dir, 60_000).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn revisao_da_ia_vale_fala_a_fala_so_quando_bate() {
        let dir = temp_dir("revised");
        let entries = [
            entry(0, 4_000, "o jay que grid travou de novo"),
            entry(5_000, 9_000, "abre o pulse e confere tudo"),
        ];
        write_transcript(&dir, &entries);
        fs::write(
            dir.join("transcricao-revisada.md"),
            writer::render_markdown(&entries),
        )
        .unwrap();
        // Revisão sem a transcrição final pode estar fora de ordem: não vale.
        assert_eq!(load_revised(&dir, 2), None);
        writer::write_final_transcript(&dir, &entries).unwrap();
        fs::write(
            dir.join("transcricao-revisada.md"),
            writer::render_markdown(&[
                entry(0, 4_000, "O jqGrid travou de novo."),
                entry(5_000, 9_000, "Abre o Pulse e confere tudo."),
            ]),
        )
        .unwrap();
        // Sem áudio, a revisão basta como evidência.
        let sample = pending_in(&dir, 60_000).unwrap();
        assert_eq!(
            sample.lines[0].revised.as_deref(),
            Some("O jqGrid travou de novo.")
        );
        assert_eq!(load_revised(&dir, 3), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reuniao_sem_audio_nem_revisao_fica_de_fora() {
        let dir = temp_dir("bare");
        write_transcript(&dir, &[entry(0, 4_000, "o jay que grid travou de novo")]);
        assert!(pending_in(&dir, 60_000).is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
