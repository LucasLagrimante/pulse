//! Gerenciamento de reuniões no Pulse (arquitetura inspirada no fork do Handy).
//!
//! - Detecção automática de chamadas (Meet, Teams, Zoom, Webex, Discord, Slack…).
//! - Captura dual simultânea: Microfone (`Eu`) + Áudio do sistema (`Outros`).
//! - Transcrição local em tempo real via `pulse-assistant-host` (mesmos modelos STT).
//! - Gravação crash-safe em `%LOCALAPPDATA%\Pulse\meetings\<YYYY-MM-DD_HH-MM-SS>\`.
//! - Pós-processamento via OpenRouter (`transcricao-revisada.md/.srt`, `resumo.md`, `ata.md`).

pub mod capture;
pub mod detect;
pub mod history;
pub mod segmenter;
pub mod summary;
pub mod writer;

use super::{config, host};
use capture::run_channel_capture;
use history::MeetingInfo;
use segmenter::{Segmenter, Utterance, SAMPLE_RATE};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use writer::{Channel, ChunkedWavWriter, TranscriptEntry, TranscriptWriter};

pub const MEETING_STATE_EVENT: &str = "pulse://meeting-state";
pub const MEETINGS_CHANGED_EVENT: &str = "pulse://meetings-changed";
pub const MEETING_INVITE_EVENT: &str = "pulse://meeting-invite";

const CALL_POLL: Duration = Duration::from_secs(4);
const CALL_PLAYBACK_POLLS: u32 = 5;
const CALL_END_MISSES: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StopAction {
    Transcribe,
    Summarize,
    Nothing,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStatus {
    /// `"idle"` | `"recording"` | `"finishing"`
    pub phase: String,
    pub name: Option<String>,
    pub elapsed_secs: u64,
    pub mic_level: f32,
    pub system_level: f32,
    pub lines: usize,
    pub detected_call: Option<String>,
    pub invite_dismissed: bool,
    pub last_error: Option<String>,
}

impl Default for MeetingStatus {
    fn default() -> Self {
        Self {
            phase: "idle".into(),
            name: None,
            elapsed_secs: 0,
            mic_level: 0.0,
            system_level: 0.0,
            lines: 0,
            detected_call: None,
            invite_dismissed: false,
            last_error: None,
        }
    }
}

struct ActiveSession {
    name: String,
    dir: PathBuf,
    started: Instant,
    stop: Arc<AtomicBool>,
    mic_handle: Option<JoinHandle<()>>,
    sys_handle: Option<JoinHandle<()>>,
    tx_handle: Option<JoinHandle<()>>,
}

struct Runtime {
    app: Option<AppHandle>,
    watcher_started: bool,
    status: MeetingStatus,
    active: Option<ActiveSession>,
}

static RT: OnceLock<Mutex<Runtime>> = OnceLock::new();

fn rt() -> &'static Mutex<Runtime> {
    RT.get_or_init(|| {
        Mutex::new(Runtime {
            app: None,
            watcher_started: false,
            status: MeetingStatus::default(),
            active: None,
        })
    })
}

pub fn init(app: &AppHandle) {
    let start_watcher = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        guard.app = Some(app.clone());
        if !guard.watcher_started {
            guard.watcher_started = true;
            true
        } else {
            false
        }
    };
    if start_watcher {
        spawn_call_watcher(app.clone());
    }
}

pub fn is_active() -> bool {
    rt().lock().map(|g| g.active.is_some()).unwrap_or(false)
}

pub fn status() -> MeetingStatus {
    let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(active) = guard.active.as_ref() {
        guard.status.elapsed_secs = active.started.elapsed().as_secs();
    }
    guard.status.clone()
}

fn emit_state() {
    let (app, st) = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = guard.active.as_ref() {
            guard.status.elapsed_secs = active.started.elapsed().as_secs();
        }
        (guard.app.clone(), guard.status.clone())
    };
    if let Some(app) = app {
        let _ = app.emit(MEETING_STATE_EVENT, &st);
    }
}

fn emit_changed() {
    let app = rt().lock().ok().and_then(|g| g.app.clone());
    if let Some(app) = app {
        let _ = app.emit(MEETINGS_CHANGED_EVENT, ());
    }
}

