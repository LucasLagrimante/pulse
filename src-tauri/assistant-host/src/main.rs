//! `pulse-assistant-host`: processo de voz local do Pulse Assistente.
//!
//! Roda só enquanto o assistente estiver ativado. Recebe comandos JSON pela
//! entrada padrão e responde eventos pela saída padrão (`protocol.rs`). Sai
//! sozinho quando a entrada padrão fecha — ou seja, quando o Pulse morre.
//!
//! Threads:
//! - leitura da entrada padrão → canal do motor;
//! - motor (thread principal): VAD + reconhecimento de fala + embeddings;
//! - captura: dona do stream de microfone, aberto só enquanto ouve;
//! - fala: síntese Piper + stream de saída, aberto só enquanto fala.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod protocol;
mod voiceprint;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use protocol::{to_line, Command, Event, ModelPaths};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAMPLE_RATE: i32 = 16_000;
/// Áudio antes do início detectado pelo VAD (sílaba inicial fraca: "Pul-").
const PRE_ROLL: usize = (SAMPLE_RATE as usize * 60) / 100;
/// Quanto áudio recente fica guardado para a pré-gravação (em memória).
const RING_SAMPLES: usize = SAMPLE_RATE as usize * 40;
const VAD_WINDOW: usize = 512;
/// Intervalo da transcrição parcial ao vivo enquanto o usuário fala.
const PARTIAL_EVERY: Duration = Duration::from_millis(900);
/// Janela de áudio retranscrita a cada parcial (cauda do pedido).
const LIVE_WINDOW_SECONDS: usize = 12;
/// Duração máxima de cada fatia enviada ao reconhecedor offline.
/// Mantida abaixo de 30 s porque o encoder do Whisper no sherpa-onnx trunca
/// qualquer stream acima de 30 s; também evita crescimento quadrático de
/// memória/latência em modelos Conformer/Parakeet em ditados longos.
const ASR_CHUNK_MAX_SAMPLES: usize = SAMPLE_RATE as usize * 28;
/// Duração mínima antes de procurar uma pausa de baixa energia para fatiar.
const ASR_CHUNK_MIN_SAMPLES: usize = SAMPLE_RATE as usize * 18;
/// Cauda mínima desejada no último trecho para evitar pontas curtas (< 3 s)
/// isoladas que geram alucinações ou texto vazio no reconhecedor.
const ASR_CHUNK_MIN_TAIL: usize = SAMPLE_RATE as usize * 3;
/// Janela (200 ms) e passo (100 ms) usados para achar o vale de energia no corte.
const ASR_ENERGY_WINDOW: usize = (SAMPLE_RATE as usize * 200) / 1000;
const ASR_ENERGY_STEP: usize = (SAMPLE_RATE as usize * 100) / 1000;
/// Teto de áudio em fila (amostras mono na taxa do dispositivo). Se a
/// transcrição atrasar, o áudio antigo é descartado em vez de acumular: o
/// microfone é tempo real, não uma fila infinita.
const MAX_QUEUED_SAMPLES: usize = 192_000;

/// Devolve páginas livres do Working Set ao Windows após soltar modelos ONNX.
/// O alocador do ONNX Runtime retém grandes arenas no Working Set mesmo depois
/// do `drop`; pedir o trim explícito reduz a pegada imediatamente.
#[cfg(windows)]
fn trim_working_set() {
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn SetProcessWorkingSetSize(
            process: *mut std::ffi::c_void,
            min_size: usize,
            max_size: usize,
        ) -> i32;
    }
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(not(windows))]
fn trim_working_set() {}

fn emit(event: &Event) {
    let line = to_line(event);
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Grava o áudio do ditado em `.wav` (16 kHz mono 16-bit PCM, reproduzível no SO)
/// ou `.pcm` (f32 little-endian). Falha aqui não atrapalha o ditado.
fn save_audio(path: &Path, samples: &[f32]) {
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let bytes = if is_wav {
        encode_wav_i16(samples, SAMPLE_RATE as u32)
    } else {
        let mut raw = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        raw
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(if is_wav { "wav.tmp" } else { "pcm.tmp" });
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Codifica samples f32 [-1.0, 1.0] em WAV mono 16-bit PCM.
fn encode_wav_i16(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2).min(u32::MAX as usize - 44) as u32;
    let riff_size = data_bytes.saturating_add(36);
    let byte_rate = sample_rate * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block_align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits_per_sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples.iter().take((data_bytes / 2) as usize) {
        let i = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&i.to_le_bytes());
    }
    out
}

/// Decodifica WAV (16-bit PCM ou 32-bit float) ou PCM f32 little-endian cru.
fn decode_audio_bytes(bytes: &[u8]) -> Result<Vec<f32>, &'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        let mut offset = 12;
        let mut audio_format: u16 = 1;
        let mut bits_per_sample: u16 = 16;
        while offset + 8 <= bytes.len() {
            let chunk_id = &bytes[offset..offset + 4];
            let chunk_size = u32::from_le_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            let data_start = offset + 8;
            let data_end = data_start.saturating_add(chunk_size).min(bytes.len());
            if chunk_id == b"fmt " && data_end - data_start >= 16 {
                audio_format = u16::from_le_bytes([bytes[data_start], bytes[data_start + 1]]);
                bits_per_sample =
                    u16::from_le_bytes([bytes[data_start + 14], bytes[data_start + 15]]);
            } else if chunk_id == b"data" {
                let payload = &bytes[data_start..data_end];
                return match (audio_format, bits_per_sample) {
                    (1, 16) => Ok(payload
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&c| i16::from_le_bytes(c) as f32 / i16::MAX as f32)
                        .collect()),
                    (3, 32) => Ok(payload
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&c| f32::from_le_bytes(c))
                        .collect()),
                    _ => Err("Formato WAV não suportado."),
                };
            }
            // Chunks WAV têm alinhamento par (padding de 1 byte quando ímpar).
            offset = data_end + (chunk_size & 1);
        }
        return Err("Arquivo WAV sem dados de áudio.");
    }
    if bytes.len() < 4 || bytes.len() % 4 != 0 {
        return Err("Arquivo PCM inválido.");
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect())
}

fn emit_error(stage: &str, message: impl Into<String>, id: Option<u64>) {
    emit(&Event::Error {
        stage: stage.to_owned(),
        message: message.into(),
        id,
    });
}

enum Msg {
    Cmd(Command),
    Eof,
    /// A última frase da fila terminou de tocar (ou foi descartada).
    SpeechDone,
}

/// Áudio capturado com a geração da escuta a que pertence. A geração evita
/// que amostras gravadas antes de um `ListenStart`/`ListenCancel` sejam
/// transcritas como se fossem a fala atual.
struct AudioChunk {
    epoch: u64,
    rate: u32,
    samples: Vec<f32>,
}

/// Fila limitada entre o callback do microfone (tempo real) e o motor.
/// O callback nunca bloqueia: se o motor estiver transcrevendo, o áudio mais
/// antigo sai da fila. Sem isso, uma transcrição lenta virava uma fila
/// infinita de minutos de fala e o atalho transcrevia o passado.
struct AudioQueue {
    chunks: VecDeque<AudioChunk>,
    samples: usize,
}

impl AudioQueue {
    fn new() -> Self {
        Self {
            chunks: VecDeque::new(),
            samples: 0,
        }
    }

    fn push(&mut self, epoch: u64, rate: u32, samples: Vec<f32>) {
        if samples.is_empty() {
            return;
        }
        self.samples += samples.len();
        self.chunks.push_back(AudioChunk {
            epoch,
            rate,
            samples,
        });
        while self.samples > MAX_QUEUED_SAMPLES && self.chunks.len() > 1 {
            if let Some(old) = self.chunks.pop_front() {
                self.samples = self.samples.saturating_sub(old.samples.len());
            }
        }
        // Um único bloco maior que o teto (raro): mantém só o fim, que é o
        // áudio mais recente.
        if self.samples > MAX_QUEUED_SAMPLES {
            if let Some(front) = self.chunks.front_mut() {
                let excess = self.samples - MAX_QUEUED_SAMPLES;
                if excess < front.samples.len() {
                    front.samples.drain(..excess);
                    self.samples -= excess;
                }
            }
        }
    }

