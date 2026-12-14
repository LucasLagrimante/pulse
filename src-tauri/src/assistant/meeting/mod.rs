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

use super::{config, dictation, host, overlay, session};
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
    /// `"idle"` | `"recording"` | `"stopmenu"` | `"finishing"` | `"done"` | `"summarizing"` | `"summarized"`
    pub phase: String,
    pub name: Option<String>,
    pub elapsed_secs: u64,
    pub mic_level: f32,
    pub system_level: f32,
    pub lines: usize,
    pub detected_call: Option<String>,
    pub invite_dismissed: bool,
    pub invite_visible: bool,
    pub overlay_card_name: Option<String>,
    pub overlay_card_note: Option<String>,
    pub overlay_chained: bool,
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
            invite_visible: false,
            overlay_card_name: None,
            overlay_card_note: None,
            overlay_chained: false,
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

/// A pasta da reunião que está gravando (ou terminando de gravar).
pub fn recording_name() -> Option<String> {
    let guard = rt().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .active
        .as_ref()
        .map(|a| a.name.clone())
        .or_else(|| match guard.status.phase.as_str() {
            "finishing" | "summarizing" => guard.status.overlay_card_name.clone(),
            _ => None,
        })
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

fn show_meeting_overlay(app: &AppHandle, width: f64, height: f64, pill: bool) {
    overlay::set_anchor(overlay::Anchor::BottomCenter);
    overlay::set_pill(pill);
    let _ = overlay::show(app, width, height);
}

fn hide_overlay_if_free(app: &AppHandle) {
    if !dictation::is_active() {
        overlay::hide(app);
    }
}

/// Atalho global de reunião: inicia se ocioso, abre/fecha menu de encerrar se gravando.
pub fn on_hotkey(app: &AppHandle) {
    let phase = status().phase;
    match phase.as_str() {
        "recording" => show_stop_menu(true),
        "stopmenu" => show_stop_menu(false),
        "idle" | "done" | "summarized" => {
            let _ = start_meeting(app);
        }
        _ => {}
    }
}

/// Converte um ditado em andamento em reunião (botão na pílula de ditado).
pub fn convert_from_dictation(app: &AppHandle) -> Result<MeetingStatus, String> {
    dictation::cancel_keep_overlay();
    start_meeting(app)
}

/// Abre ou fecha o menu flutuante de opções de encerramento mantendo a gravação ativa.
pub fn show_stop_menu(open: bool) {
    let app = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        if guard.active.is_none() {
            return;
        }
        guard.status.phase = if open {
            "stopmenu".into()
        } else {
            "recording".into()
        };
        guard.app.clone()
    };
    if !open {
        if let Some(ref app) = app {
            overlay::set_keyboard(app, false);
        }
    }
    emit_state();
}

/// Dispensa o convite flutuante ou o cartão pós-reunião no overlay.
pub fn dismiss_overlay() {
    let (app, should_hide) = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        if guard.status.invite_visible {
            guard.status.invite_visible = false;
            guard.status.invite_dismissed = true;
        }
        if matches!(guard.status.phase.as_str(), "done" | "summarized") {
            guard.status.phase = "idle".into();
            guard.status.overlay_card_name = None;
            guard.status.overlay_card_note = None;
            guard.status.overlay_chained = false;
        }
        let hide =
            guard.active.is_none() && guard.status.phase == "idle" && !guard.status.invite_visible;
        (guard.app.clone(), hide)
    };
    emit_state();
    if should_hide {
        if let Some(app) = app {
            hide_overlay_if_free(&app);
        }
    }
}

/// Lista os participantes salvos para uma reunião (`participantes.txt`).
pub fn get_participants(name: &str) -> Result<Vec<String>, String> {
    let dir = history::resolve_meeting_dir(name)?;
    Ok(writer::load_participants(&dir))
}

/// Lê o resumo executivo (`resumo.md`) de uma reunião para copiar.
pub fn read_summary(name: &str) -> Result<String, String> {
    history::read_meeting_file(name, "resumo.md")
}

