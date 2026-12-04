//! Escrita crash-safe de áudio (WAV 16 kHz mono 16-bit em chunks de 5 min) e
//! transcrições (`transcript.jsonl`, `transcript.md`, `transcript-final.md`,
//! `transcript.srt`, `participantes.txt`) no mesmo formato do fork do Handy.

use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::segmenter::SAMPLE_RATE;

const CHUNK_SECONDS: u64 = 300;
const CHUNK_SAMPLES: u64 = CHUNK_SECONDS * SAMPLE_RATE as u64;
const FLUSH_EVERY_SAMPLES: u64 = 5 * SAMPLE_RATE as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Mic,
    System,
}

impl Channel {
    pub fn default_speaker(self) -> &'static str {
        match self {
            Channel::Mic => "Eu",
            Channel::System => "Outros",
        }
    }

    pub fn file_prefix(self) -> &'static str {
        match self {
            Channel::Mic => "eu",
            Channel::System => "outros",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranscriptEntry {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker: String,
    pub channel: Channel,
    pub text: String,
}

/// Gravador de WAV 16 kHz mono 16-bit PCM em chunks rotacionados e crash-safe.
pub struct ChunkedWavWriter {
    dir: PathBuf,
    prefix: &'static str,
    chunk_idx: u32,
    file: Option<File>,
    samples_in_chunk: u64,
    since_flush: u64,
}

impl ChunkedWavWriter {
    pub fn new(dir: PathBuf, prefix: &'static str) -> Self {
        Self {
            dir,
            prefix,
            chunk_idx: 0,
            file: None,
            samples_in_chunk: 0,
            since_flush: 0,
        }
    }

    fn open_next(&mut self) -> Result<(), String> {
        self.finish_current();
        self.chunk_idx += 1;
        let path = self
            .dir
            .join(format!("{}-{:03}.wav", self.prefix, self.chunk_idx));
        let mut f = File::create(&path).map_err(|e| format!("Falha ao criar WAV: {e}"))?;
        write_wav_header(&mut f, 0).map_err(|e| e.to_string())?;
        self.file = Some(f);
        self.samples_in_chunk = 0;
        self.since_flush = 0;
        Ok(())
    }

    pub fn write_samples(&mut self, samples: &[f32]) -> Result<(), String> {
        if samples.is_empty() {
            return Ok(());
        }
        if self.file.is_none() || self.samples_in_chunk >= CHUNK_SAMPLES {
            self.open_next()?;
        }
        let Some(f) = self.file.as_mut() else {
            return Ok(());
        };
        let mut pcm = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            let clamped = s.clamp(-1.0, 1.0);
            let i = (clamped * i16::MAX as f32) as i16;
            pcm.extend_from_slice(&i.to_le_bytes());
        }
        f.write_all(&pcm).map_err(|e| e.to_string())?;
        self.samples_in_chunk += samples.len() as u64;
        self.since_flush += samples.len() as u64;
        if self.since_flush >= FLUSH_EVERY_SAMPLES {
            self.patch_header();
            self.since_flush = 0;
        }
        Ok(())
    }

    fn patch_header(&mut self) {
        if let Some(f) = self.file.as_mut() {
            let data_bytes = (self.samples_in_chunk * 2).min(u32::MAX as u64 - 44) as u32;
            if f.seek(SeekFrom::Start(0)).is_ok() {
                let _ = write_wav_header(f, data_bytes);
                let _ = f.seek(SeekFrom::End(0));
                let _ = f.flush();
            }
        }
    }

    pub fn finish_current(&mut self) {
        self.patch_header();
        if let Some(f) = self.file.take() {
            let _ = f.sync_data();
        }
    }
}

impl Drop for ChunkedWavWriter {
    fn drop(&mut self) {
        self.finish_current();
    }
}