    fn pop_front(&mut self) -> Option<AudioChunk> {
        let chunk = self.chunks.pop_front()?;
        self.samples = self.samples.saturating_sub(chunk.samples.len());
        Some(chunk)
    }

    fn clear(&mut self) {
        self.chunks.clear();
        self.samples = 0;
    }
}

fn push_audio(
    queue: &Arc<Mutex<AudioQueue>>,
    epoch: &Arc<AtomicU64>,
    rate: u32,
    samples: Vec<f32>,
) {
    let epoch = epoch.load(Ordering::SeqCst);
    if let Ok(mut q) = queue.lock() {
        q.push(epoch, rate, samples);
    }
}

// ---------------------------------------------------------------------------
// Captura de microfone
// ---------------------------------------------------------------------------

enum CaptureCtl {
    Open,
    Close,
}

/// Thread dona do stream de entrada (o `cpal::Stream` não é `Send`).
fn spawn_capture(queue: Arc<Mutex<AudioQueue>>, epoch: Arc<AtomicU64>) -> Sender<CaptureCtl> {
    let (tx, rx) = mpsc::channel::<CaptureCtl>();
    std::thread::Builder::new()
        .name("pulse-capture".into())
        .spawn(move || {
            let mut stream: Option<cpal::Stream> = None;
            while let Ok(ctl) = rx.recv() {
                match ctl {
                    CaptureCtl::Open if stream.is_none() => {
                        match open_input(queue.clone(), epoch.clone()) {
                            Ok(s) => stream = Some(s),
                            Err(e) => emit_error("microphone", e, None),
                        }
                    }
                    CaptureCtl::Open => {}
                    CaptureCtl::Close => stream = None,
                }
            }
        })
        .expect("thread de captura");
    tx
}

fn open_input(
    queue: Arc<Mutex<AudioQueue>>,
    epoch: Arc<AtomicU64>,
) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or("Nenhum microfone padrão encontrado.")?;
    let supported = device
        .default_input_config()
        .map_err(|e| format!("Configuração do microfone indisponível: {e}"))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels.max(1) as usize;
    let rate = config.sample_rate.0;
    let err_fn = |e: cpal::StreamError| emit_error("microphone_stream", e.to_string(), None);

    fn mono<T: Copy>(data: &[T], channels: usize, conv: impl Fn(T) -> f32) -> Vec<f32> {
        data.chunks(channels)
            .map(|frame| frame.iter().map(|&s| conv(s)).sum::<f32>() / channels as f32)
            .collect()
    }

    let stream = match format {
        cpal::SampleFormat::F32 => {
            let q = queue.clone();
            let e = epoch.clone();
            device.build_input_stream(
                &config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    push_audio(&q, &e, rate, mono(data, channels, |s| s));
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let q = queue.clone();
            let e = epoch.clone();
            device.build_input_stream(
                &config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    push_audio(&q, &e, rate, mono(data, channels, |s| s as f32 / 32768.0));
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let q = queue.clone();
            let e = epoch.clone();
            device.build_input_stream(
                &config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    push_audio(
                        &q,
                        &e,
                        rate,
                        mono(data, channels, |s| (s as f32 - 32768.0) / 32768.0),
                    );
                },
                err_fn,
                None,
            )
        }
        other => return Err(format!("Formato de microfone não suportado: {other:?}")),
    }
    .map_err(|e| format!("Não foi possível abrir o microfone: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("Não foi possível iniciar o microfone: {e}"))?;
    Ok(stream)
}

// ---------------------------------------------------------------------------
// Fala (TTS + reprodução)
// ---------------------------------------------------------------------------

enum SpeakCtl {
    Configure {
        tts_dir: Option<String>,
        rate: f32,
        threads: i32,
        sid: i32,
    },
    Job {
        id: u64,
        text: String,
    },
    Stop,
    Unload,
}

struct Playback {
    buffer: Mutex<VecDeque<f32>>,
    /// Quadros (mono, na taxa do dispositivo) já entregues ao dispositivo.
    played: AtomicU64,
}

fn spawn_speaker(engine: Sender<Msg>) -> Sender<SpeakCtl> {
    let (tx, rx) = mpsc::channel::<SpeakCtl>();
    std::thread::Builder::new()
        .name("pulse-speaker".into())
        .spawn(move || speaker_loop(rx, engine))
        .expect("thread de fala");
    tx
}

fn speaker_loop(rx: Receiver<SpeakCtl>, engine: Sender<Msg>) {
    let playback = Arc::new(Playback {
        buffer: Mutex::new(VecDeque::new()),
        played: AtomicU64::new(0),
    });
    let mut tts: Option<(sherpa_onnx::OfflineTts, TtsKind)> = None;
    let mut tts_dir: Option<String> = None;
    let mut rate = 1.0_f32;
    let mut threads = 2;
    let mut sid = -1;
    let mut output: Option<(cpal::Stream, u32)> = None;
    let mut pushed: u64 = 0;
    // (id, início, fim, já anunciada)
    let mut pending: VecDeque<(u64, u64, u64, bool)> = VecDeque::new();
    let mut idle_since = Instant::now();
    // O motor precisa saber que a própria voz saiu da caixa de som para
    // voltar a ouvir o microfone (senão o assistente se ouve e se ativa).
    let mut was_speaking = false;

    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(SpeakCtl::Configure {
                tts_dir: dir,
                rate: r,
                threads: t,
                sid: s,
            }) => {
                if dir != tts_dir {
                    tts = None;
                }
                tts_dir = dir;
                rate = r.clamp(0.6, 1.6);
                threads = t.clamp(1, 8);
                sid = s;
            }
            Ok(SpeakCtl::Unload) => {
                tts = None;
                output = None;
                if let Ok(mut b) = playback.buffer.lock() {
                    b.clear();
                    b.shrink_to_fit();
                }
                playback.played.store(pushed, Ordering::SeqCst);
                for (id, _, _, _) in pending.drain(..) {
                    emit(&Event::SpeakDone {
                        id,
                        interrupted: true,
                    });
                }
                trim_working_set();
            }
            Ok(SpeakCtl::Stop) => {
                if let Ok(mut b) = playback.buffer.lock() {
                    b.clear();
                }
                playback.played.store(pushed, Ordering::SeqCst);
                for (id, _, _, _) in pending.drain(..) {
                    emit(&Event::SpeakDone {
                        id,
                        interrupted: true,
                    });
                }
            }
            Ok(SpeakCtl::Job { id, text }) => {
                was_speaking = true;
                'job: {
                    if tts.is_none() {
                        match tts_dir.as_deref().map(|d| load_tts(d, threads)) {
                            Some(Ok(engine)) => tts = Some(engine),
                            Some(Err(e)) => {
                                emit_error("tts_load", e, Some(id));
                                emit(&Event::SpeakDone {
                                    id,
                                    interrupted: true,
                                });
                                break 'job;
                            }
                            None => {
                                emit_error("tts_load", "Voz local não instalada.", Some(id));
                                emit(&Event::SpeakDone {
                                    id,
                                    interrupted: true,
                                });
                                break 'job;
                            }
                        }
                    }
                    if output.is_none() {
                        match open_output(playback.clone()) {
                            Ok(o) => {
                                // Stream novo começa do zero.
                                playback.played.store(pushed, Ordering::SeqCst);
                                output = Some(o);
                            }
                            Err(e) => {
                                emit_error("speaker", e, Some(id));
                                emit(&Event::SpeakDone {
                                    id,
                                    interrupted: true,
                                });
                                break 'job;
                            }
                        }
                    }
                    let Some((engine, kind)) = tts.as_ref() else {
                        break 'job;
                    };
                    let device_rate = output.as_ref().map(|o| o.1).unwrap_or(48_000);
                    let config = generation_config(*kind, rate, sid);
                    let Some(audio) = engine.generate_with_config(
                        &text,
                        &config,
                        None::<fn(&[f32], f32) -> bool>,
                    ) else {
                        emit_error("tts_generate", "A síntese de voz falhou.", Some(id));
                        emit(&Event::SpeakDone {
                            id,
                            interrupted: true,
                        });
                        break 'job;
                    };
                    let samples =
                        resample(audio.samples(), audio.sample_rate(), device_rate as i32);
                    let start = pushed;
                    pushed += samples.len() as u64;
                    if let Ok(mut b) = playback.buffer.lock() {
                        b.extend(samples);
                    }
                    pending.push_back((id, start, pushed, false));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }

        // Anuncia início/fim conforme o dispositivo consome o buffer.
        let played = playback.played.load(Ordering::SeqCst);
        while let Some(front) = pending.front_mut() {
            if !front.3 && played >= front.1 {
                front.3 = true;
                emit(&Event::SpeakStarted { id: front.0 });
            }
            if played >= front.2 {
                emit(&Event::SpeakDone {
                    id: front.0,
                    interrupted: false,
                });
                pending.pop_front();
            } else {
                break;
            }
        }
        if !pending.is_empty() {
            idle_since = Instant::now();
        } else if output.is_some() && idle_since.elapsed() > Duration::from_secs(3) {
            // Fecha a saída quando ociosa: nada de stream aberto à toa.
            output = None;
        }
        let speaking_now = !pending.is_empty();
        if was_speaking && !speaking_now {
            let _ = engine.send(Msg::SpeechDone);
        }
        was_speaking = speaking_now;
    }
}

fn open_output(playback: Arc<Playback>) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("Nenhuma saída de áudio padrão encontrada.")?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("Configuração da saída de áudio indisponível: {e}"))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels.max(1) as usize;
    let rate = config.sample_rate.0;
    let err_fn = |e: cpal::StreamError| emit_error("speaker_stream", e.to_string(), None);

    fn fill<T: Copy>(
        data: &mut [T],
        channels: usize,
        playback: &Playback,
        conv: impl Fn(f32) -> T,
    ) {
        let mut taken = 0_u64;
        if let Ok(mut buffer) = playback.buffer.lock() {
            for frame in data.chunks_mut(channels) {
                let sample = match buffer.pop_front() {
                    Some(s) => {
                        taken += 1;
                        s
                    }
                    None => 0.0,
                };
                for slot in frame.iter_mut() {
                    *slot = conv(sample);
                }
            }
        }
        playback.played.fetch_add(taken, Ordering::SeqCst);
    }

    let stream = match format {
        cpal::SampleFormat::F32 => {
            let pb = playback;
            device.build_output_stream(
                &config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    fill(data, channels, &pb, |s| s)
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let pb = playback;
            device.build_output_stream(
                &config,
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    fill(data, channels, &pb, |s| {
                        (s.clamp(-1.0, 1.0) * 32767.0) as i16
                    })
                },
                err_fn,
                None,
            )
        }
        other => return Err(format!("Formato de saída não suportado: {other:?}")),
    }
    .map_err(|e| format!("Não foi possível abrir a saída de áudio: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("Não foi possível iniciar a saída de áudio: {e}"))?;
    Ok((stream, rate))
}

fn resample(samples: &[f32], from: i32, to: i32) -> Vec<f32> {
    if from == to || from <= 0 || to <= 0 {
        return samples.to_vec();
    }
    match sherpa_onnx::LinearResampler::create(from, to) {
        Some(r) => r.resample(samples, true),
        None => samples.to_vec(),
    }
}

fn find_file(dir: &Path, prefix: &str, prefer: &str) -> Option<String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()) == Some("onnx")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(prefix))
        })
        .collect();
    found.sort_by_key(|p| {
        !p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.contains(prefer))
    });
    found.first().map(|p| p.to_string_lossy().into_owned())
}