/// Inicia a gravação de uma nova reunião (captura dual + transcrição ao vivo).
pub fn start_meeting(app: &AppHandle) -> Result<MeetingStatus, String> {
    init(app);
    if is_active() {
        show_meeting_overlay(app, 212.0, 42.0, true);
        return Ok(status());
    }
    let cfg = config::load();
    let Some(stt_model) =
        super::models::installed_of(super::models::ModelKind::Stt, Some(&cfg.stt_model))
            .map(|m| m.id.to_owned())
    else {
        return Err(
            "Nenhum modelo de reconhecimento de voz instalado. Baixe um modelo na aba Assistente."
                .into(),
        );
    };
    if !host::is_available() {
        return Err("Componente de voz do assistente indisponível nesta instalação.".into());
    }

    // Garante exclusividade do microfone em relação ao Assistente e Ditado.
    session::cancel_for_external();
    dictation::cancel_keep_overlay();

    let name = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let dir = history::meetings_root().join(&name);
    let writer = Arc::new(TranscriptWriter::new(dir.clone())?);
    super::vocabulary::meetings::record_model(&dir, &stt_model);
    // Palavras aprendidas (de ditados e reuniões) corrigem as falas ao vivo.
    let learned = cfg
        .dictation
        .learned_words_enabled
        .then(|| super::vocabulary::for_model(&cfg.dictation, Some(&stt_model)));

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
                        let mut cleaned = text.trim().to_owned();
                        if let Some((words, spellings)) = &learned {
                            cleaned = super::vocabulary::apply_learned_spellings(
                                &dictation::apply_custom_words(&cleaned, words),
                                spellings,
                            );
                        }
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
            invite_visible: false,
            overlay_card_name: None,
            overlay_card_note: None,
            overlay_chained: false,
            last_error: None,
        };
    }
    show_meeting_overlay(app, 212.0, 42.0, true);
    emit_state();
    emit_changed();
    Ok(status())
}