fn write_wav_header(f: &mut File, data_bytes: u32) -> std::io::Result<()> {
    let riff_size = data_bytes.saturating_add(36);
    let byte_rate = SAMPLE_RATE * 2;
    let block_align: u16 = 2;
    let bits_per_sample: u16 = 16;
    let mut hdr = [0u8; 44];
    hdr[0..4].copy_from_slice(b"RIFF");
    hdr[4..8].copy_from_slice(&riff_size.to_le_bytes());
    hdr[8..12].copy_from_slice(b"WAVE");
    hdr[12..16].copy_from_slice(b"fmt ");
    hdr[16..20].copy_from_slice(&16u32.to_le_bytes());
    hdr[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    hdr[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    hdr[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    hdr[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    hdr[32..34].copy_from_slice(&block_align.to_le_bytes());
    hdr[34..36].copy_from_slice(&bits_per_sample.to_le_bytes());
    hdr[36..40].copy_from_slice(b"data");
    hdr[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    f.write_all(&hdr)
}

/// Gravador incremental de `transcript.jsonl` e `transcript.md` com `sync_data()`.
pub struct TranscriptWriter {
    dir: PathBuf,
}

impl TranscriptWriter {
    pub fn new(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(|e| format!("Falha ao criar pasta da reunião: {e}"))?;
        let md_path = dir.join("transcript.md");
        if !md_path.exists() {
            let header = format!(
                "# Transcrição da reunião ({})\n\n",
                dir.file_name().and_then(|s| s.to_str()).unwrap_or("")
            );
            fs::write(&md_path, header).map_err(|e| e.to_string())?;
        }
        Ok(Self { dir })
    }

    pub fn append(&self, entry: &TranscriptEntry) -> Result<(), String> {
        let json_line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        let mut jf = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("transcript.jsonl"))
            .map_err(|e| e.to_string())?;
        writeln!(jf, "{json_line}").map_err(|e| e.to_string())?;
        let _ = jf.sync_data();

        let mut mf = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("transcript.md"))
            .map_err(|e| e.to_string())?;
        writeln!(
            mf,
            "- **[{}] {}:** {}",
            format_mmss(entry.start_ms),
            entry.speaker,
            entry.text.trim()
        )
        .map_err(|e| e.to_string())?;
        let _ = mf.sync_data();
        Ok(())
    }
}

pub fn load_jsonl(path: &Path) -> Vec<TranscriptEntry> {
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    content
        .lines()
        .filter_map(|line| serde_json::from_str::<TranscriptEntry>(line).ok())
        .collect()
}

pub fn write_final_transcript(dir: &Path, entries: &[TranscriptEntry]) -> Result<(), String> {
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|e| e.start_ms);

    let mut jsonl = String::new();
    for e in &sorted {
        if let Ok(line) = serde_json::to_string(e) {
            jsonl.push_str(&line);
            jsonl.push('\n');
        }
    }
    fs::write(dir.join("transcript-final.jsonl"), jsonl).map_err(|e| e.to_string())?;
    fs::write(dir.join("transcript-final.md"), render_markdown(&sorted))
        .map_err(|e| e.to_string())?;
    fs::write(dir.join("transcript.srt"), render_srt(&sorted)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn render_markdown(entries: &[TranscriptEntry]) -> String {
    let mut out = String::from("# Transcrição final\n\n");
    for e in entries {
        out.push_str(&format!(
            "- **[{}] {}:** {}\n",
            format_mmss(e.start_ms),
            e.speaker,
            e.text.trim()
        ));
    }
    out
}

pub fn render_srt(entries: &[TranscriptEntry]) -> String {
    let mut out = String::new();
    for (idx, e) in entries.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}: {}\n\n",
            idx + 1,
            format_srt_ts(e.start_ms),
            format_srt_ts(e.end_ms.max(e.start_ms + 500)),
            e.speaker,
            e.text.trim()
        ));
    }
    out
}

pub fn format_mmss(ms: u64) -> String {
    let total_secs = ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn format_srt_ts(ms: u64) -> String {
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    let rem = ms % 1000;
    format!("{h:02}:{m:02}:{s:02},{rem:03}")
}

/// Faz parse da lista de participantes informada pelo usuário (vírgula, `;`, quebra de linha ou `" e "`).
pub fn parse_participants(raw: &str) -> Vec<String> {
    let normalized = raw.replace([';', '\r'], "\n").replace(',', "\n");
    let mut out = Vec::new();
    for chunk in normalized.lines() {
        for part in chunk.split(" e ") {
            let name = part.trim();
            if !name.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
                out.push(name.to_owned());
            }
        }
    }
    out
}

pub fn save_participants(dir: &Path, raw: &str) -> Result<Vec<String>, String> {
    let list = parse_participants(raw);
    let path = dir.join("participantes.txt");
    if list.is_empty() {
        let _ = fs::remove_file(path);
    } else {
        fs::write(path, list.join("\n")).map_err(|e| e.to_string())?;
    }
    Ok(list)
}

pub fn load_participants(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("participantes.txt"))
        .map(|s| parse_participants(&s))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_participants_from_commas_lines_and_e() {
        let parsed = parse_participants("Lucas, Ana e Carlos\nMarina; Lucas");
        assert_eq!(parsed, vec!["Lucas", "Ana", "Carlos", "Marina"]);
    }

    #[test]
    fn renders_srt_and_markdown_cleanly() {
        let entries = vec![TranscriptEntry {
            start_ms: 65_200,
            end_ms: 68_500,
            speaker: "Eu".into(),
            channel: Channel::Mic,
            text: "Vamos começar.".into(),
        }];
        let srt = render_srt(&entries);
        assert!(srt.contains("00:01:05,200 --> 00:01:08,500"));
        assert!(srt.contains("Eu: Vamos começar."));
        let md = render_markdown(&entries);
        assert!(md.contains("- **[01:05] Eu:** Vamos começar."));
    }
}