/// Família do modelo de voz, reconhecida pelos arquivos da pasta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TtsKind {
    /// Piper (VITS + espeak-ng).
    Vits,
    /// Kokoro multilíngue (vozes pt-BR 42..=44, fonemas pelo espeak-ng).
    Kokoro,
    /// Supertonic 3 (31 idiomas, 10 vozes; idioma por `extra.lang`).
    Supertonic,
}

/// Voz pt-BR padrão do Kokoro (`pf_dora`).
const KOKORO_DEFAULT_SID: i32 = 42;
/// Voz padrão do Supertonic 3 (`F1`; 0..=4 femininas, 5..=9 masculinas).
const SUPERTONIC_DEFAULT_SID: i32 = 0;

fn tts_kind(dir: &Path) -> TtsKind {
    if dir.join("tts.json").is_file() && dir.join("voice.bin").is_file() {
        TtsKind::Supertonic
    } else if dir.join("voices.bin").is_file() {
        TtsKind::Kokoro
    } else {
        TtsKind::Vits
    }
}

fn generation_config(kind: TtsKind, rate: f32, sid: i32) -> sherpa_onnx::GenerationConfig {
    let mut config = sherpa_onnx::GenerationConfig {
        speed: rate,
        ..Default::default()
    };
    match kind {
        TtsKind::Vits => {}
        TtsKind::Kokoro => {
            config.sid = if (0..=60).contains(&sid) {
                sid
            } else {
                KOKORO_DEFAULT_SID
            };
        }
        TtsKind::Supertonic => {
            config.sid = if (0..=9).contains(&sid) {
                sid
            } else {
                SUPERTONIC_DEFAULT_SID
            };
            config.num_steps = 8;
            let mut extra = std::collections::HashMap::new();
            extra.insert("lang".to_owned(), serde_json::json!("pt"));
            config.extra = Some(extra);
        }
    }
    config
}

fn path_str(p: PathBuf) -> Option<String> {
    Some(p.to_string_lossy().into_owned())
}

/// `<nome>-tokens.txt` identifica um modelo Whisper do sherpa-onnx.
fn whisper_tokens(dir: &Path) -> Option<String> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        name.ends_with("-tokens.txt")
            .then(|| e.path().to_string_lossy().into_owned())
    })
}

/// Arquivo `.onnx` cujo nome contém `part` (Whisper: `turbo-encoder.int8.onnx`).
fn find_named(dir: &Path, part: &str, prefer: &str) -> Option<String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()) == Some("onnx")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains(part))
        })
        .collect();
    found.sort_by_key(|p| {
        !p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.contains(prefer))
    });
    found.first().map(|p| p.to_string_lossy().into_owned())
}

fn load_tts(dir: &str, threads: i32) -> Result<(sherpa_onnx::OfflineTts, TtsKind), String> {
    let dir = Path::new(dir);
    let kind = tts_kind(dir);
    let espeak = dir.join("espeak-ng-data");
    let espeak = espeak
        .is_dir()
        .then(|| espeak.to_string_lossy().into_owned());
    let mut model = sherpa_onnx::OfflineTtsModelConfig {
        num_threads: threads,
        ..Default::default()
    };
    match kind {
        TtsKind::Vits => {
            model.vits = sherpa_onnx::OfflineTtsVitsModelConfig {
                model: Some(find_file(dir, "", "").ok_or("Modelo de voz (.onnx) não encontrado.")?),
                tokens: path_str(dir.join("tokens.txt")),
                data_dir: espeak,
                ..Default::default()
            };
        }
        TtsKind::Kokoro => {
            model.kokoro = sherpa_onnx::OfflineTtsKokoroModelConfig {
                model: Some(find_file(dir, "model", "int8").ok_or("Modelo Kokoro ausente.")?),
                voices: path_str(dir.join("voices.bin")),
                tokens: path_str(dir.join("tokens.txt")),
                data_dir: espeak,
                lang: Some("pt-br".into()),
                ..Default::default()
            };
        }
        TtsKind::Supertonic => {
            let part = |name: &str| {
                find_file(dir, name, "int8").ok_or(format!("Supertonic sem {name}.onnx"))
            };
            model.supertonic = sherpa_onnx::OfflineTtsSupertonicModelConfig {
                duration_predictor: Some(part("duration_predictor")?),
                text_encoder: Some(part("text_encoder")?),
                vector_estimator: Some(part("vector_estimator")?),
                vocoder: Some(part("vocoder")?),
                tts_json: path_str(dir.join("tts.json")),
                unicode_indexer: path_str(dir.join("unicode_indexer.bin")),
                voice_style: path_str(dir.join("voice.bin")),
            };
        }
    }
    let config = sherpa_onnx::OfflineTtsConfig {
        model,
        max_num_sentences: 1,
        ..Default::default()
    };
    let engine = sherpa_onnx::OfflineTts::create(&config)
        .ok_or_else(|| "Falha ao carregar a voz local.".to_owned())?;
    Ok((engine, kind))
}

// ---------------------------------------------------------------------------
// Motor: VAD + STT + embeddings
// ---------------------------------------------------------------------------