/// Inicia a gravação de uma nova reunião (captura dual + transcrição ao vivo).
pub fn start_meeting(app: &AppHandle) -> Result<MeetingStatus, String> {
    init(app);
    if is_active() {
        return Ok(status());
    }
    let cfg = config::load();
    if super::models::installed_of(super::models::ModelKind::Stt, Some(&cfg.stt_model)).is_none() {
        return Err(
            "Nenhum modelo de reconhecimento de voz instalado. Baixe um modelo na aba Assistente."
                .into(),
        );
    }
    if !host::is_available() {
        return Err("Componente de voz do assistente indisponível nesta instalação.".into());
    }

    let name = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let dir = history::meetings_root().join(&name);
    let writer = Arc::new(TranscriptWriter::new(dir.clone())?);

    let stop = Arc::new(AtomicBool::new(false));
    let (utt_tx, utt_rx) = mpsc::channel::<(Channel, Utterance)>();

    // Thread de transcrição ao vivo via `pulse-assistant-host`.
    let tx_writer = Arc::clone(&writer);
    let tx_handle = std::thread::Builder::new()
        .name("pulse-meeting-transcriber".into())
        .spawn(move || {
            for (channel, utt) in utt_rx {
                match host::transcribe_pcm(SAMPLE_RATE, &utt.samples) {
                    Ok((text, _stt_ms)) => {
                        let cleaned = text.trim().to_owned();
                        if cleaned.is_empty() {
                            continue;
                        }
                        let entry = TranscriptEntry {
                            start_ms: utt.start_ms,
                            end_ms: utt.end_ms,
                            speaker: channel.default_speaker().to_owned(),
                            channel,
                            text: cleaned,
                        };
                        if tx_writer.append(&entry).is_ok() {
                            if let Ok(mut g) = rt().lock() {
                                g.status.lines += 1;
                            }
                            emit_state();
                            emit_changed();
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = rt().lock() {
                            g.status.last_error = Some(e);
                        }
                        emit_state();
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let spawn_channel = |channel: Channel,
                         stop_flag: Arc<AtomicBool>,
                         tx: mpsc::Sender<(Channel, Utterance)>,
                         dir_clone: PathBuf| {
        let tname = match channel {
            Channel::Mic => "pulse-meeting-capture-eu",
            Channel::System => "pulse-meeting-capture-outros",
        };
        std::thread::Builder::new()
            .name(tname.into())
            .spawn(move || {
                let mut wav = ChunkedWavWriter::new(dir_clone, channel.file_prefix());
                let mut seg = Segmenter::new();
                let mut last_emit = Instant::now();
                let res = run_channel_capture(channel, stop_flag, |block| {
                    let _ = wav.write_samples(block);
                    let rms = Segmenter::block_rms(block);
                    if last_emit.elapsed() >= Duration::from_millis(250) {
                        last_emit = Instant::now();
                        if let Ok(mut g) = rt().lock() {
                            match channel {
                                Channel::Mic => g.status.mic_level = rms,
                                Channel::System => g.status.system_level = rms,
                            }
                        }
                        emit_state();
                    }
                    for utt in seg.push(block) {
                        let _ = tx.send((channel, utt));
                    }
                });
                if let Some(utt) = seg.flush() {
                    let _ = tx.send((channel, utt));
                }
                wav.finish_current();
                if let Err(e) = res {
                    if let Ok(mut g) = rt().lock() {
                        g.status.last_error = Some(e);
                    }
                    emit_state();
                }
            })
            .ok()
    };

    let mic_handle = spawn_channel(Channel::Mic, Arc::clone(&stop), utt_tx.clone(), dir.clone());
    let sys_handle = spawn_channel(Channel::System, Arc::clone(&stop), utt_tx, dir.clone());

    {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        guard.active = Some(ActiveSession {
            name: name.clone(),
            dir,
            started: Instant::now(),
            stop,
            mic_handle,
            sys_handle,
            tx_handle: Some(tx_handle),
        });
        guard.status = MeetingStatus {
            phase: "recording".into(),
            name: Some(name),
            elapsed_secs: 0,
            mic_level: 0.0,
            system_level: 0.0,
            lines: 0,
            detected_call: guard.status.detected_call.clone(),
            invite_dismissed: true,
            last_error: None,
        };
    }
    emit_state();
    emit_changed();
    Ok(status())
}

/// Encerra a reunião em andamento e executa a ação escolhida (`transcribe`, `summarize` ou `nothing`).
pub fn stop_meeting(
    action: StopAction,
    participants: Option<String>,
) -> Result<MeetingStatus, String> {
    let mut session = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        let Some(active) = guard.active.take() else {
            return Ok(guard.status.clone());
        };
        active.stop.store(true, Ordering::Relaxed);
        guard.status.phase = "finishing".into();
        guard.status.mic_level = 0.0;
        guard.status.system_level = 0.0;
        active
    };
    emit_state();
    emit_changed();

    let name = session.name.clone();
    let dir = session.dir.clone();

    std::thread::Builder::new()
        .name("pulse-meeting-finish".into())
        .spawn(move || {
            if let Some(h) = session.mic_handle.take() {
                let _ = h.join();
            }
            if let Some(h) = session.sys_handle.take() {
                let _ = h.join();
            }
            if let Some(h) = session.tx_handle.take() {
                let _ = h.join();
            }

            if let Some(ref raw) = participants {
                let _ = writer::save_participants(&dir, raw);
            }

            if action != StopAction::Nothing {
                let entries = writer::load_jsonl(&dir.join("transcript.jsonl"));
                let _ = writer::write_final_transcript(&dir, &entries);
            }

            {
                let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                guard.status.phase = "idle".into();
                guard.status.name = None;
                guard.status.elapsed_secs = 0;
            }
            emit_state();
            emit_changed();

            if action == StopAction::Summarize {
                let _ = summarize_meeting(&name, None);
            }
        })
        .map_err(|e| e.to_string())?;

    Ok(status())
}

/// Finaliza uma reunião interrompida (`unfinished`), gerando `transcript-final.md/.jsonl/.srt`.
pub fn finalize_meeting(name: &str) -> Result<(), String> {
    let dir = history::resolve_meeting_dir(name)?;
    let entries = writer::load_jsonl(&dir.join("transcript.jsonl"));
    if entries.is_empty() {
        return Err("Esta reunião não possui falas transcritas para finalizar.".into());
    }
    writer::write_final_transcript(&dir, &entries)?;
    emit_changed();
    Ok(())
}

/// Executa revisão, resumo executivo e ata via OpenRouter em thread de fundo.
pub fn summarize_meeting(name: &str, participants: Option<String>) -> Result<(), String> {
    let dir = history::resolve_meeting_dir(name)?;
    if !dir.is_dir() {
        return Err("Pasta da reunião não encontrada.".into());
    }
    if summary::is_summarizing(&dir) {
        return Err("Esta reunião já está sendo processada pela IA.".into());
    }
    // Valida presença da chave antes de disparar em background.
    if crate::subscription_usage::openrouter_key().is_none() {
        return Err(
            "Configure sua chave do OpenRouter na aba Assistente para gerar resumo e ata.".into(),
        );
    }

    std::thread::Builder::new()
        .name("pulse-meeting-summary".into())
        .spawn(move || {
            emit_changed();
            let res = summary::summarize_meeting_dir(&dir, participants.as_deref());
            if let Err(e) = res {
                if let Ok(mut g) = rt().lock() {
                    g.status.last_error = Some(e);
                }
                emit_state();
            }
            emit_changed();
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn dismiss_invite() {
    if let Ok(mut g) = rt().lock() {
        g.status.invite_dismissed = true;
    }
    emit_state();
}

pub fn list_meetings() -> Vec<MeetingInfo> {
    let (active_name, phase) = {
        let g = rt().lock().unwrap_or_else(|e| e.into_inner());
        (g.status.name.clone(), g.status.phase.clone())
    };
    history::list_meetings(active_name.as_deref(), &phase)
}

/// Watcher em segundo plano que detecta chamadas ativas (4s poll, 20s playback mudo, 12s fim).
fn spawn_call_watcher(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("pulse-meeting-call-watcher".into())
        .spawn(move || {
            let mut playback_streak: u32 = 0;
            let mut miss_streak: u32 = 0;
            let mut active_app: Option<String> = None;

            loop {
                std::thread::sleep(CALL_POLL);
                if !config::load().meeting.auto_detect_calls {
                    if active_app.take().is_some() {
                        if let Ok(mut g) = rt().lock() {
                            g.status.detected_call = None;
                            g.status.invite_dismissed = false;
                        }
                        emit_state();
                    }
                    continue;
                }
                if is_active() {
                    continue;
                }

                match detect::detect_active_call() {
                    Some(det) => {
                        miss_streak = 0;
                        let confirmed = if det.playback_only {
                            playback_streak += 1;
                            playback_streak >= CALL_PLAYBACK_POLLS
                        } else {
                            playback_streak = 0;
                            true
                        };
                        if confirmed && active_app.as_deref() != Some(det.app.as_str()) {
                            active_app = Some(det.app.clone());
                            let should_emit = {
                                let mut g = rt().lock().unwrap_or_else(|e| e.into_inner());
                                g.status.detected_call = Some(det.app.clone());
                                !g.status.invite_dismissed
                            };
                            emit_state();
                            if should_emit {
                                let _ = app.emit(MEETING_INVITE_EVENT, &det.app);
                            }
                        }
                    }
                    None => {
                        playback_streak = 0;
                        if active_app.is_some() {
                            miss_streak += 1;
                            if miss_streak >= CALL_END_MISSES {
                                active_app = None;
                                miss_streak = 0;
                                if let Ok(mut g) = rt().lock() {
                                    g.status.detected_call = None;
                                    g.status.invite_dismissed = false;
                                }
                                emit_state();
                            }
                        }
                    }
                }
            }
        });
}
