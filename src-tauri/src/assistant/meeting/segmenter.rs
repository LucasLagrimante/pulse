//! Segmentador de falas para reuniões (energia + hangover + teto de 20 s).
//!
//! Recebe blocos contínuos de 16 kHz mono (`f32`) de cada canal (`Eu` ou `Outros`)
//! e emite `Utterance { start_ms, end_ms, samples }` prontas para transcrição.

pub const SAMPLE_RATE: u32 = 16_000;
const MIN_UTTERANCE_SAMPLES: usize = (SAMPLE_RATE as usize * 300) / 1000; // 300 ms
const MAX_UTTERANCE_SAMPLES: usize = SAMPLE_RATE as usize * 20; // 20 s
const HANGOVER_SAMPLES: usize = (SAMPLE_RATE as usize * 800) / 1000; // 800 ms
const PRE_ROLL_SAMPLES: usize = (SAMPLE_RATE as usize * 250) / 1000; // 250 ms
const SPEECH_RMS_THRESHOLD: f32 = 0.012;

#[derive(Debug, Clone)]
pub struct Utterance {
    pub start_ms: u64,
    pub end_ms: u64,
    pub samples: Vec<f32>,
}

pub struct Segmenter {
    total_samples: u64,
    pre_roll: Vec<f32>,
    active: Vec<f32>,
    active_start_sample: u64,
    silence_tail: usize,
    in_speech: bool,
}

impl Segmenter {
    pub fn new() -> Self {
        Self {
            total_samples: 0,
            pre_roll: Vec::with_capacity(PRE_ROLL_SAMPLES),
            active: Vec::new(),
            active_start_sample: 0,
            silence_tail: 0,
            in_speech: false,
        }
    }

    /// Calcula o RMS normalizado (0.0..=1.0) de um bloco de áudio.
    pub fn block_rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
        (sum_sq / samples.len() as f32).sqrt().clamp(0.0, 1.0)
    }

    /// Alimenta um bloco de amostras 16 kHz e retorna falas concluídas.
    pub fn push(&mut self, block: &[f32]) -> Vec<Utterance> {
        let mut ready = Vec::new();
        if block.is_empty() {
            return ready;
        }
        let rms = Self::block_rms(block);
        let is_speech = rms >= SPEECH_RMS_THRESHOLD;

        if !self.in_speech {
            if is_speech {
                self.in_speech = true;
                self.silence_tail = 0;
                let pre_len = self.pre_roll.len() as u64;
                self.active_start_sample = self.total_samples.saturating_sub(pre_len);
                self.active.clear();
                self.active.extend_from_slice(&self.pre_roll);
                self.active.extend_from_slice(block);
            } else {
                self.pre_roll.extend_from_slice(block);
                if self.pre_roll.len() > PRE_ROLL_SAMPLES {
                    let excess = self.pre_roll.len() - PRE_ROLL_SAMPLES;
                    self.pre_roll.drain(..excess);
                }
            }
        } else {
            self.active.extend_from_slice(block);
            if is_speech {
                self.silence_tail = 0;
            } else {
                self.silence_tail += block.len();
            }

            let reached_max = self.active.len() >= MAX_UTTERANCE_SAMPLES;
            let ended_by_silence = self.silence_tail >= HANGOVER_SAMPLES;
            if reached_max || ended_by_silence {
                if let Some(u) = self.take_utterance() {
                    ready.push(u);
                }
                self.in_speech = false;
                self.silence_tail = 0;
                self.pre_roll.clear();
            }
        }

        self.total_samples += block.len() as u64;
        ready
    }

    /// Libera qualquer fala ainda aberta ao encerrar a gravação.
    pub fn flush(&mut self) -> Option<Utterance> {
        if !self.in_speech {
            return None;
        }
        self.in_speech = false;
        self.silence_tail = 0;
        self.take_utterance()
    }

    fn take_utterance(&mut self) -> Option<Utterance> {
        let samples = std::mem::take(&mut self.active);
        if samples.len() < MIN_UTTERANCE_SAMPLES {
            return None;
        }
        let start_ms = (self.active_start_sample * 1000) / SAMPLE_RATE as u64;
        let dur_ms = (samples.len() as u64 * 1000) / SAMPLE_RATE as u64;
        Some(Utterance {
            start_ms,
            end_ms: start_ms + dur_ms,
            samples,
        })
    }
}

impl Default for Segmenter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_speech_followed_by_hangover_silence() {
        let mut seg = Segmenter::new();
        let speech = vec![0.1_f32; 1600]; // 100ms
        let silence = vec![0.0_f32; 1600]; // 100ms

        // 200ms silêncio inicial
        assert!(seg.push(&silence).is_empty());
        assert!(seg.push(&silence).is_empty());

        // 500ms de fala
        for _ in 0..5 {
            assert!(seg.push(&speech).is_empty());
        }

        // 800ms de silêncio -> fecha a fala
        let mut emitted = Vec::new();
        for _ in 0..8 {
            emitted.extend(seg.push(&silence));
        }
        assert_eq!(emitted.len(), 1);
        assert!(emitted[0].end_ms > emitted[0].start_ms);
        assert!(emitted[0].samples.len() >= MIN_UTTERANCE_SAMPLES);
    }
}