#[derive(PartialEq, Clone)]
enum Mode {
    Idle,
    Command {
        started: Instant,
        speech_at: Option<Instant>,
        wait: Duration,
        /// Ditado manual: não encerra automaticamente no silêncio (só em `ListenFlush`).
        manual_stop: bool,
    },
    Wake,
    /// Pedido já transcrito; segue ouvindo um possível complemento até
    /// `until` (ou até a resposta começar a ser falada).
    Continue {
        until: Instant,
    },
}

struct Engine {
    models: ModelPaths,
    threads: i32,
    vad: Option<sherpa_onnx::VoiceActivityDetector>,
    asr: Option<sherpa_onnx::OfflineRecognizer>,
    /// Modelo de referência do aprendizado de palavras (pasta, reconhecedor):
    /// carregado à parte para não trocar o modelo do ditado.
    reference_asr: Option<(String, sherpa_onnx::OfflineRecognizer)>,
    /// Arquivo onde o próximo `ListenFlush` grava o áudio do ditado.
    save_audio: Option<String>,
    embed: Option<model2vec_rs::model::StaticModel>,
    resampler: Option<(u32, sherpa_onnx::LinearResampler)>,
    pending: Vec<f32>,
    mode: Mode,
    wake_enabled: bool,
    max_speech: f32,
    /// Janela de complemento pedida no último `ListenStart`.
    continue_for: Duration,
    /// Áudio do pedido em andamento, para a transcrição parcial ao vivo.
    live: Vec<f32>,
    /// Tudo o que entrou no VAD nos últimos segundos: devolve o começo da
    /// fala que o VAD corta (pré-gravação). `ring[0]` é a amostra
    /// `ring_start` contada desde o último reset do VAD.
    ring: Vec<f32>,
    ring_start: usize,
    /// `Listening` só sai quando o primeiro áudio chega de verdade: antes
    /// disso o microfone ainda está abrindo e a fala se perderia.
    announce_listening: bool,
    /// Idioma fixo para modelos que aceitam (Whisper).
    language: String,
    last_partial: Instant,
    last_level: Instant,
    capture: Sender<CaptureCtl>,
    speaker: Sender<SpeakCtl>,
    /// Fila limitada do microfone e geração da escuta atual.
    queue: Arc<Mutex<AudioQueue>>,
    epoch: Arc<AtomicU64>,
    /// O assistente está falando: o microfone é ignorado para não transcrever
    /// a própria voz (que costuma dizer o nome "Pulse" e se auto-ativava).
    speaking: bool,
    speaking_muted: bool,
    /// Limite de fala com que o VAD foi criado (só recria quando muda).
    vad_max_speech: f32,
    /// O stream de microfone está aberto (mesmo em silêncio). Serve para
    /// dormir mais tempo quando ocioso, sem polling de 25 ms à toa.
    capture_open: bool,
    /// Treino do nome em andamento: a próxima transcrição leva a impressão
    /// acústica da fala.
    collect_voice: bool,
    /// Impressões acústicas do nome treinado (comparação da voz).
    templates: voiceprint::Templates,
}

impl Engine {
    fn ensure_vad(&mut self) -> Result<(), String> {
        if self.vad.is_some() {
            return Ok(());
        }
        let model = self
            .models
            .vad
            .clone()
            .ok_or("Detector de fala (VAD) não instalado.")?;
        let config = sherpa_onnx::VadModelConfig {
            silero_vad: sherpa_onnx::SileroVadModelConfig {
                model: Some(model),
                threshold: 0.5,
                // Pausa de raciocínio no meio da frase não encerra o pedido.
                min_silence_duration: 1.2,
                min_speech_duration: 0.25,
                window_size: VAD_WINDOW as i32,
                max_speech_duration: self.max_speech.max(5.0),
            },
            sample_rate: SAMPLE_RATE,
            num_threads: 1,
            ..Default::default()
        };
        self.vad = Some(
            sherpa_onnx::VoiceActivityDetector::create(&config, 30.0)
                .ok_or("Falha ao carregar o detector de fala.")?,
        );
        self.vad_max_speech = self.max_speech;
        // VAD novo conta amostras do zero: a pré-gravação recomeça junto.
        self.reset_ring();
        Ok(())
    }

    fn ensure_asr(&mut self) -> Result<(), String> {
        if self.asr.is_some() {
            return Ok(());
        }
        emit(&Event::AsrState {
            state: "loading".into(),
            error: None,
        });
        let result = self.load_asr();
        match result {
            Ok(recognizer) => {
                self.asr = Some(recognizer);
                emit(&Event::AsrState {
                    state: "ready".into(),
                    error: None,
                });
                Ok(())
            }
            Err(err) => {
                emit(&Event::AsrState {
                    state: "error".into(),
                    error: Some(err.clone()),
                });
                Err(err)
            }
        }
    }

    fn load_asr(&self) -> Result<sherpa_onnx::OfflineRecognizer, String> {
        let dir = self
            .models
            .asr_dir
            .clone()
            .ok_or("Modelo de reconhecimento de fala não instalado.")?;
        self.load_asr_from(Path::new(&dir))
    }

    /// Transcreve com o modelo de referência em `dir`, carregando-o à parte
    /// (o modelo do ditado continua carregado).
    fn transcribe_with_reference(&mut self, dir: &str, samples: &[f32]) -> Result<String, String> {
        if self.reference_asr.as_ref().map(|(d, _)| d.as_str()) != Some(dir) {
            self.reference_asr = None;
            let recognizer = self.load_asr_from(Path::new(dir))?;
            self.reference_asr = Some((dir.to_owned(), recognizer));
        }
        let (_, asr) = self
            .reference_asr
            .as_ref()
            .ok_or("Modelo de referência indisponível")?;
        Ok(decode_with_recognizer(asr, samples))
    }

    fn load_asr_from(&self, dir: &Path) -> Result<sherpa_onnx::OfflineRecognizer, String> {
        let dir = dir.to_path_buf();
        let mut config = sherpa_onnx::OfflineRecognizerConfig::default();
        if let Some(tokens) = whisper_tokens(&dir) {
            // Whisper: idioma fixo evita o viés para o inglês em falas curtas.
            let encoder = find_named(&dir, "encoder", "int8").ok_or("encoder.onnx ausente")?;
            let decoder = find_named(&dir, "decoder", "int8").ok_or("decoder.onnx ausente")?;
            config.model_config.whisper = sherpa_onnx::OfflineWhisperModelConfig {
                encoder: Some(encoder),
                decoder: Some(decoder),
                language: Some(self.language.clone()),
                task: Some("transcribe".into()),
                tail_paddings: -1,
                ..Default::default()
            };
            config.model_config.tokens = Some(tokens);
        } else {
            let encoder = find_file(&dir, "encoder", "int8").ok_or("encoder.onnx ausente")?;
            let decoder = find_file(&dir, "decoder", "int8").ok_or("decoder.onnx ausente")?;
            let joiner = find_file(&dir, "joiner", "int8").ok_or("joiner.onnx ausente")?;
            config.model_config.transducer = sherpa_onnx::OfflineTransducerModelConfig {
                encoder: Some(encoder),
                decoder: Some(decoder),
                joiner: Some(joiner),
            };
            config.model_config.tokens =
                Some(dir.join("tokens.txt").to_string_lossy().into_owned());
            config.model_config.model_type = Some("nemo_transducer".into());
        }
        config.model_config.num_threads = self.threads;
        config.decoding_method = Some("greedy_search".into());
        sherpa_onnx::OfflineRecognizer::create(&config)
            .ok_or_else(|| "Falha ao carregar o reconhecimento de fala.".into())
    }

    fn ensure_embed(&mut self) -> Result<(), String> {
        if self.embed.is_some() {
            return Ok(());
        }
        let dir = self
            .models
            .embed_dir
            .clone()
            .ok_or("Modelo de embeddings não instalado.")?;
        let model = model2vec_rs::model::StaticModel::from_pretrained(&dir, None, None, None)
            .map_err(|e| format!("Falha ao carregar embeddings: {e}"))?;
        self.embed = Some(model);
        Ok(())
    }

    /// Zera a contagem de amostras junto com o VAD (os índices recomeçam).
    fn reset_ring(&mut self) {
        self.ring.clear();
        self.ring_start = 0;
    }

