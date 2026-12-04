//! Captura dual de áudio para reuniões (Microfone + Áudio do sistema / Loopback).
//!
//! Entrega blocos de `BLOCK_SAMPLES = 1600` (100 ms a 16 kHz mono f32) enquanto
//! `stop` não for sinalizado. No Windows usa WASAPI nativo (já presente via
//! crate `windows`); no Linux usa `parec` sobre PulseAudio/PipeWire.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::segmenter::SAMPLE_RATE;
use super::writer::Channel;

pub const BLOCK_SAMPLES: usize = (SAMPLE_RATE as usize) / 10; // 100 ms

/// Resampler linear simples (suficiente para voz 16 kHz sem dependências C).
fn resample_linear(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if input.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return input.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input[idx.min(input.len() - 1)];
        let b = input[(idx + 1).min(input.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// Captura contínua de um canal (`Channel::Mic` ou `Channel::System`), invocando
/// `on_block` com blocos de 16 kHz mono até `stop` virar `true`.
pub fn run_channel_capture(
    channel: Channel,
    stop: Arc<AtomicBool>,
    on_block: impl FnMut(&[f32]),
) -> Result<(), String> {
    platform_capture(channel, stop, on_block)
}

#[cfg(windows)]
fn platform_capture(
    channel: Channel,
    stop: Arc<AtomicBool>,
    mut on_block: impl FnMut(&[f32]),
) -> Result<(), String> {
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT_DATA1: u32 = 0x0000_0003;
    const STARVED_AFTER: Duration = Duration::from_millis(300);

    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _com = ComGuard(com_ok);

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("WASAPI enumerator indisponível: {e}"))?;

        let (flow, flags) = match channel {
            Channel::Mic => (eCapture, 0u32),
            Channel::System => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
        };
        let device = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .map_err(|e| format!("Dispositivo de áudio padrão indisponível ({channel:?}): {e}"))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Falha ao ativar IAudioClient ({channel:?}): {e}"))?;

        let mix_ptr = client
            .GetMixFormat()
            .map_err(|e| format!("Falha ao ler formato de mixagem ({channel:?}): {e}"))?;
        struct FormatGuard(*mut WAVEFORMATEX);
        impl Drop for FormatGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { CoTaskMemFree(Some(self.0 as *const _)) };
                }
            }
        }
        let _fmt_guard = FormatGuard(mix_ptr);

        let wf = &*mix_ptr;
        let channels = wf.nChannels.max(1) as usize;
        let src_rate = wf.nSamplesPerSec.max(8_000);
        let bits = wf.wBitsPerSample;
        let is_float = match wf.wFormatTag {
            WAVE_FORMAT_IEEE_FLOAT => true,
            WAVE_FORMAT_PCM => false,
            WAVE_FORMAT_EXTENSIBLE => {
                let ext = &*(mix_ptr as *const WAVEFORMATEXTENSIBLE);
                let sub = ext.SubFormat;
                sub.data1 == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT_DATA1
            }
            _ => bits == 32,
        };

        // Buffer de 1 segundo (10_000_000 * 100ns).
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                10_000_000,
                0,
                mix_ptr,
                None,
            )
            .map_err(|e| format!("Falha ao inicializar captura WASAPI ({channel:?}): {e}"))?;
        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| format!("Falha ao obter IAudioCaptureClient ({channel:?}): {e}"))?;
        client
            .Start()
            .map_err(|e| format!("Falha ao iniciar captura WASAPI ({channel:?}): {e}"))?;

        let mut accum_16k: Vec<f32> = Vec::with_capacity(BLOCK_SAMPLES * 2);
        let mut last_audio = Instant::now();
        let silence_block = vec![0.0_f32; BLOCK_SAMPLES];

        while !stop.load(Ordering::Relaxed) {
            let mut got_packet = false;
            loop {
                let packet_frames = capture.GetNextPacketSize().unwrap_or(0);
                if packet_frames == 0 {
                    break;
                }
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut buf_flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut buf_flags, None, None)
                    .is_err()
                {
                    break;
                }
                got_packet = true;
                let frames = num_frames as usize;
                let mut mono = Vec::with_capacity(frames);
                if (buf_flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                    mono.resize(frames, 0.0);
                } else if is_float && bits == 32 {
                    let slice =
                        std::slice::from_raw_parts(data_ptr as *const f32, frames * channels);
                    for frame in slice.chunks_exact(channels) {
                        let sum: f32 = frame.iter().copied().sum();
                        mono.push(sum / channels as f32);
                    }
                } else if bits == 16 {
                    let slice =
                        std::slice::from_raw_parts(data_ptr as *const i16, frames * channels);
                    for frame in slice.chunks_exact(channels) {
                        let sum: f32 = frame.iter().map(|&s| s as f32 / i16::MAX as f32).sum();
                        mono.push(sum / channels as f32);
                    }
                } else {
                    mono.resize(frames, 0.0);
                }
                let _ = capture.ReleaseBuffer(num_frames);

                let resampled = resample_linear(&mono, src_rate, SAMPLE_RATE);
                accum_16k.extend_from_slice(&resampled);
                while accum_16k.len() >= BLOCK_SAMPLES {
                    let block: Vec<f32> = accum_16k.drain(..BLOCK_SAMPLES).collect();
                    on_block(&block);
                    last_audio = Instant::now();
                }
            }

            if !got_packet {
                if last_audio.elapsed() >= STARVED_AFTER {
                    // Loopback do WASAPI não entrega pacotes quando nada está tocando:
                    // preenche silêncio para manter a timeline alinhada ao microfone.
                    on_block(&silence_block);
                    last_audio = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        let _ = client.Stop();
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn platform_capture(
    channel: Channel,
    stop: Arc<AtomicBool>,
    mut on_block: impl FnMut(&[f32]),
) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let device = match channel {
        Channel::Mic => "@DEFAULT_SOURCE@",
        Channel::System => "@DEFAULT_MONITOR@",
    };
    let mut child = Command::new("parec")
        .args([
            "--format=float32le",
            "--rate=16000",
            "--channels=1",
            "-d",
            device,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            format!(
                "Falha ao iniciar parec ({device}) — verifique se pulseaudio-utils está instalado: {e}"
            )
        })?;

    let mut stdout = child.stdout.take().ok_or("stdout de parec indisponível")?;
    let mut raw = vec![0u8; BLOCK_SAMPLES * 4];
    let mut samples = vec![0.0_f32; BLOCK_SAMPLES];

    while !stop.load(Ordering::Relaxed) {
        if stdout.read_exact(&mut raw).is_err() {
            break;
        }
        for (i, chunk) in raw.chunks_exact(4).enumerate() {
            samples[i] = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        on_block(&samples);
    }

    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn platform_capture(
    _channel: Channel,
    _stop: Arc<AtomicBool>,
    _on_block: impl FnMut(&[f32]),
) -> Result<(), String> {
    Err("Captura dual de reuniões disponível no Windows e Linux.".into())
}