/// Encerra a reunião em andamento e executa a ação escolhida (`transcribe`, `summarize` ou `nothing`).
pub fn stop_meeting(
    action: StopAction,
    participants: Option<String>,
) -> Result<MeetingStatus, String> {
    let (mut session, app_opt) = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        let Some(active) = guard.active.take() else {
            return Ok(guard.status.clone());
        };
        active.stop.store(true, Ordering::Relaxed);
        guard.status.phase = "finishing".into();
        guard.status.mic_level = 0.0;
        guard.status.system_level = 0.0;
        guard.status.overlay_card_name = Some(active.name.clone());
        guard.status.overlay_card_note = None;
        guard.status.overlay_chained = action == StopAction::Summarize;
        (active, guard.app.clone())
    };
    if let Some(ref app) = app_opt {
        overlay::set_keyboard(app, false);
    }
    emit_state();
    emit_changed();

    let name = session.name.clone();
    let dir = session.dir.clone();
    let elapsed_secs = session.started.elapsed().as_secs();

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

            if action == StopAction::Nothing {
                {
                    let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                    guard.status.phase = "idle".into();
                    guard.status.name = None;
                    guard.status.elapsed_secs = 0;
                    guard.status.overlay_card_name = None;
                    guard.status.overlay_card_note = None;
                    guard.status.overlay_chained = false;
                }
                emit_state();
                emit_changed();
                if let Some(ref app) = app_opt {
                    hide_overlay_if_free(app);
                }
                return;
            }

            let entries = writer::load_jsonl(&dir.join("transcript.jsonl"));
            let lines_count = entries.len();
            let _ = writer::write_final_transcript(&dir, &entries);
            let note = format!(
                "{} · {} {}",
                writer::format_mmss(elapsed_secs * 1000),
                lines_count,
                if lines_count == 1 { "fala" } else { "falas" }
            );

            if action == StopAction::Summarize {
                if crate::subscription_usage::openrouter_key().is_none() {
                    {
                        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                        guard.status.phase = "done".into();
                        guard.status.name = None;
                        guard.status.elapsed_secs = 0;
                        guard.status.overlay_card_name = Some(name.clone());
                        guard.status.overlay_card_note = Some(
                            "Configure sua chave OpenRouter na aba Assistente para resumir.".into(),
                        );
                        guard.status.overlay_chained = false;
                    }
                    emit_state();
                    emit_changed();
                    return;
                }
                {
                    let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                    guard.status.phase = "summarizing".into();
                    guard.status.name = None;
                    guard.status.elapsed_secs = 0;
                    guard.status.overlay_card_name = Some(name.clone());
                    guard.status.overlay_card_note = Some(note.clone());
                    guard.status.overlay_chained = true;
                }
                emit_state();
                emit_changed();
                match summary::summarize_meeting_dir(&dir, None) {
                    Ok(()) => {
                        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                        guard.status.phase = "summarized".into();
                        guard.status.overlay_card_name = Some(name);
                        guard.status.overlay_card_note = Some(note);
                        guard.status.overlay_chained = false;
                    }
                    Err(e) => {
                        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                        guard.status.phase = "done".into();
                        guard.status.overlay_card_name = Some(name);
                        guard.status.overlay_card_note = Some(e.clone());
                        guard.status.last_error = Some(e);
                        guard.status.overlay_chained = false;
                    }
                }
                emit_state();
                emit_changed();
                return;
            }

            {
                let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
                guard.status.phase = "done".into();
                guard.status.name = None;
                guard.status.elapsed_secs = 0;
                guard.status.overlay_card_name = Some(name);
                guard.status.overlay_card_note = Some(note);
                guard.status.overlay_chained = false;
            }
            emit_state();
            emit_changed();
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

    let meeting_name = name.to_owned();
    let app_opt = {
        let mut guard = rt().lock().unwrap_or_else(|e| e.into_inner());
        if guard.active.is_none() {
            guard.status.phase = "summarizing".into();
            guard.status.overlay_card_name = Some(meeting_name.clone());
            guard.status.overlay_card_note = None;
            guard.status.overlay_chained = false;
            guard.status.invite_visible = false;
        }
        guard.app.clone()
    };
    if let Some(ref app) = app_opt {
        overlay::set_keyboard(app, false);
        if !is_active() && !dictation::is_active() {
            show_meeting_overlay(app, 256.0, 42.0, true);
        }
    }
    emit_state();

    std::thread::Builder::new()
        .name("pulse-meeting-summary".into())
        .spawn(move || {
            emit_changed();
            let res = summary::summarize_meeting_dir(&dir, participants.as_deref());
            if let Ok(mut g) = rt().lock() {
                if g.active.is_none()
                    && g.status.overlay_card_name.as_deref() == Some(&meeting_name)
                {
                    match res {
                        Ok(()) => {
                            g.status.phase = "summarized".into();
                            g.status.overlay_card_note = None;
                        }
                        Err(e) => {
                            g.status.phase = "done".into();
                            g.status.overlay_card_note = Some(e.clone());
                            g.status.last_error = Some(e);
                        }
                    }
                } else if let Err(e) = res {
                    g.status.last_error = Some(e);
                }
            }
            emit_state();
            emit_changed();
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn dismiss_invite() {
    dismiss_overlay();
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
                            let show_invite_overlay = {
                                let mut g = rt().lock().unwrap_or_else(|e| e.into_inner());
                                g.status.detected_call = Some(det.app.clone());
                                let can_show = !g.status.invite_dismissed
                                    && g.status.phase == "idle"
                                    && !dictation::is_active();
                                if can_show {
                                    g.status.invite_visible = true;
                                }
                                can_show
                            };
                            emit_state();
                            if show_invite_overlay {
                                show_meeting_overlay(&app, 340.0, 48.0, true);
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
                                let should_hide = {
                                    let mut g = rt().lock().unwrap_or_else(|e| e.into_inner());
                                    let was_invite = g.status.invite_visible;
                                    g.status.detected_call = None;
                                    g.status.invite_dismissed = false;
                                    g.status.invite_visible = false;
                                    was_invite && g.status.phase == "idle" && g.active.is_none()
                                };
                                emit_state();
                                if should_hide {
                                    hide_overlay_if_free(&app);
                                }
                            }
                        }
                    }
                }
            }
        });
}