    /// Segmento do VAD com `PRE_ROLL` de áudio antes do início detectado.
    fn with_pre_roll(&self, seg_start: i32, seg: &[f32]) -> Vec<f32> {
        let start = seg_start.max(0) as usize;
        let from = start.saturating_sub(PRE_ROLL);
        let end = start + seg.len();
        let ring_end = self.ring_start + self.ring.len();
        if from >= self.ring_start && end <= ring_end {
            self.ring[from - self.ring_start..end - self.ring_start].to_vec()
        } else {
            seg.to_vec()
        }
    }

    fn transcribe(&mut self, samples: &[f32]) -> Result<String, String> {
        self.ensure_asr()?;
        let asr = self.asr.as_ref().ok_or("ASR indisponível")?;
        Ok(decode_with_recognizer(asr, samples))
    }

    fn start_capture(&mut self) -> Result<(), String> {
        self.ensure_vad()?;
        if let Some(vad) = self.vad.as_ref() {
            vad.reset();
        }
        self.reset_ring();
        self.pending.clear();
        self.live.clear();
        self.speaking_muted = false;
        self.capture_open = true;
        let _ = self.capture.send(CaptureCtl::Open);
        Ok(())
    }

    /// Descarta o áudio já capturado e invalida o que ainda estiver em
    /// decodificação. Usado em toda troca de modo: o que foi gravado antes
    /// do atalho não pode virar pergunta.
    fn drop_audio(&mut self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut q) = self.queue.lock() {
            q.clear();
        }
    }

    fn back_to_rest(&mut self) {
        self.drop_audio();
        self.pending.clear();
        self.live.clear();
        self.live.shrink_to_fit();
        self.announce_listening = false;
        self.speaking_muted = false;
        if self.wake_enabled {
            self.mode = Mode::Wake;
            if let Some(vad) = self.vad.as_ref() {
                vad.reset();
            }
            self.reset_ring();
        } else {
            self.mode = Mode::Idle;
            self.capture_open = false;
            let _ = self.capture.send(CaptureCtl::Close);
        }
    }

    /// A própria fala terminou: libera o microfone de novo.
    fn speech_done(&mut self) {
        if !self.speaking {
            return;
        }
        self.speaking = false;
        self.speaking_muted = false;
        // Uma escuta nova (atalho) pode ter começado durante a fala; nesse
        // caso os buffers dela já foram zerados pelo ListenStart.
        if !matches!(self.mode, Mode::Command { .. }) {
            self.pending.clear();
            self.live.clear();
            if let Some(vad) = self.vad.as_ref() {
                vad.reset();
            }
            self.reset_ring();
        }
    }

    fn handle(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::Configure {
                models,
                speech_rate,
                threads,
                voice_sid,
                language,
                wake_templates,
            } => {
                if models.vad != self.models.vad {
                    self.vad = None;
                }
                let language = language.trim().to_ascii_lowercase();
                if (models.asr_dir != self.models.asr_dir || language != self.language)
                    && self.asr.take().is_some()
                {
                    emit(&Event::AsrState {
                        state: "unloaded".into(),
                        error: None,
                    });
                }
                self.language = language;
                if models.embed_dir != self.models.embed_dir {
                    self.embed = None;
                }
                self.threads = threads.clamp(1, 8);
                self.templates = wake_templates
                    .as_deref()
                    .map(|p| voiceprint::Templates::load(std::path::Path::new(p)))
                    .unwrap_or_default();
                let _ = self.speaker.send(SpeakCtl::Configure {
                    tts_dir: models.tts_dir.clone(),
                    rate: speech_rate,
                    threads: self.threads.min(4),
                    sid: voice_sid,
                });
                self.models = models;
            }
            Command::ListenStart {
                wait_seconds,
                max_seconds,
                continue_seconds,
                collect_voice,
                manual_stop,
                save_audio,
            } => {
                self.collect_voice = collect_voice;
                self.save_audio = save_audio.filter(|_| manual_stop);
                self.max_speech = max_seconds.clamp(3.0, 60.0);
                self.continue_for = Duration::from_secs_f32(continue_seconds.clamp(0.0, 30.0));
                // Recria o VAD só se o limite de fala realmente mudou: recarregar
                // o modelo a cada atalho atrasava a abertura do microfone.
                if (self.max_speech - self.vad_max_speech).abs() > f32::EPSILON {
                    self.vad = None;
                }
                // Novo pedido interrompe qualquer fala anterior e volta a
                // ouvir o usuário imediatamente.
                self.speaking = false;
                self.speaking_muted = false;
                let _ = self.speaker.send(SpeakCtl::Stop);
                match self.start_capture() {
                    Ok(()) => {
                        self.mode = Mode::Command {
                            started: Instant::now(),
                            speech_at: None,
                            wait: Duration::from_secs_f32(wait_seconds.clamp(2.0, 30.0)),
                            manual_stop,
                        };
                        self.announce_listening = true;
                    }
                    Err(e) => {
                        emit_error("listen", e, None);
                        self.back_to_rest();
                    }
                }
            }
            Command::ListenCancel => {
                // O leitor da entrada já invalidou o áudio antigo e avisou a
                // interface; aqui só voltamos ao repouso.
                self.save_audio = None;
                self.back_to_rest();
            }
            Command::ListenFlush => {
                if matches!(self.mode, Mode::Command { .. }) {
                    // Drena qualquer áudio da escuta atual que ainda esteja na fila
                    // antes de fechar, evitando cortar o finalzinho da fala.
                    self.drain_queued_audio_for_command();
                    let seg = std::mem::take(&mut self.live);
                    let audio_ms = (seg.len() as u64 * 1000) / SAMPLE_RATE as u64;
                    if let Some(path) = self.save_audio.take() {
                        if seg.len() >= SAMPLE_RATE as usize / 6 {
                            save_audio(Path::new(&path), &seg);
                        }
                    }
                    if seg.len() >= SAMPLE_RATE as usize / 6 {
                        emit(&Event::Transcribing);
                        let t = Instant::now();
                        match self.transcribe(&seg) {
                            Ok(text) => emit(&Event::Transcript {
                                text,
                                audio_ms,
                                stt_ms: t.elapsed().as_millis() as u64,
                                voice: None,
                            }),
                            Err(e) => emit_error("stt", e, None),
                        }
                    } else {
                        emit(&Event::Transcript {
                            text: String::new(),
                            audio_ms,
                            stt_ms: 0,
                            voice: None,
                        });
                    }
                    self.back_to_rest();
                }
            }
            Command::TranscribePcm {
                id,
                sample_rate,
                path,
                asr_dir,
            } => {
                let bytes = match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => {
                        emit_error("transcribe", format!("Falha ao ler PCM: {e}"), Some(id));
                        return true;
                    }
                };
                let mut samples = match decode_audio_bytes(&bytes) {
                    Ok(s) if !s.is_empty() => s,
                    Ok(_) => {
                        emit_error("transcribe", "Arquivo de áudio vazio.", Some(id));
                        return true;
                    }
                    Err(msg) => {
                        emit_error("transcribe", msg, Some(id));
                        return true;
                    }
                };
                if sample_rate > 0 && sample_rate as i32 != SAMPLE_RATE {
                    if let Some(resampler) =
                        sherpa_onnx::LinearResampler::create(sample_rate as i32, SAMPLE_RATE)
                    {
                        samples = resampler.resample(&samples, true);
                    }
                }
                let t = Instant::now();
                let result = match asr_dir.filter(|d| Some(d) != self.models.asr_dir.as_ref()) {
                    Some(dir) => self.transcribe_with_reference(&dir, &samples),
                    None => self.transcribe(&samples),
                };
                match result {
                    Ok(text) => emit(&Event::Transcribed {
                        id,
                        text,
                        stt_ms: t.elapsed().as_millis() as u64,
                    }),
                    Err(e) => emit_error("transcribe", e, Some(id)),
                }
            }
            Command::ReleaseReferenceAsr => {
                if self.reference_asr.take().is_some() {
                    trim_working_set();
                }
            }
            Command::SetWakeTemplates { path } => {
                self.templates = path
                    .map(|p| voiceprint::Templates::load(std::path::Path::new(&p)))
                    .unwrap_or_default();
            }
            Command::SetWakeListening { enabled } => {
                self.wake_enabled = enabled;
                if enabled && self.mode == Mode::Idle {
                    match self.start_capture() {
                        Ok(()) => self.mode = Mode::Wake,
                        Err(e) => emit_error("wake", e, None),
                    }
                } else if !enabled && self.mode != Mode::Idle {
                    self.mode = Mode::Idle;
                    self.capture_open = false;
                    let _ = self.capture.send(CaptureCtl::Close);
                    self.pending.clear();
                    self.live.clear();
                    self.announce_listening = false;
                    self.speaking_muted = false;
                    self.drop_audio();
                }
            }
            Command::Speak { id, text } => {
                // A resposta vai sair na caixa de som: parar de ouvir o
                // complemento e ignorar o microfone até o fim da fala. Sem
                // isso, a própria voz (que diz "Pulse") se auto-ativava.
                // Não mexe num `Command` recém-aberto: um Speak atrasado não
                // pode cancelar o atalho que o usuário acabou de apertar.
                if matches!(self.mode, Mode::Continue { .. }) {
                    self.back_to_rest();
                }
                self.speaking = true;
                self.speaking_muted = false;
                let _ = self.speaker.send(SpeakCtl::Job { id, text });
            }
            Command::StopSpeaking => {
                let _ = self.speaker.send(SpeakCtl::Stop);
            }
            Command::Embed { id, texts } => match self.ensure_embed() {
                Ok(()) => {
                    if let Some(model) = self.embed.as_ref() {
                        let vectors = model.encode(&texts);
                        emit(&Event::Embedded {
                            id,
                            vectors,
                            dim: model.dim(),
                        });
                    }
                }
                Err(e) => emit_error("embed", e, Some(id)),
            },
            Command::PreloadAsr => {
                if self.asr.is_some() {
                    emit(&Event::AsrState {
                        state: "ready".into(),
                        error: None,
                    });
                } else if let Err(e) = self.ensure_asr() {
                    emit_error("stt", e, None);
                }
            }
            Command::Unload => {
                if self.mode == Mode::Idle {
                    self.vad = None;
                }
                self.asr = None;
                self.reference_asr = None;
                self.embed = None;
                self.pending.clear();
                self.pending.shrink_to_fit();
                self.live.clear();
                self.live.shrink_to_fit();
                self.ring.clear();
                self.ring.shrink_to_fit();
                self.ring_start = 0;
                let _ = self.speaker.send(SpeakCtl::Unload);
                trim_working_set();
                emit(&Event::AsrState {
                    state: "unloaded".into(),
                    error: None,
                });
                emit(&Event::Unloaded);
            }
            Command::Shutdown => return false,
        }
        true
    }

    /// Drena chunks já capturados na fila para a escuta atual antes de encerrar
    /// (`ListenFlush`), preservando os últimos milissegundos falados.
    fn drain_queued_audio_for_command(&mut self) {
        let manual_stop = match self.mode {
            Mode::Command { manual_stop, .. } => manual_stop,
            _ => return,
        };
        let current_epoch = self.epoch.load(Ordering::SeqCst);
        let mut drained = Vec::new();
        if let Ok(mut q) = self.queue.lock() {
            while let Some(chunk) = q.pop_front() {
                if chunk.epoch == current_epoch {
                    drained.push(chunk);
                }
            }
        }
        for chunk in drained {
            if self.speaking {
                break;
            }
            let samples = self.resample_to_16k(chunk.rate, chunk.samples);
            if !samples.is_empty() {
                append_live_audio(&mut self.live, &samples, manual_stop);
            }
        }
    }

    fn resample_to_16k(&mut self, rate: u32, samples: Vec<f32>) -> Vec<f32> {
        if rate as i32 == SAMPLE_RATE {
            return samples;
        }
        let needs_new = self
            .resampler
            .as_ref()
            .map(|(r, _)| *r != rate)
            .unwrap_or(true);
        if needs_new {
            self.resampler =
                sherpa_onnx::LinearResampler::create(rate as i32, SAMPLE_RATE).map(|r| (rate, r));
        }
        match self.resampler.as_ref() {
            Some((_, r)) => r.resample(&samples, false),
            None => Vec::new(),
        }
    }

    fn audio(&mut self, chunk: AudioChunk) {
        let AudioChunk {
            epoch,
            rate,
            samples,
        } = chunk;
        if self.mode == Mode::Idle {
            return;
        }
        // Áudio de uma escuta que já foi cancelada/substituída: descarta.
        if epoch != self.epoch.load(Ordering::SeqCst) {
            return;
        }
        if self.speaking {
            // Não transcrever a própria voz saindo na caixa de som. Zera o
            // VAD uma vez para a cauda da fala não contaminar a próxima escuta.
            if !self.speaking_muted {
                self.speaking_muted = true;
                self.pending.clear();
                self.live.clear();
                if let Some(vad) = self.vad.as_ref() {
                    vad.reset();
                }
                self.reset_ring();
            }
            return;
        }
        self.speaking_muted = false;

        let samples = self.resample_to_16k(rate, samples);
        if samples.is_empty() {
            return;
        }

        if matches!(self.mode, Mode::Command { .. } | Mode::Continue { .. })
            && self.last_level.elapsed() >= Duration::from_millis(100)
            && !samples.is_empty()
            && self.epoch.load(Ordering::SeqCst) == epoch
        {
            let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
            emit(&Event::Level {
                rms: (rms * 6.0).min(1.0),
            });
            self.last_level = Instant::now();
        }

        if let Mode::Command { manual_stop, .. } = self.mode {
            append_live_audio(&mut self.live, &samples, manual_stop);
        }
        if self.announce_listening
            && matches!(self.mode, Mode::Command { .. })
            && self.epoch.load(Ordering::SeqCst) == epoch
        {
            self.announce_listening = false;
            emit(&Event::Listening);
        }
        if matches!(
            self.mode,
            Mode::Command {
                manual_stop: true,
                ..
            }
        ) {
            // Ditado manual: acumula continuamente em `self.live` sem encerrar
            // pelo VAD nem por timeout de silêncio; só transcreve em `ListenFlush`.
            return;
        }
        self.pending.extend_from_slice(&samples);
        let Some(vad) = self.vad.as_ref() else {
            // Sem VAD não há como segmentar: não deixa o buffer crescer.
            self.pending.clear();
            return;
        };
        while self.pending.len() >= VAD_WINDOW {
            let window: Vec<f32> = self.pending.drain(..VAD_WINDOW).collect();
            vad.accept_waveform(&window);
            self.ring.extend_from_slice(&window);
        }
        if self.ring.len() > RING_SAMPLES {
            let excess = self.ring.len() - RING_SAMPLES;
            self.ring.drain(..excess);
            self.ring_start += excess;
        }
        let detected = vad.detected();

        let mut raw: Vec<(i32, Vec<f32>)> = Vec::new();
        while !vad.is_empty() {
            if let Some(seg) = vad.front() {
                raw.push((seg.start(), seg.samples().to_vec()));
            }
            vad.pop();
        }
        let segments: Vec<Vec<f32>> = raw
            .iter()
            .map(|(start, seg)| self.with_pre_roll(*start, seg))
            .collect();

        let mode = self.mode.clone();
        match mode {
            Mode::Command {
                started,
                speech_at,
                wait,
                manual_stop,
            } => {
                let mut speech_at = speech_at;
                if detected && speech_at.is_none() {
                    speech_at = Some(Instant::now());
                }
                let partial_due = detected
                    && speech_at.is_some()
                    && segments.is_empty()
                    && self.last_partial.elapsed() >= PARTIAL_EVERY
                    && self.live.len() > SAMPLE_RATE as usize / 2;
                if partial_due {
                    self.last_partial = Instant::now();
                    let live = std::mem::take(&mut self.live);
                    if self.epoch.load(Ordering::SeqCst) == epoch {
                        if let Ok(text) = self.transcribe(&live) {
                            if !text.is_empty() && self.epoch.load(Ordering::SeqCst) == epoch {
                                emit(&Event::Partial { text });
                            }
                        }
                    }
                    self.live = live;
                    self.mode = Mode::Command {
                        started,
                        speech_at,
                        wait,
                        manual_stop,
                    };
                    return;
                }
                if let Some(seg) = segments.into_iter().next() {
                    if self.epoch.load(Ordering::SeqCst) != epoch {
                        return;
                    }
                    // O áudio inteiro desde o início do pedido (o mesmo da
                    // transcrição ao vivo) quando cobre o segmento: o VAD
                    // corta a primeira sílaba e a final saía diferente da
                    // que apareceu na tela ("Hey Pulse" → "Foos").
                    let live = std::mem::take(&mut self.live);
                    let seg = if live.len() >= seg.len() { live } else { seg };
                    // Treino do nome: guarda a impressão acústica desta fala
                    // (só vetores; o áudio é descartado em seguida).
                    let voice = if self.collect_voice {
                        self.collect_voice = false;
                        voiceprint::extract(&seg)
                    } else {
                        None
                    };
                    emit(&Event::Transcribing);
                    let audio_ms = (seg.len() as u64 * 1000) / SAMPLE_RATE as u64;
                    let t = Instant::now();
                    let text = self.transcribe(&seg);
                    // Cancelado/atualizado durante a decodificação: o texto
                    // antigo não pode virar fala do assistente.
                    if self.epoch.load(Ordering::SeqCst) == epoch {
                        match text {
                            Ok(text) => emit(&Event::Transcript {
                                text,
                                audio_ms,
                                stt_ms: t.elapsed().as_millis() as u64,
                                voice,
                            }),
                            Err(e) => emit_error("stt", e, None),
                        }
                    }
                    if self.continue_for.is_zero() {
                        self.back_to_rest();
                    } else {
                        self.mode = Mode::Continue {
                            until: Instant::now() + self.continue_for,
                        };
                    }
                } else if speech_at.is_none() && started.elapsed() > wait {
                    if self.epoch.load(Ordering::SeqCst) == epoch {
                        emit(&Event::Transcript {
                            text: String::new(),
                            audio_ms: 0,
                            stt_ms: 0,
                            voice: None,
                        });
                    }
                    self.back_to_rest();
                } else {
                    self.mode = Mode::Command {
                        started,
                        speech_at,
                        wait,
                        manual_stop,
                    };
                }
            }
            Mode::Wake => {
                for seg in segments {
                    if self.epoch.load(Ordering::SeqCst) != epoch {
                        return;
                    }
                    // Ignora ruídos curtos para não transcrever à toa.
                    if seg.len() < (SAMPLE_RATE as usize * 4) / 10 {
                        continue;
                    }
                    // Comparação acústica: a mesma pessoa dizendo o nome
                    // bate com o treino mesmo quando o reconhecimento escreve
                    // "Paus", "Pois" ou qualquer outra coisa. Roda antes do
                    // reconhecimento (mais barato) e só com segmento curto.
                    if !self.templates.is_empty() {
                        if let Some(print) = voiceprint::extract(&seg) {
                            if self.templates.length_fits(&print) {
                                if let Some(score) = self.templates.best(&print) {
                                    if score <= self.templates.limit() {
                                        emit(&Event::Wake { score });
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    let text = self.transcribe(&seg);
                    if self.epoch.load(Ordering::SeqCst) == epoch {
                        match text {
                            Ok(text) if !text.is_empty() => emit(&Event::Heard { text }),
                            Ok(_) => {}
                            Err(e) => emit_error("wake_stt", e, None),
                        }
                    }
                }
            }
            Mode::Continue { until } => {
                let expired = Instant::now() >= until && !detected;
                for seg in segments {
                    if self.epoch.load(Ordering::SeqCst) != epoch {
                        return;
                    }
                    if seg.len() < (SAMPLE_RATE as usize * 3) / 10 {
                        continue;
                    }
                    emit(&Event::Transcribing);
                    let text = self.transcribe(&seg);
                    if self.epoch.load(Ordering::SeqCst) == epoch {
                        match text {
                            Ok(text) if !text.is_empty() => emit(&Event::More { text }),
                            Ok(_) => {}
                            Err(e) => emit_error("stt", e, None),
                        }
                    }
                }
                if expired && matches!(self.mode, Mode::Continue { .. }) {
                    self.back_to_rest();
                }
            }
            Mode::Idle => {}
        }
    }
}

fn main() {
    let (tx, rx) = mpsc::channel::<Msg>();
    let queue = Arc::new(Mutex::new(AudioQueue::new()));
    let epoch = Arc::new(AtomicU64::new(1));
    {
        let tx = tx.clone();
        let queue = queue.clone();
        let epoch = epoch.clone();
        std::thread::Builder::new()
            .name("pulse-stdin".into())
            .spawn(move || {
                let stdin = std::io::stdin();
                for line in stdin.lock().lines() {
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<Command>(line) {
                        Ok(cmd) => {
                            // Cancelar/iniciar uma escuta invalida na hora o
                            // áudio já enfileirado, antes mesmo de o motor
                            // terminar a decodificação em andamento.
                            let invalidate = matches!(
                                &cmd,
                                Command::ListenCancel
                                    | Command::ListenStart { .. }
                                    | Command::SetWakeListening { enabled: false }
                            );
                            let stopped = matches!(
                                &cmd,
                                Command::ListenCancel
                                    | Command::SetWakeListening { enabled: false }
                            );
                            if invalidate {
                                epoch.fetch_add(1, Ordering::SeqCst);
                                if let Ok(mut q) = queue.lock() {
                                    q.clear();
                                }
                            }
                            if stopped {
                                // Acknowledge antes de entrar na fila do
                                // motor: o treino do nome espera por isto
                                // para não casar uma transcrição antiga.
                                emit(&Event::ListenStopped);
                            }
                            if tx.send(Msg::Cmd(cmd)).is_err() {
                                return;
                            }
                        }
                        Err(e) => emit_error("protocol", e.to_string(), None),
                    }
                }
                let _ = tx.send(Msg::Eof);
            })
            .expect("thread de entrada");
    }

    let mut engine = Engine {
        models: ModelPaths::default(),
        threads: 2,
        vad: None,
        asr: None,
        reference_asr: None,
        save_audio: None,
        embed: None,
        resampler: None,
        pending: Vec::new(),
        mode: Mode::Idle,
        wake_enabled: false,
        max_speech: 20.0,
        continue_for: Duration::ZERO,
        live: Vec::new(),
        ring: Vec::new(),
        ring_start: 0,
        announce_listening: false,
        language: "pt".to_owned(),
        last_partial: Instant::now(),
        last_level: Instant::now(),
        capture: spawn_capture(queue.clone(), epoch.clone()),
        speaker: spawn_speaker(tx.clone()),
        queue,
        epoch,
        speaking: false,
        speaking_muted: false,
        vad_max_speech: 0.0,
        capture_open: false,
        collect_voice: false,
        templates: voiceprint::Templates::default(),
    };
    drop(tx);

    emit(&Event::Ready {
        version: env!("CARGO_PKG_VERSION").to_owned(),
    });

    'main: loop {
        // Comandos primeiro: cancelar/parar nunca fica atrás de áudio velho.
        loop {
            match rx.try_recv() {
                Ok(Msg::Cmd(cmd)) => {
                    if !engine.handle(cmd) {
                        break 'main;
                    }
                }
                Ok(Msg::Eof) => break 'main,
                Ok(Msg::SpeechDone) => engine.speech_done(),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'main,
            }
        }
        let chunk = {
            let mut q = engine.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.pop_front()
        };
        if let Some(chunk) = chunk {
            engine.audio(chunk);
            continue;
        }
        // Com o microfone fechado não há áudio para esperar: dorme mais.
        // Comandos acordam o `recv_timeout` na hora.
        let wait = if engine.capture_open { 25 } else { 200 };
        match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(Msg::Cmd(cmd)) => {
                if !engine.handle(cmd) {
                    break;
                }
            }
            Ok(Msg::Eof) => break,
            Ok(Msg::SpeechDone) => engine.speech_done(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = engine.capture.send(CaptureCtl::Close);
    let _ = engine.speaker.send(SpeakCtl::Stop);
}

/// Acumula áudio do comando em andamento em `live`.
/// Em ditado manual (`manual_stop == true`), preserva o áudio completo do início
/// ao fim sem truncar; nos comandos automáticos, mantém apenas a janela
/// deslizante (`LIVE_WINDOW_SECONDS`) usada nas transcrições parciais ao vivo.
fn append_live_audio(live: &mut Vec<f32>, samples: &[f32], manual_stop: bool) {
    live.extend_from_slice(samples);
    if manual_stop {
        return;
    }
    let max = SAMPLE_RATE as usize * LIVE_WINDOW_SECONDS;
    if live.len() > max {
        let excess = live.len() - max;
        live.drain(..excess);
    }
}

/// Fatia áudios longos em trechos de até `ASR_CHUNK_MAX_SAMPLES` (28 s),
/// buscando o ponto de menor energia (pausa) entre 18 s e 28 s para não cortar
/// palavras nem exceder a janela de 30 s do Whisper no sherpa-onnx.
fn split_audio_chunks(samples: &[f32]) -> Vec<&[f32]> {
    if samples.is_empty() {
        return Vec::new();
    }
    if samples.len() <= ASR_CHUNK_MAX_SAMPLES {
        return vec![samples];
    }
    let mut chunks = Vec::new();
    let mut offset = 0;
    while offset < samples.len() {
        let remaining = samples.len() - offset;
        if remaining <= ASR_CHUNK_MAX_SAMPLES {
            chunks.push(&samples[offset..]);
            break;
        }
        let search_start = offset + ASR_CHUNK_MIN_SAMPLES;
        let mut search_end = offset + ASR_CHUNK_MAX_SAMPLES;
        let tail_after_max = samples.len().saturating_sub(search_end);
        if tail_after_max > 0 && tail_after_max < ASR_CHUNK_MIN_TAIL {
            let adjusted = samples.len().saturating_sub(ASR_CHUNK_MIN_TAIL);
            if adjusted >= search_start + ASR_ENERGY_WINDOW {
                search_end = adjusted;
            }
        }
        let mut best_cut = search_end;
        let mut best_energy = f64::INFINITY;
        let mut pos = search_start;
        while pos + ASR_ENERGY_WINDOW <= search_end {
            let energy: f64 = samples[pos..pos + ASR_ENERGY_WINDOW]
                .iter()
                .map(|&s| {
                    let v = f64::from(s);
                    v * v
                })
                .sum();
            if energy < best_energy {
                best_energy = energy;
                best_cut = pos + ASR_ENERGY_WINDOW / 2;
            }
            pos += ASR_ENERGY_STEP;
        }
        chunks.push(&samples[offset..best_cut]);
        offset = best_cut;
    }
    chunks
}

/// Decodifica um áudio de qualquer duração fatiando-o quando necessário e
/// concatenando os trechos transcritos em ordem.
fn decode_with_recognizer(asr: &sherpa_onnx::OfflineRecognizer, samples: &[f32]) -> String {
    let mut parts = Vec::new();
    for chunk in split_audio_chunks(samples) {
        let stream = asr.create_stream();
        stream.accept_waveform(SAMPLE_RATE, chunk);
        asr.decode(&stream);
        if let Some(res) = stream.get_result() {
            let text = res.text.trim();
            if !text.is_empty() {
                parts.push(text.to_owned());
            }
        }
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_queue_keeps_the_most_recent_audio() {
        let mut q = AudioQueue::new();
        q.push(1, 16_000, vec![0.0; MAX_QUEUED_SAMPLES]);
        q.push(2, 16_000, vec![1.0; 100]);
        assert!(q.samples <= MAX_QUEUED_SAMPLES);
        assert_eq!(q.pop_front().map(|c| c.epoch), Some(2));
    }

    #[test]
    fn audio_queue_truncates_a_single_oversized_chunk() {
        let mut q = AudioQueue::new();
        q.push(7, 16_000, vec![0.0; MAX_QUEUED_SAMPLES + 50]);
        assert_eq!(q.samples, MAX_QUEUED_SAMPLES);
        let chunk = q.pop_front().expect("áudio");
        assert_eq!(chunk.epoch, 7);
        assert_eq!(chunk.samples.len(), MAX_QUEUED_SAMPLES);
        assert!(q.pop_front().is_none());
    }

    #[test]
    fn manual_stop_preserves_audio_longer_than_five_minutes() {
        let mut live = Vec::new();
        let one_second = SAMPLE_RATE as usize;
        // 6 minutos (360 s) em blocos de 1 s, marcando início e fim.
        let total_secs = 360;
        for sec in 0..total_secs {
            let value = if sec == 0 {
                0.75
            } else if sec == total_secs - 1 {
                -0.5
            } else {
                0.0
            };
            append_live_audio(&mut live, &vec![value; one_second], true);
        }
        assert_eq!(live.len(), total_secs * one_second);
        assert_eq!(live[0], 0.75, "início do ditado deve ser preservado");
        assert_eq!(
            live[live.len() - 1],
            -0.5,
            "final do ditado deve ser preservado"
        );
    }

    #[test]
    fn auto_stop_keeps_rolling_live_window() {
        let mut live = Vec::new();
        let one_second = SAMPLE_RATE as usize;
        for sec in 0..(LIVE_WINDOW_SECONDS + 5) {
            append_live_audio(&mut live, &vec![sec as f32; one_second], false);
        }
        assert_eq!(live.len(), LIVE_WINDOW_SECONDS * one_second);
        assert_eq!(live[0], 5.0);
        assert_eq!(live[live.len() - 1], (LIVE_WINDOW_SECONDS + 4) as f32);
    }

    #[test]
    fn split_audio_chunks_keeps_short_and_empty_audio_intact() {
        assert!(split_audio_chunks(&[]).is_empty());
        let short = vec![0.25; ASR_CHUNK_MAX_SAMPLES];
        let chunks = split_audio_chunks(&short);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), short.len());
    }

    #[test]
    fn split_audio_chunks_prefers_silence_and_preserves_all_samples() {
        // 6 minutos (360 s) de sinal ativo com pausas de 1 s a cada 22 s.
        let sr = SAMPLE_RATE as usize;
        let total = 360 * sr;
        let mut samples = vec![0.5f32; total];
        for pause_start_sec in (22..360).step_by(22) {
            let start = pause_start_sec * sr;
            let end = ((pause_start_sec + 1) * sr).min(total);
            samples[start..end].fill(0.0);
        }

        let chunks = split_audio_chunks(&samples);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(
                chunk.len() <= ASR_CHUNK_MAX_SAMPLES,
                "nenhum trecho pode exceder 28 s"
            );
        }
        // Primeiro corte deve cair dentro da pausa em [22 s, 23 s].
        let first_cut = chunks[0].len();
        assert!(
            (22 * sr..=23 * sr).contains(&first_cut),
            "esperava corte na pausa [22s..23s], veio em {:.2}s",
            first_cut as f64 / sr as f64
        );
        // Concatenação deve reproduzir exatamente todas as amostras originais.
        let rebuilt: Vec<f32> = chunks.iter().flat_map(|c| c.iter().copied()).collect();
        assert_eq!(rebuilt.len(), samples.len());
        assert_eq!(rebuilt, samples);
    }

    #[test]
    fn split_audio_chunks_handles_continuous_speech_without_silence() {
        let total = SAMPLE_RATE as usize * 90;
        let samples = vec![0.4f32; total];
        let chunks = split_audio_chunks(&samples);
        assert!(chunks.len() >= 4);
        assert!(chunks.iter().all(|c| c.len() <= ASR_CHUNK_MAX_SAMPLES));
        assert_eq!(chunks.iter().map(|c| c.len()).sum::<usize>(), total);
    }

    #[test]
    fn split_audio_chunks_avoids_tiny_tail_chunk() {
        let sr = SAMPLE_RATE as usize;
        // 28,5 s: sem ajuste sobraria uma ponta de 0,5 s no último chunk.
        let total = sr * 28 + sr / 2;
        let samples: Vec<f32> = (0..total).map(|i| (i as f32) * 0.000_001).collect();
        let chunks = split_audio_chunks(&samples);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].len() <= ASR_CHUNK_MAX_SAMPLES);
        assert!(
            chunks[1].len() >= ASR_CHUNK_MIN_TAIL,
            "último trecho não deve ficar menor que 3 s, veio {:.2}s",
            chunks[1].len() as f64 / sr as f64
        );
        let rebuilt: Vec<f32> = chunks.iter().flat_map(|c| c.iter().copied()).collect();
        assert_eq!(rebuilt, samples);
    }
}
