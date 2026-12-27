//! Ditado local (Speech-to-Text) com pós-processamento opcional via OpenRouter.
//!
//! Reutiliza os modelos STT já instalados no `pulse-assistant-host` (Silero VAD +
//! Parakeet Ultra / Whisper), a chave OpenRouter do chaveiro, as regras de
//! privacidade (`PrivacyConfig`) e o overlay sem foco (`assistant-overlay`).

use super::{config, host, llm, overlay, usage_db};
use host::protocol::Command;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub const DICTATION_CHANGED_EVENT: &str = "pulse://dictation-changed";
pub const DICTATION_STATE_EVENT: &str = "pulse://dictation-state";

const MAX_HISTORY_ENTRIES: usize = 200;
/// Áudios guardados dos ditados mais recentes (reprodução, abertura na pasta
/// e aprendizado de palavras).
const MAX_AUDIO_FILES: usize = 40;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationEntry {
    pub id: i64,
    pub created_at_ms: i64,
    pub raw_text: String,
    pub final_text: String,
    pub post_processed: bool,
    pub prompt_name: Option<String>,
    pub model: Option<String>,
    pub audio_ms: u64,
    pub stt_ms: u64,
    pub pasted: bool,
    /// Modelo de voz que transcreveu o ditado (`None` em ditados antigos).
    pub stt_model: Option<String>,
    /// Já lido pelo aprendizado de palavras.
    pub vocab_reviewed: bool,
    /// `true` quando o arquivo de áudio original existe no disco.
    pub has_audio: bool,
}

/// Ditado ainda não lido pelo aprendizado de palavras.
#[derive(Debug, Clone)]
pub struct VocabularySample {
    pub id: i64,
    pub stt_model: Option<String>,
    pub raw_text: String,
    /// Texto final quando passou pelo pós-processamento.
    pub post_processed: Option<String>,
    /// Áudio do ditado (PCM f32 16 kHz), quando guardado.
    pub audio_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationState {
    /// `"idle"` | `"listening"` | `"transcribing"` | `"polishing"` | `"done"` | `"error"`
    pub phase: String,
    pub partial: String,
    pub level: f32,
    pub last_text: String,
    pub last_error: Option<String>,
    pub post_processed: bool,
}

impl DictationState {
    fn idle() -> Self {
        Self {
            phase: "idle".into(),
            ..Self::default()
        }
    }
}

/// Tempo máximo tolerado em fase `"transcribing"`/`"polishing"` antes de o
/// próximo atalho destravar o ditado (protege contra travamento do processo de voz).
const STUCK_PHASE_TIMEOUT: Duration = Duration::from_secs(45);

struct Runtime {
    active: bool,
    state: DictationState,
    phase_changed_at: Option<Instant>,
    app: Option<AppHandle>,
    /// Arquivo pedido ao processo de voz para guardar o áudio deste ditado.
    audio_file: Option<String>,
    /// Modelo de voz em uso quando o ditado começou.
    stt_model: Option<String>,
}

static RT: OnceLock<Mutex<Runtime>> = OnceLock::new();
static DB: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();

fn rt() -> &'static Mutex<Runtime> {
    RT.get_or_init(|| {
        Mutex::new(Runtime {
            active: false,
            state: DictationState::idle(),
            phase_changed_at: None,
            app: None,
            audio_file: None,
            stt_model: None,
        })
    })
}

pub fn init(app: &AppHandle) {
    if let Ok(mut guard) = rt().lock() {
        guard.app = Some(app.clone());
    }
}

pub fn is_active() -> bool {
    rt().lock().map(|g| g.active).unwrap_or(false)
}

pub fn current_state() -> DictationState {
    rt().lock()
        .map(|g| g.state.clone())
        .unwrap_or_else(|_| DictationState::idle())
}

fn emit_state(state: &DictationState) {
    let app = rt().lock().ok().and_then(|g| g.app.clone());
    if let Some(app) = app {
        let _ = app.emit(DICTATION_STATE_EVENT, state);
    }
}

fn emit_changed() {
    let app = rt().lock().ok().and_then(|g| g.app.clone());
    if let Some(app) = app {
        let _ = app.emit(DICTATION_CHANGED_EVENT, ());
    }
}

fn set_state(state: DictationState) {
    if let Ok(mut guard) = rt().lock() {
        if guard.state.phase != state.phase {
            guard.phase_changed_at = Some(Instant::now());
        }
        guard.state = state.clone();
    }
    // O ditado usa o processo de voz do assistente: cada transição mantém os
    // modelos marcados como carregados e reinicia a contagem de ociosidade
    // (sem isso o host ficava com o modelo residente até o app fechar).
    super::session::note_host_activity();
    emit_state(&state);
}

fn phase_elapsed() -> Option<Duration> {
    rt().lock()
        .ok()
        .and_then(|g| g.phase_changed_at.map(|t| t.elapsed()))
}

/// Alterna o ditado: se ocioso, começa a ouvir; se ouvindo, encerra e transcreve.
pub fn toggle(app: &AppHandle) -> Result<DictationState, String> {
    init(app);
    let phase = current_state().phase;
    match phase.as_str() {
        "listening" => {
            if let Err(e) = stop_and_transcribe() {
                crate::debug::record_failure(
                    "dictation_toggle",
                    0,
                    crate::debug::Failure::new("Falha ao encerrar a gravação do ditado")
                        .stage("stop")
                        .detail(e.clone()),
                );
                cancel_inner(true);
                return Err(e);
            }
            Ok(current_state())
        }
        "transcribing" | "polishing" => {
            if phase_elapsed().is_some_and(|d| d >= STUCK_PHASE_TIMEOUT) {
                crate::debug::record_failure(
                    "dictation_toggle",
                    0,
                    crate::debug::Failure::new(
                        "Ditado destravado após tempo excedido na transcrição",
                    )
                    .stage("watchdog")
                    .detail(format!("phase={phase}")),
                );
                cancel_inner(false);
                if let Err(e) = start(app) {
                    crate::debug::record_failure(
                        "dictation_start",
                        0,
                        crate::debug::Failure::new("Falha ao iniciar o ditado")
                            .stage("start")
                            .detail(e.clone()),
                    );
                    return Err(e);
                }
            }
            Ok(current_state())
        }
        _ => {
            if let Err(e) = start(app) {
                crate::debug::record_failure(
                    "dictation_start",
                    0,
                    crate::debug::Failure::new("Falha ao iniciar o ditado")
                        .stage("start")
                        .detail(e.clone()),
                );
                return Err(e);
            }
            Ok(current_state())
        }
    }
}

/// Inicia a gravação de ditado usando o modelo STT já instalado no host.
pub fn start(app: &AppHandle) -> Result<(), String> {
    init(app);
    let cfg = config::load();
    let stt = super::models::installed_of(super::models::ModelKind::Stt, Some(&cfg.stt_model));
    if stt.is_none() {
        return Err(
            "Nenhum modelo de reconhecimento de voz instalado. Baixe um modelo na aba Assistente."
                .into(),
        );
    }
    if !host::is_available() {
        return Err("Componente de voz do assistente indisponível nesta instalação.".into());
    }
    // Cancela qualquer escuta anterior do assistente antes de assumir o microfone.
    super::session::cancel_for_external();
    // Guarda o áudio em WAV (16 kHz mono 16-bit) para abrir depois ou reler no aprendizado.
    let audio_file = Some(format!(
        "dictation-{}.wav",
        chrono::Utc::now().timestamp_millis()
    ));
    let save_audio = audio_file
        .as_ref()
        .map(|f| audio_dir().join(f).to_string_lossy().into_owned());
    if let Ok(mut guard) = rt().lock() {
        guard.active = true;
        guard.audio_file = audio_file;
        guard.stt_model = stt.map(|m| m.id.to_owned());
    }
    let next = DictationState {
        phase: "listening".into(),
        partial: String::new(),
        level: 0.0,
        last_text: String::new(),
        last_error: None,
        post_processed: false,
    };
    overlay::set_anchor(overlay::Anchor::BottomCenter);
    overlay::set_pill(true);
    // Acorda o WebView2 do overlay antes de emitir o estado para o evento não
    // se perder enquanto o renderer ainda está saindo do `TrySuspend`.
    let _ = overlay::show(app, 176.0, 42.0);
    set_state(next.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        let st = current_state();
        if st.phase == "listening" {
            emit_state(&st);
        }
    });
    if let Err(e) = host::send(&Command::ListenStart {
        wait_seconds: 25.0,
        max_seconds: 60.0,
        continue_seconds: 0.0,
        collect_voice: false,
        manual_stop: true,
        save_audio,
    }) {
        if let Ok(mut guard) = rt().lock() {
            guard.active = false;
        }
        set_state(DictationState {
            phase: "error".into(),
            last_error: Some(e.clone()),
            ..DictationState::default()
        });
        overlay::hide(app);
        return Err(e);
    }
    crate::debug::record("dictation_start", 0, Ok(()));
    Ok(())
}

/// Encerra a gravação e dispara a transcrição imediata do que já foi falado.
pub fn stop_and_transcribe() -> Result<(), String> {
    if !is_active() {
        return Ok(());
    }
    let mut st = current_state();
    st.phase = "transcribing".into();
    set_state(st);
    host::send(&Command::ListenFlush)
}

/// Cancela o ditado sem transcrever nem colar.
pub fn cancel() {
    cancel_inner(true);
}

/// Cancela o ditado sem esconder o overlay (usado ao converter ditado em reunião).
pub fn cancel_keep_overlay() {
    cancel_inner(false);
}

fn cancel_inner(hide_overlay: bool) {
    if !is_active() {
        return;
    }
    if let Ok(mut guard) = rt().lock() {
        guard.active = false;
    }
    discard_audio();
    host::send_if_running(&Command::ListenCancel);
    set_state(DictationState::idle());
    if hide_overlay {
        if let Some(app) = rt().lock().ok().and_then(|g| g.app.clone()) {
            overlay::hide(&app);
        }
    }
}

/// Recebe eventos do `pulse-assistant-host` enquanto `is_active()` for verdadeiro.
/// Retorna `true` se o evento foi consumido pelo módulo de ditado.
pub fn on_host_event(event: &host::protocol::Event) -> bool {
    if !is_active() {
        return false;
    }
    use host::protocol::Event;
    match event {
        Event::Listening | Event::Wake { .. } | Event::Heard { .. } | Event::More { .. } => {
            // Consome eventos de escuta/wake enquanto o ditado está ativo
            // para não vazar para `session::on_host_event` e abrir o overlay do Assistente.
            true
        }
        Event::Level { rms } => {
            if let Ok(mut guard) = rt().lock() {
                guard.state.level = (*rms).clamp(0.0, 1.0);
                let st = guard.state.clone();
                drop(guard);
                emit_state(&st);
            }
            true
        }
        Event::Partial { text } => {
            if let Ok(mut guard) = rt().lock() {
                guard.state.partial = text.clone();
                let st = guard.state.clone();
                drop(guard);
                emit_state(&st);
            }
            true
        }
        Event::Transcribing => {
            let mut st = current_state();
            st.phase = "transcribing".into();
            set_state(st);
            true
        }
        Event::Transcript {
            text,
            audio_ms,
            stt_ms,
            ..
        } => {
            let raw = text.clone();
            let audio_ms = *audio_ms;
            let stt_ms = *stt_ms;
            std::thread::Builder::new()
                .name("pulse-dictation-finish".into())
                .spawn(move || finish_dictation(raw, audio_ms, stt_ms))
                .ok();
            true
        }
        Event::ListenStopped => {
            if let Ok(mut guard) = rt().lock() {
                guard.active = false;
            }
            discard_audio();
            set_state(DictationState::idle());
            if let Some(app) = rt().lock().ok().and_then(|g| g.app.clone()) {
                overlay::hide(&app);
            }
            true
        }
        Event::Error { stage, message, .. }
            if matches!(
                stage.as_str(),
                "listen" | "stt" | "microphone" | "microphone_stream" | "asr"
            ) =>
        {
            if let Ok(mut guard) = rt().lock() {
                guard.active = false;
            }
            discard_audio();
            crate::debug::record_failure(
                "dictation_host_error",
                0,
                crate::debug::Failure::new("Falha no processo de voz durante o ditado")
                    .stage(stage.clone())
                    .detail(message.clone()),
            );
            set_state(DictationState {
                phase: "error".into(),
                last_error: Some(message.clone()),
                ..DictationState::default()
            });
            schedule_overlay_hide(Duration::from_secs(3));
            // `microphone`/`microphone_stream` também são tratados pela sessão do
            // assistente (`fail()`); consumir o evento a deixava presa em
            // `listening`. `listen`/`stt`/`asr` continuam exclusivos do ditado.
            !matches!(stage.as_str(), "microphone" | "microphone_stream")
        }
        Event::AsrState { state, error } if state == "unloaded" => {
            // O processo de voz encerrou/caiu no meio de um ditado: libera o
            // estado ativo para o próximo atalho não ficar preso para sempre.
            if let Ok(mut guard) = rt().lock() {
                guard.active = false;
            }
            discard_audio();
            let detail = error
                .clone()
                .unwrap_or_else(|| "O processo de voz encerrou durante o ditado.".into());
            crate::debug::record_failure(
                "dictation_host_unloaded",
                0,
                crate::debug::Failure::new("Processo de voz encerrou durante o ditado")
                    .stage("host_exit")
                    .detail(detail.clone()),
            );
            set_state(DictationState {
                phase: "error".into(),
                last_error: Some(detail),
                ..DictationState::default()
            });
            schedule_overlay_hide(Duration::from_secs(3));
            // Retorna `false` para `session::on_host_event` também atualizar o
            // estado do modelo de voz para `unloaded`.
            false
        }
        Event::Unloaded => {
            if let Ok(mut guard) = rt().lock() {
                guard.active = false;
            }
            discard_audio();
            set_state(DictationState::idle());
            if let Some(app) = rt().lock().ok().and_then(|g| g.app.clone()) {
                overlay::hide(&app);
            }
            false
        }
        _ => false,
    }
}

/// Apaga o áudio de um ditado que não vai para o histórico.
fn discard_audio() {
    let file = rt().lock().ok().and_then(|mut g| {
        g.stt_model = None;
        g.audio_file.take()
    });
    if let Some(f) = file {
        let _ = std::fs::remove_file(audio_dir().join(f));
    }
}

fn schedule_overlay_hide(delay: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        if !is_active() {
            if let Some(app) = rt().lock().ok().and_then(|g| g.app.clone()) {
                overlay::hide(&app);
            }
            set_state(DictationState::idle());
        }
    });
}

fn finish_dictation(raw_text: String, audio_ms: u64, stt_ms: u64) {
    let cfg = config::load();
    let (audio_file, stt_model) = rt()
        .lock()
        .map(|mut g| (g.audio_file.take(), g.stt_model.take()))
        .unwrap_or_default();
    // Palavras manuais + aprendidas do modelo que transcreveu (só no ditado).
    let (words, spellings) = super::vocabulary::for_model(&cfg.dictation, stt_model.as_deref());
    let cleaned = super::vocabulary::apply_learned_spellings(
        &clean_local_text(&raw_text, cfg.dictation.remove_filler_words, &words),
        &spellings,
    );
    // O áudio só fica se o ditado entrar no histórico.
    let audio_file = audio_file.filter(|f| audio_dir().join(f).is_file());
    if cleaned.is_empty() {
        if let Some(f) = &audio_file {
            let _ = std::fs::remove_file(audio_dir().join(f));
        }
        if let Ok(mut guard) = rt().lock() {
            guard.active = false;
        }
        set_state(DictationState::idle());
        if let Some(app) = rt().lock().ok().and_then(|g| g.app.clone()) {
            overlay::hide(&app);
        }
        return;
    }

    let mut final_text = cleaned.clone();
    let mut post_processed = false;
    let mut prompt_name: Option<String> = None;
    let mut used_model: Option<String> = None;
    let mut warning: Option<String> = None;

    if cfg.dictation.post_process_enabled {
        let mut st = current_state();
        st.phase = "polishing".into();
        st.partial = cleaned.clone();
        set_state(st);

        match post_process_with_openrouter(&cfg, &cleaned, &words) {
            Ok((polished, pname, model)) => {
                if !polished.trim().is_empty() {
                    final_text = polished;
                    post_processed = true;
                    prompt_name = Some(pname);
                    used_model = Some(model);
                }
            }
            Err(e) => {
                // Fallback honesto: entrega a transcrição local e informa o aviso.
                warning = Some(format!(
                    "Pós-processamento falhou (usando texto local): {e}"
                ));
            }
        }
    }

    let paste_res = deliver_text(
        &final_text,
        &cfg.dictation.paste_mode,
        &cfg.dictation.clipboard_handling,
        cfg.dictation.auto_submit,
    );
    let (pasted, paste_err) = match paste_res {
        Ok(was_pasted) => (was_pasted, None),
        Err(e) => (false, Some(e)),
    };

    let entry = DictationEntry {
        id: 0,
        created_at_ms: chrono::Utc::now().timestamp_millis(),
        raw_text: cleaned,
        final_text: final_text.clone(),
        post_processed,
        prompt_name,
        model: used_model,
        audio_ms,
        stt_ms,
        pasted,
        stt_model,
        vocab_reviewed: false,
        has_audio: audio_file.is_some(),
    };
    if insert_history_with_audio(&entry, audio_file.as_deref()).is_err() {
        if let Some(f) = &audio_file {
            let _ = std::fs::remove_file(audio_dir().join(f));
        }
    }
    emit_changed();

    if let Ok(mut guard) = rt().lock() {
        guard.active = false;
    }
    let has_issue = paste_err.is_some() || warning.is_some();
    let paste_failed = paste_err.is_some();
    set_state(DictationState {
        phase: if paste_err.is_some() { "error" } else { "done" }.into(),
        partial: String::new(),
        level: 0.0,
        last_text: final_text,
        last_error: paste_err.or(warning),
        post_processed,
    });
    // Falha de colagem pede ação do usuário (instalar ferramenta): fica mais
    // tempo na tela; o painel de Ditado também mostra o aviso fixo.
    schedule_overlay_hide(Duration::from_millis(if paste_failed {
        6000
    } else if has_issue {
        2400
    } else {
        500
    }));
}

/// Tamanho máximo de cada bloco enviado ao pós-processamento via OpenRouter.
/// Mantém cada resposta bem abaixo do limite de output tokens dos modelos,
/// evitando truncamento em ditados longos (5 min, 15 min, 30 min+).
const POST_PROCESS_CHUNK_CHARS: usize = 2_400;

/// Divide um texto longo em blocos sequenciais de até `max_chars` caracteres,
/// preferindo quebrar em parágrafo, fim de frase ou espaço, sem perder conteúdo
/// e mantendo a ordem exata.
pub fn split_text_for_post_process(text: &str, max_chars: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let max_chars = max_chars.max(64);
    if trimmed.chars().count() <= max_chars {
        return vec![trimmed.to_owned()];
    }

    let mut chunks = Vec::new();
    let mut rest = trimmed;
    while !rest.is_empty() {
        let total_chars = rest.chars().count();
        if total_chars <= max_chars {
            chunks.push(rest.trim().to_owned());
            break;
        }
        let max_byte = rest
            .char_indices()
            .nth(max_chars)
            .map(|(idx, _)| idx)
            .unwrap_or(rest.len());
        let window = &rest[..max_byte];
        let min_preferred_byte = rest
            .char_indices()
            .nth(max_chars / 2)
            .map(|(idx, _)| idx)
            .unwrap_or(0);

        let cut = window
            .rfind("\n\n")
            .filter(|&i| i >= min_preferred_byte)
            .map(|i| i + 2)
            .or_else(|| {
                window
                    .rfind('\n')
                    .filter(|&i| i >= min_preferred_byte)
                    .map(|i| i + 1)
            })
            .or_else(|| {
                [". ", "! ", "? "]
                    .iter()
                    .filter_map(|pat| window.rfind(pat).map(|i| i + pat.len()))
                    .filter(|&i| i >= min_preferred_byte)
                    .max()
            })
            .or_else(|| window.rfind(char::is_whitespace).filter(|&i| i > 0))
            .unwrap_or(max_byte);

        let part = rest[..cut].trim();
        if !part.is_empty() {
            chunks.push(part.to_owned());
        }
        rest = rest[cut..].trim_start();
    }
    chunks
}

/// Calcula um `max_tokens` com folga para o pós-processamento de um bloco.
fn post_process_max_tokens(chunk: &str) -> u32 {
    let chars = chunk.chars().count() as u32;
    // Em pt-BR ~3–4 chars/token; margem generosa cobre também tags `<think>`.
    chars.max(512).clamp(2048, 8192)
}

/// Pós-processamento via OpenRouter reutilizando `llm::complete_with_timeout`, `PrivacyConfig` e `usage_db`.
/// Textos longos são divididos em blocos sequenciais para nunca truncar no limite de saída do modelo.
pub fn post_process_with_openrouter(
    cfg: &config::AssistantConfig,
    text: &str,
    custom_words: &[String],
) -> Result<(String, String, String), String> {
    let key = crate::subscription_usage::openrouter_key()
        .ok_or("Chave do OpenRouter não configurada.")?;
    let model = cfg.dictation_model_or_default().to_owned();
    let prompt_obj = cfg
        .dictation
        .post_process_prompts
        .iter()
        .find(|p| p.id == cfg.dictation.post_process_prompt_id)
        .or_else(|| cfg.dictation.post_process_prompts.first())
        .cloned()
        .unwrap_or_default();

    let mut base_system = prompt_obj.prompt.clone();
    if !custom_words.is_empty() {
        base_system
            .push_str("\n\nVocabulário de referência (use a grafia exata quando aplicável): ");
        base_system.push_str(&custom_words.join(", "));
    }

    let chunks = split_text_for_post_process(text, POST_PROCESS_CHUNK_CHARS);
    if chunks.is_empty() {
        return Ok((String::new(), prompt_obj.name, model));
    }

    let total_chunks = chunks.len();
    let started = Instant::now();
    let mut outputs = Vec::with_capacity(total_chunks);
    let mut total_prompt_tokens: i64 = 0;
    let mut total_completion_tokens: i64 = 0;
    let mut any_prompt_tokens = false;
    let mut any_completion_tokens = false;
    let mut total_cost: f64 = 0.0;
    let mut any_cost = false;
    let mut last_provider: Option<String> = None;

    for (idx, chunk) in chunks.iter().enumerate() {
        let system = if total_chunks > 1 {
            format!(
                "{base_system}\n\nEste é o trecho {}/{total_chunks} de uma transcrição longa. Preserve todo o conteúdo deste trecho na ordem original, sem resumir nem adicionar introduções ou conclusões.",
                idx + 1
            )
        } else {
            base_system.clone()
        };
        let messages = vec![
            json!({ "role": "system", "content": system }),
            json!({ "role": "user", "content": chunk }),
        ];
        let body = llm::build_body(&llm::ChatRequest {
            model: &model,
            messages: &messages,
            tools: &[],
            privacy: &cfg.privacy,
            stream: false,
            max_tokens: post_process_max_tokens(chunk),
            plugins: None,
        });

        match llm::complete_with_timeout(&key, &body, Duration::from_secs(120)) {
            Ok(acc) => {
                if let Some(p) = acc.provider.clone() {
                    last_provider = Some(p);
                }
                if let Some(pt) = acc.usage.prompt_tokens {
                    total_prompt_tokens += pt;
                    any_prompt_tokens = true;
                }
                if let Some(ct) = acc.usage.completion_tokens {
                    total_completion_tokens += ct;
                    any_completion_tokens = true;
                }
                if let Some(cost) = acc.usage.cost_usd {
                    total_cost += cost;
                    any_cost = true;
                }
                if acc.finish_reason.as_deref() == Some("length") {
                    let latency_ms = started.elapsed().as_millis() as i64;
                    let _ = usage_db::record(&usage_db::UsageRecord {
                        ts_ms: usage_db::now_ms(),
                        model: model.clone(),
                        provider: last_provider,
                        kind: "dictation".into(),
                        prompt_tokens: any_prompt_tokens.then_some(total_prompt_tokens),
                        completion_tokens: any_completion_tokens.then_some(total_completion_tokens),
                        images: 0,
                        web_results: 0,
                        cost_usd: any_cost.then_some(total_cost),
                        latency_ms,
                        tools: String::new(),
                        ok: false,
                        question_id: 0,
                    });
                    return Err(
                        "Resposta do pós-processamento truncada pelo limite de tokens do modelo."
                            .into(),
                    );
                }
                let cleaned = strip_think_blocks(&acc.content);
                if !cleaned.is_empty() {
                    outputs.push(cleaned);
                }
            }
            Err(e) => {
                let latency_ms = started.elapsed().as_millis() as i64;
                let _ = usage_db::record(&usage_db::UsageRecord {
                    ts_ms: usage_db::now_ms(),
                    model: model.clone(),
                    provider: last_provider,
                    kind: "dictation".into(),
                    prompt_tokens: any_prompt_tokens.then_some(total_prompt_tokens),
                    completion_tokens: any_completion_tokens.then_some(total_completion_tokens),
                    images: 0,
                    web_results: 0,
                    cost_usd: any_cost.then_some(total_cost),
                    latency_ms,
                    tools: String::new(),
                    ok: false,
                    question_id: 0,
                });
                return Err(e);
            }
        }
    }

    let latency_ms = started.elapsed().as_millis() as i64;
    let _ = usage_db::record(&usage_db::UsageRecord {
        ts_ms: usage_db::now_ms(),
        model: model.clone(),
        provider: last_provider,
        kind: "dictation".into(),
        prompt_tokens: any_prompt_tokens.then_some(total_prompt_tokens),
        completion_tokens: any_completion_tokens.then_some(total_completion_tokens),
        images: 0,
        web_results: 0,
        cost_usd: any_cost.then_some(total_cost),
        latency_ms,
        tools: String::new(),
        ok: true,
        question_id: 0,
    });
    Ok((outputs.join(" "), prompt_obj.name, model))
}

/// Remove blocos `<think>...</think>` e caracteres invisíveis de modelos de raciocínio.
pub fn strip_think_blocks(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find("</think>") {
            rest = &rest[start + end + "</think>".len()..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.replace(['\u{200B}', '\u{FEFF}'], "").trim().to_owned()
}

/// Limpeza local determinística (espaços, vícios de linguagem e vocabulário personalizado).
pub fn clean_local_text(raw: &str, remove_fillers: bool, custom_words: &[String]) -> String {
    let mut text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return text;
    }
    if remove_fillers {
        text = remove_filler_tokens(&text);
    }
    if !custom_words.is_empty() {
        text = apply_custom_words(&text, custom_words);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn remove_filler_tokens(text: &str) -> String {
    const FILLERS: &[&str] = &["uh", "um", "umm", "uhh", "hm", "hmm", "hã", "ãh", "aham"];
    let mut out: Vec<&str> = Vec::new();
    for token in text.split_whitespace() {
        let stripped = token
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        if FILLERS.contains(&stripped.as_str()) {
            continue;
        }
        out.push(token);
    }
    out.join(" ")
}

/// Substitui palavras muito próximas (case-insensitive ou distância de edição 1) pelo termo exato do vocabulário.
pub fn apply_custom_words(text: &str, custom_words: &[String]) -> String {
    let singles: Vec<&str> = custom_words
        .iter()
        .map(String::as_str)
        .filter(|w| !w.contains(' ') && w.chars().count() >= 3)
        .collect();
    if singles.is_empty() {
        return text.to_owned();
    }
    let mut out = Vec::new();
    for token in text.split_whitespace() {
        let prefix_len = token
            .find(|c: char| c.is_alphanumeric())
            .unwrap_or(token.len());
        let suffix_start = token
            .rfind(|c: char| c.is_alphanumeric())
            .map(|i| i + token[i..].chars().next().map_or(0, char::len_utf8))
            .unwrap_or(prefix_len);
        if suffix_start <= prefix_len {
            out.push(token.to_owned());
            continue;
        }
        let core = &token[prefix_len..suffix_start];
        let core_lower = core.to_lowercase();
        let matched = singles.iter().find(|&&w| {
            let wl = w.to_lowercase();
            wl == core_lower
                || (core_lower.chars().count() >= 5 && edit_distance_leq_one(&core_lower, &wl))
        });
        if let Some(&replacement) = matched {
            let mut rebuilt = String::with_capacity(token.len() + replacement.len());
            rebuilt.push_str(&token[..prefix_len]);
            rebuilt.push_str(replacement);
            rebuilt.push_str(&token[suffix_start..]);
            out.push(rebuilt);
        } else {
            out.push(token.to_owned());
        }
    }
    out.join(" ")
}

fn edit_distance_leq_one(a: &str, b: &str) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let diff = ac.len().abs_diff(bc.len());
    if diff > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < ac.len() && j < bc.len() {
        if ac[i] == bc[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if ac.len() > bc.len() {
                i += 1;
            } else if bc.len() > ac.len() {
                j += 1;
            } else {
                i += 1;
                j += 1;
            }
        }
    }
    edits + (ac.len() - i) + (bc.len() - j) <= 1
}

// ---------------------------------------------------------------------------
// Entrega no cursor (Clipboard + Ctrl+V com restauração do clipboard anterior)
// ---------------------------------------------------------------------------

static PASTE_LOCK: Mutex<()> = Mutex::new(());

/// Ferramentas de que a colagem automática depende neste sistema.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PasteSupport {
    /// `true` quando o ditado consegue colar sozinho no cursor.
    pub auto_paste: bool,
    /// `true` quando ao menos copia para a área de transferência.
    pub clipboard: bool,
    /// Pacotes que faltam (ex.: `xdotool`), na ordem sugerida de instalação.
    pub missing: Vec<String>,
    /// Comando sugerido para instalar o que falta, se o gerenciador for conhecido.
    pub install_command: Option<String>,
    /// `"x11"`, `"wayland"` ou `"windows"`.
    pub session: String,
}

/// Decide o que falta a partir das ferramentas presentes (pura, para teste).
pub fn paste_support_from(
    wayland: bool,
    has: &dyn Fn(&str) -> bool,
    package_manager: Option<&str>,
) -> PasteSupport {
    let (typers, clips, want_typer, want_clip): (&[&str], &[&str], &str, &str) = if wayland {
        (
            &["wtype", "ydotool", "xdotool"],
            &["wl-copy", "xclip", "xsel"],
            "wtype",
            "wl-clipboard",
        )
    } else {
        (
            &["xdotool", "ydotool"],
            &["xclip", "xsel"],
            "xdotool",
            "xclip",
        )
    };
    let typer = typers.iter().any(|b| has(b));
    let clip = clips.iter().any(|b| has(b));
    let mut missing = Vec::new();
    if !clip {
        missing.push(want_clip.to_owned());
    }
    if !typer {
        missing.push(want_typer.to_owned());
    }
    let install_command = (!missing.is_empty())
        .then(|| {
            let pkgs = missing.join(" ");
            match package_manager? {
                "apt" => Some(format!("sudo apt install {pkgs}")),
                "dnf" => Some(format!("sudo dnf install {pkgs}")),
                "pacman" => Some(format!("sudo pacman -S {pkgs}")),
                "zypper" => Some(format!("sudo zypper install {pkgs}")),
                _ => None,
            }
        })
        .flatten();
    PasteSupport {
        auto_paste: typer && clip,
        clipboard: clip,
        missing,
        install_command,
        session: if wayland { "wayland" } else { "x11" }.into(),
    }
}

/// Situação da colagem automática nesta máquina (painel de Ditado).
pub fn paste_support() -> PasteSupport {
    #[cfg(target_os = "linux")]
    {
        fn in_path(bin: &str) -> bool {
            std::env::var_os("PATH").is_some_and(|paths| {
                std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
            })
        }
        let manager = ["apt", "dnf", "pacman", "zypper"]
            .into_iter()
            .find(|m| in_path(m));
        paste_support_from(super::x11::wayland_session(), &in_path, manager)
    }
    #[cfg(not(target_os = "linux"))]
    {
        PasteSupport {
            auto_paste: cfg!(windows),
            clipboard: cfg!(windows),
            missing: Vec::new(),
            install_command: None,
            session: if cfg!(windows) { "windows" } else { "other" }.into(),
        }
    }
}

/// Entrega o texto ditado conforme o método de colagem (`ctrl_v`, `ctrl_shift_v`,
/// `shift_insert`, `direct`, `none`) e o comportamento de clipboard (`dont_modify`
/// ou `copy_to_clipboard`). Retorna `Ok(true)` se colou/digitou, `Ok(false)` se não.
pub fn deliver_text(
    text: &str,
    paste_mode: &str,
    clipboard_handling: &str,
    auto_submit: bool,
) -> Result<bool, String> {
    let _guard = PASTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let keep_in_clipboard = clipboard_handling == "copy_to_clipboard";
    platform_deliver(text, paste_mode, keep_in_clipboard, auto_submit)
}

#[cfg(windows)]
fn platform_deliver(
    text: &str,
    paste_mode: &str,
    keep_in_clipboard: bool,
    auto_submit: bool,
) -> Result<bool, String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
        VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_RETURN, VK_SHIFT, VK_V,
    };

    const CF_UNICODETEXT: u32 = 13;

    fn read_clipboard_text() -> Option<String> {
        unsafe {
            if OpenClipboard(None).is_err() {
                return None;
            }
            let result = (|| {
                let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
                let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                    if len > 1_000_000 {
                        break;
                    }
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(HGLOBAL(handle.0));
                Some(text)
            })();
            let _ = CloseClipboard();
            result
        }
    }

    fn write_clipboard_text(text: &str) -> Result<(), String> {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        unsafe {
            // Tenta algumas vezes se outro programa estiver com o clipboard aberto.
            let mut opened = false;
            for _ in 0..5 {
                if OpenClipboard(None).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            if !opened {
                return Err("Não foi possível acessar a área de transferência.".into());
            }
            let _ = EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|e| {
                let _ = CloseClipboard();
                format!("Falha ao alocar memória para o clipboard: {e}")
            })?;
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                let _ = CloseClipboard();
                return Err("Falha ao bloquear memória do clipboard.".into());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0))).is_err() {
                let _ = CloseClipboard();
                return Err("Falha ao gravar texto na área de transferência.".into());
            }
            let _ = CloseClipboard();
            Ok(())
        }
    }

    fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if key_up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn unicode_input(code_unit: u16, key_up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: code_unit,
                    dwFlags: if key_up {
                        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                    } else {
                        KEYEVENTF_UNICODE
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send_enter() {
        std::thread::sleep(Duration::from_millis(60));
        let enter_seq = [key_input(VK_RETURN, false), key_input(VK_RETURN, true)];
        unsafe {
            let _ = SendInput(&enter_seq, std::mem::size_of::<INPUT>() as i32);
        }
    }

    if paste_mode == "none" {
        if keep_in_clipboard {
            write_clipboard_text(text)?;
        }
        return Ok(false);
    }

    if paste_mode == "direct" {
        if keep_in_clipboard {
            write_clipboard_text(text)?;
        }
        std::thread::sleep(Duration::from_millis(40));
        let mut inputs: Vec<INPUT> = Vec::with_capacity(text.len() * 2);
        for unit in text.encode_utf16() {
            if unit == b'\r' as u16 {
                continue;
            }
            if unit == b'\n' as u16 {
                inputs.push(key_input(VK_RETURN, false));
                inputs.push(key_input(VK_RETURN, true));
            } else {
                inputs.push(unicode_input(unit, false));
                inputs.push(unicode_input(unit, true));
            }
        }
        if !inputs.is_empty() {
            let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
            if sent == 0 {
                return Err(
                    "A janela ativa bloqueou a digitação direta (tente o modo Área de transferência)."
                        .into(),
                );
            }
        }
        if auto_submit {
            send_enter();
        }
        return Ok(true);
    }

    let previous = if !keep_in_clipboard {
        read_clipboard_text()
    } else {
        None
    };
    write_clipboard_text(text)?;

    std::thread::sleep(Duration::from_millis(70));
    let paste_seq: Vec<INPUT> = match paste_mode {
        "ctrl_shift_v" => vec![
            key_input(VK_CONTROL, false),
            key_input(VK_SHIFT, false),
            key_input(VK_V, false),
            key_input(VK_V, true),
            key_input(VK_SHIFT, true),
            key_input(VK_CONTROL, true),
        ],
        "shift_insert" => vec![
            key_input(VK_SHIFT, false),
            key_input(VK_INSERT, false),
            key_input(VK_INSERT, true),
            key_input(VK_SHIFT, true),
        ],
        _ => vec![
            key_input(VK_CONTROL, false),
            key_input(VK_V, false),
            key_input(VK_V, true),
            key_input(VK_CONTROL, true),
        ],
    };
    let sent = unsafe { SendInput(&paste_seq, std::mem::size_of::<INPUT>() as i32) };
    if sent == 0 {
        return Err(
            "Texto copiado para a área de transferência (a janela ativa bloqueou a colagem automática)."
                .into(),
        );
    }

    if auto_submit {
        send_enter();
    }

    if let Some(prev) = previous {
        std::thread::sleep(Duration::from_millis(260));
        let _ = write_clipboard_text(&prev);
    }
    Ok(true)
}

#[cfg(target_os = "linux")]
fn platform_deliver(
    text: &str,
    paste_mode: &str,
    keep_in_clipboard: bool,
    auto_submit: bool,
) -> Result<bool, String> {
    use std::io::Write;
    use std::process::{Command as Proc, Stdio};

    fn read_clipboard(wayland: bool) -> Option<String> {
        let attempts: &[(&str, &[&str])] = if wayland {
            &[
                ("wl-paste", &["--no-newline"]),
                ("xclip", &["-o", "-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--output"]),
            ]
        } else {
            &[
                ("xclip", &["-o", "-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--output"]),
            ]
        };
        for (bin, args) in attempts {
            if let Ok(out) = Proc::new(bin).args(*args).stderr(Stdio::null()).output() {
                if out.status.success() {
                    return String::from_utf8(out.stdout).ok();
                }
            }
        }
        None
    }

    fn pipe_clipboard(bin: &str, args: &[&str], text: &str) -> bool {
        Proc::new(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .and_then(|mut c| {
                if let Some(mut s) = c.stdin.take() {
                    s.write_all(text.as_bytes())?;
                }
                c.wait()
            })
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn write_clipboard(wayland: bool, text: &str) -> Result<(), String> {
        let ok = if wayland {
            pipe_clipboard("wl-copy", &[], text)
                || pipe_clipboard("xclip", &["-selection", "clipboard"], text)
                || pipe_clipboard("xsel", &["--clipboard", "--input"], text)
        } else {
            pipe_clipboard("xclip", &["-selection", "clipboard"], text)
                || pipe_clipboard("xsel", &["--clipboard", "--input"], text)
        };
        if ok {
            Ok(())
        } else {
            Err("Instale wl-copy (Wayland) ou xclip/xsel (X11) para copiar o ditado.".into())
        }
    }

    fn run_ok(bin: &str, args: &[&str]) -> bool {
        Proc::new(bin)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    let wayland = super::x11::wayland_session();

    if paste_mode == "none" {
        if keep_in_clipboard {
            write_clipboard(wayland, text)?;
        }
        return Ok(false);
    }

    if paste_mode == "direct" {
        if keep_in_clipboard {
            write_clipboard(wayland, text)?;
        }
        std::thread::sleep(Duration::from_millis(40));
        let typed_via = if wayland {
            if run_ok("wtype", &["--", text]) {
                Some("wtype")
            } else if run_ok("ydotool", &["type", "--", text]) {
                Some("ydotool")
            } else if run_ok("xdotool", &["type", "--clearmodifiers", "--", text]) {
                Some("xdotool")
            } else {
                None
            }
        } else if run_ok("xdotool", &["type", "--clearmodifiers", "--", text]) {
            Some("xdotool")
        } else if run_ok("ydotool", &["type", "--", text]) {
            Some("ydotool")
        } else {
            None
        };
        if let Some(tool) = typed_via {
            if auto_submit {
                std::thread::sleep(Duration::from_millis(60));
                match tool {
                    "wtype" => {
                        let _ = run_ok("wtype", &["-k", "Return"]);
                    }
                    "ydotool" => {
                        let _ = run_ok("ydotool", &["key", "28:1", "28:0"]);
                    }
                    _ => {
                        let _ = run_ok("xdotool", &["key", "Return"]);
                    }
                }
            }
            return Ok(true);
        }
        return Err(if wayland {
            "Instale wtype ou ydotool para digitação direta no Wayland."
        } else {
            "Instale xdotool para digitação direta no X11."
        }
        .into());
    }

    let previous = if !keep_in_clipboard {
        read_clipboard(wayland)
    } else {
        None
    };
    write_clipboard(wayland, text)?;
    std::thread::sleep(Duration::from_millis(70));

    // Keycodes linux/input-event-codes.h: 29=LEFTCTRL, 42=LEFTSHIFT, 47=V, 110=INSERT, 28=ENTER
    let (wtype_args, ydo_args, xdo_key): (&[&str], &[&str], &str) = match paste_mode {
        "ctrl_shift_v" => (
            &[
                "-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl",
            ],
            &["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"],
            "ctrl+shift+v",
        ),
        "shift_insert" => (
            &["-M", "shift", "-k", "Insert", "-m", "shift"],
            &["key", "42:1", "110:1", "110:0", "42:0"],
            "shift+Insert",
        ),
        _ => (
            &["-M", "ctrl", "-k", "v", "-m", "ctrl"],
            &["key", "29:1", "47:1", "47:0", "29:0"],
            "ctrl+v",
        ),
    };

    let pasted_via = if wayland {
        if run_ok("wtype", wtype_args) {
            Some("wtype")
        } else if run_ok("ydotool", ydo_args) {
            Some("ydotool")
        } else if run_ok("xdotool", &["key", "--clearmodifiers", xdo_key]) {
            Some("xdotool")
        } else {
            None
        }
    } else if run_ok("xdotool", &["key", "--clearmodifiers", xdo_key]) {
        Some("xdotool")
    } else if run_ok("ydotool", ydo_args) {
        Some("ydotool")
    } else {
        None
    };

    if let Some(tool) = pasted_via {
        if auto_submit {
            std::thread::sleep(Duration::from_millis(60));
            match tool {
                "wtype" => {
                    let _ = run_ok("wtype", &["-k", "Return"]);
                }
                "ydotool" => {
                    let _ = run_ok("ydotool", &["key", "28:1", "28:0"]);
                }
                _ => {
                    let _ = run_ok("xdotool", &["key", "Return"]);
                }
            }
        }
        if let Some(prev) = previous {
            std::thread::sleep(Duration::from_millis(260));
            let _ = write_clipboard(wayland, &prev);
        }
        return Ok(true);
    }

    Err(if wayland {
        "Copiado (Ctrl+V). Para colar sozinho, instale wtype"
    } else {
        "Copiado (Ctrl+V). Para colar sozinho, instale xdotool"
    }
    .into())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn platform_deliver(
    _text: &str,
    _paste_mode: &str,
    _keep_in_clipboard: bool,
    _auto_submit: bool,
) -> Result<bool, String> {
    Err("Colagem automática de ditado disponível no Windows e Linux.".into())
}

// ---------------------------------------------------------------------------
// Histórico local SQLite (`assistant/dictation.db`)
// ---------------------------------------------------------------------------

fn db_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir()
        .join("assistant")
        .join("dictation.db")
}

fn open_db_at(path: Option<&std::path::Path>) -> Result<Connection, String> {
    let conn = match path {
        Some(p) => {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            Connection::open(p)
        }
        None => Connection::open_in_memory(),
    }
    .map_err(|e| format!("Banco de ditado indisponível: {e}"))?;

    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS dictation_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            created_at_ms INTEGER NOT NULL,
            raw_text TEXT NOT NULL,
            final_text TEXT NOT NULL,
            post_processed INTEGER NOT NULL DEFAULT 0,
            prompt_name TEXT,
            model TEXT,
            audio_ms INTEGER NOT NULL DEFAULT 0,
            stt_ms INTEGER NOT NULL DEFAULT 0,
            pasted INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_dictation_created ON dictation_history(created_at_ms DESC);",
    )
    .map_err(|e| format!("Falha ao preparar banco de ditado: {e}"))?;
    // Colunas do aprendizado de palavras (nulas nos ditados antigos).
    for (column, kind) in [
        ("stt_model", "TEXT"),
        ("audio_file", "TEXT"),
        ("vocab_reviewed", "INTEGER"),
    ] {
        if !has_column(&conn, column) {
            conn.execute_batch(&format!(
                "ALTER TABLE dictation_history ADD COLUMN {column} {kind}"
            ))
            .map_err(|e| format!("Falha ao atualizar banco de ditado: {e}"))?;
        }
    }
    Ok(conn)
}

fn has_column(conn: &Connection, column: &str) -> bool {
    conn.prepare("SELECT name FROM pragma_table_info('dictation_history')")
        .and_then(|mut stmt| {
            let names = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .flatten()
                .collect::<Vec<_>>();
            Ok(names.iter().any(|n| n == column))
        })
        .unwrap_or(false)
}

fn with_db<T>(f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    let cell = DB.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(open_db_at(Some(&db_path()))?);
    }
    f(guard.as_ref().expect("conexão aberta"))
}

/// Pasta dos áudios guardados dos ditados.
pub fn audio_dir() -> PathBuf {
    crate::storage::paths::pulse_local_dir()
        .join("assistant")
        .join("dictation-audio")
}

fn is_safe_audio_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && !name.contains("..")
}

fn resolve_audio_path_in(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    if !is_safe_audio_name(name) {
        return None;
    }
    let path = dir.join(name);
    path.is_file().then_some(path)
}

fn remove_audio_files(files: &[String]) {
    let dir = audio_dir();
    for f in files {
        if is_safe_audio_name(f) {
            let _ = std::fs::remove_file(dir.join(f));
        }
    }
}

const ENTRY_COLUMNS: &str = "id, created_at_ms, raw_text, final_text, post_processed,
    prompt_name, model, audio_ms, stt_ms, pasted, stt_model, vocab_reviewed, audio_file";

fn entry_from_row_in(
    r: &rusqlite::Row<'_>,
    dir: &std::path::Path,
) -> rusqlite::Result<DictationEntry> {
    let audio_file: Option<String> = r.get(12)?;
    let has_audio = audio_file
        .as_deref()
        .and_then(|f| resolve_audio_path_in(dir, f))
        .is_some();
    Ok(DictationEntry {
        id: r.get(0)?,
        created_at_ms: r.get(1)?,
        raw_text: r.get(2)?,
        final_text: r.get(3)?,
        post_processed: r.get::<_, i64>(4)? != 0,
        prompt_name: r.get(5)?,
        model: r.get(6)?,
        audio_ms: r.get::<_, i64>(7)?.max(0) as u64,
        stt_ms: r.get::<_, i64>(8)?.max(0) as u64,
        pasted: r.get::<_, i64>(9)? != 0,
        stt_model: r.get(10)?,
        vocab_reviewed: r.get::<_, Option<i64>>(11)?.is_some_and(|v| v != 0),
        has_audio,
    })
}

fn entry_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DictationEntry> {
    entry_from_row_in(r, &audio_dir())
}

/// Grava a entrada e devolve o id junto com os áudios que deixaram de ser
/// guardados (entradas podadas e além do limite de áudios).
fn insert_history_in(
    conn: &Connection,
    e: &DictationEntry,
    audio_file: Option<&str>,
) -> Result<(i64, Vec<String>), String> {
    conn.execute(
        "INSERT INTO dictation_history
            (created_at_ms, raw_text, final_text, post_processed, prompt_name, model, audio_ms, stt_ms, pasted,
             stt_model, audio_file)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            e.created_at_ms,
            e.raw_text,
            e.final_text,
            if e.post_processed { 1 } else { 0 },
            e.prompt_name,
            e.model,
            e.audio_ms as i64,
            e.stt_ms as i64,
            if e.pasted { 1 } else { 0 },
            e.stt_model,
            audio_file,
        ],
    )
    .map_err(|err| err.to_string())?;
    let id = conn.last_insert_rowid();
    // Áudios além dos mais recentes e das entradas que vão ser podadas.
    let mut dropped: Vec<String> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT audio_file FROM dictation_history
         WHERE audio_file IS NOT NULL AND id NOT IN (
            SELECT id FROM dictation_history WHERE audio_file IS NOT NULL
            ORDER BY created_at_ms DESC LIMIT ?1
         )",
    ) {
        if let Ok(rows) = stmt.query_map(params![MAX_AUDIO_FILES as i64], |r| r.get::<_, String>(0))
        {
            dropped.extend(rows.flatten());
        }
    }
    let _ = conn.execute(
        "UPDATE dictation_history SET audio_file = NULL
         WHERE audio_file IS NOT NULL AND id NOT IN (
            SELECT id FROM dictation_history WHERE audio_file IS NOT NULL
            ORDER BY created_at_ms DESC LIMIT ?1
         )",
        params![MAX_AUDIO_FILES as i64],
    );
    let _ = conn.execute(
        "DELETE FROM dictation_history WHERE id NOT IN (
            SELECT id FROM dictation_history ORDER BY created_at_ms DESC LIMIT ?1
        )",
        params![MAX_HISTORY_ENTRIES as i64],
    );
    Ok((id, dropped))
}

fn insert_history_with_audio(e: &DictationEntry, audio_file: Option<&str>) -> Result<i64, String> {
    let (id, dropped) = with_db(|conn| insert_history_in(conn, e, audio_file))?;
    remove_audio_files(&dropped);
    Ok(id)
}

fn list_history_in(conn: &Connection, limit: usize) -> Result<Vec<DictationEntry>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {ENTRY_COLUMNS} FROM dictation_history ORDER BY created_at_ms DESC LIMIT ?1"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(
            params![limit.clamp(1, MAX_HISTORY_ENTRIES) as i64],
            entry_from_row,
        )
        .map_err(|e| e.to_string())?;
    let out: Vec<DictationEntry> = rows.flatten().collect();
    Ok(out)
}

pub fn list_history(limit: usize) -> Result<Vec<DictationEntry>, String> {
    with_db(|conn| list_history_in(conn, limit))
}

fn audio_files_where(conn: &Connection, filter: &str, id: Option<i64>) -> Vec<String> {
    let sql =
        format!("SELECT audio_file FROM dictation_history WHERE audio_file IS NOT NULL {filter}");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    let values: Vec<i64> = id.into_iter().collect();
    stmt.query_map(rusqlite::params_from_iter(values), |r| {
        r.get::<_, String>(0)
    })
    .map(|r| r.flatten().collect())
    .unwrap_or_default()
}

pub fn delete_entry(id: i64) -> Result<(), String> {
    let files = with_db(|conn| {
        let files = audio_files_where(conn, "AND id = ?1", Some(id));
        conn.execute("DELETE FROM dictation_history WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(files)
    })?;
    remove_audio_files(&files);
    emit_changed();
    Ok(())
}

pub fn clear_history() -> Result<(), String> {
    with_db(|conn| {
        conn.execute("DELETE FROM dictation_history", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    })?;
    // Apaga também áudios órfãos (ditado interrompido no meio).
    if let Ok(dir) = std::fs::read_dir(audio_dir()) {
        for entry in dir.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    emit_changed();
    Ok(())
}

fn pending_vocabulary_in(conn: &Connection, limit: usize) -> Result<Vec<VocabularySample>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, stt_model, raw_text, final_text, post_processed, audio_file
             FROM dictation_history
             WHERE COALESCE(vocab_reviewed, 0) = 0 AND trim(raw_text) <> ''
             ORDER BY created_at_ms DESC
             LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let dir = audio_dir();
    let rows = stmt
        .query_map(params![limit as i64], |r| {
            let post_processed = r.get::<_, i64>(4)? != 0;
            let final_text: String = r.get(3)?;
            let audio_file: Option<String> = r.get(5)?;
            Ok(VocabularySample {
                id: r.get(0)?,
                stt_model: r.get(1)?,
                raw_text: r.get(2)?,
                post_processed: post_processed.then_some(final_text),
                audio_path: audio_file
                    .filter(|f| !f.contains(['/', '\\']))
                    .map(|f| dir.join(f)),
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

/// Ditados ainda não lidos pelo aprendizado, dos mais novos para os mais antigos.
pub fn entries_pending_vocabulary(limit: usize) -> Result<Vec<VocabularySample>, String> {
    with_db(|conn| pending_vocabulary_in(conn, limit))
}

pub fn count_pending_vocabulary() -> Result<u32, String> {
    with_db(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM dictation_history WHERE COALESCE(vocab_reviewed, 0) = 0 AND trim(raw_text) <> ''",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n.max(0) as u32)
        .map_err(|e| e.to_string())
    })
}

fn mark_reviewed_in(conn: &Connection, ids: &[i64]) -> Result<(), String> {
    for id in ids {
        conn.execute(
            "UPDATE dictation_history SET vocab_reviewed = 1 WHERE id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Marca os ditados como lidos pelo aprendizado de palavras (preserva o áudio
/// no disco até o limite `MAX_AUDIO_FILES` para o usuário poder ouvir/abrir).
pub fn mark_vocabulary_reviewed(ids: &[i64]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    with_db(|conn| mark_reviewed_in(conn, ids))?;
    emit_changed();
    Ok(())
}

/// Converte um `.pcm` legado (f32 16 kHz) em `.wav` (16-bit PCM) reproduzível no SO.
fn convert_legacy_pcm_to_wav(pcm_path: &std::path::Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(pcm_path).map_err(|e| format!("Falha ao ler áudio: {e}"))?;
    if bytes.len() < 4 || bytes.len() % 4 != 0 {
        return Err("Arquivo de áudio inválido.".into());
    }
    let samples: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect();
    let sample_rate: u32 = 16_000;
    let data_bytes = (samples.len() * 2).min(u32::MAX as usize - 44) as u32;
    let riff_size = data_bytes.saturating_add(36);
    let byte_rate = sample_rate * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples.iter().take((data_bytes / 2) as usize) {
        let i = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        wav.extend_from_slice(&i.to_le_bytes());
    }
    let wav_path = pcm_path.with_extension("wav");
    std::fs::write(&wav_path, &wav).map_err(|e| format!("Falha ao preparar WAV: {e}"))?;
    Ok(wav_path)
}

fn audio_file_for_id(id: i64) -> Result<Option<String>, String> {
    with_db(|conn| {
        let mut stmt = conn
            .prepare("SELECT audio_file FROM dictation_history WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![id]).map_err(|e| e.to_string())?;
        let Some(row) = rows.next().map_err(|e| e.to_string())? else {
            return Err("Ditado não encontrado.".into());
        };
        row.get::<_, Option<String>>(0).map_err(|e| e.to_string())
    })
}

/// Garante que o áudio do ditado existe e está em `.wav` (migra `.pcm` antigo se preciso).
fn ensure_playable_audio(id: i64) -> Result<PathBuf, String> {
    let name = audio_file_for_id(id)?
        .filter(|f| is_safe_audio_name(f))
        .ok_or_else(|| "Este ditado não tem gravação de áudio disponível.".to_owned())?;
    let dir = audio_dir();
    let path = dir.join(&name);
    if !path.is_file() {
        return Err("O arquivo de áudio deste ditado não está mais na pasta.".into());
    }
    let is_pcm = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pcm"));
    if is_pcm {
        let wav_path = convert_legacy_pcm_to_wav(&path)?;
        if let Some(wav_name) = wav_path.file_name().and_then(|n| n.to_str()) {
            let _ = with_db(|conn| {
                conn.execute(
                    "UPDATE dictation_history SET audio_file = ?1 WHERE id = ?2",
                    params![wav_name, id],
                )
                .map_err(|e| e.to_string())?;
                Ok(())
            });
        }
        let _ = std::fs::remove_file(&path);
        return Ok(wav_path);
    }
    Ok(path)
}

/// Abre o arquivo de áudio original do ditado no reprodutor padrão do sistema.
pub fn open_audio(id: i64) -> Result<(), String> {
    let path = ensure_playable_audio(id)?;
    super::meeting::history::open_path_in_os(&path)
}

/// Abre a pasta de áudios dos ditados; quando `id` tem arquivo salvo, destaca esse arquivo.
pub fn open_folder(id: Option<i64>) -> Result<(), String> {
    let dir = audio_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Some(id) = id {
        if let Ok(path) = ensure_playable_audio(id) {
            return super::meeting::history::reveal_path_in_os(&path);
        }
    }
    super::meeting::history::open_path_in_os(&dir)
}

/// Reprocessa uma entrada do histórico usando o prompt/modelo OpenRouter configurado.
pub fn reprocess_entry(id: i64) -> Result<DictationEntry, String> {
    let entry = with_db(|conn| {
        conn.query_row(
            &format!("SELECT {ENTRY_COLUMNS} FROM dictation_history WHERE id = ?1"),
            params![id],
            entry_from_row,
        )
        .map_err(|_| "Entrada de ditado não encontrada.".to_owned())
    })?;

    let cfg = config::load();
    let (words, _) = super::vocabulary::for_model(&cfg.dictation, entry.stt_model.as_deref());
    let (polished, prompt_name, model) =
        post_process_with_openrouter(&cfg, &entry.raw_text, &words)?;
    with_db(|conn| {
        conn.execute(
            "UPDATE dictation_history
             SET final_text = ?1, post_processed = 1, prompt_name = ?2, model = ?3
             WHERE id = ?4",
            params![polished, prompt_name, model, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })?;
    emit_changed();
    Ok(DictationEntry {
        final_text: polished,
        post_processed: true,
        prompt_name: Some(prompt_name),
        model: Some(model),
        ..entry
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_support_aponta_o_que_falta() {
        // X11 com xclip e sem xdotool (caso real): copia, não cola.
        let s = paste_support_from(false, &|b| b == "xclip", Some("apt"));
        assert!(s.clipboard && !s.auto_paste);
        assert_eq!(s.missing, vec!["xdotool"]);
        assert_eq!(
            s.install_command.as_deref(),
            Some("sudo apt install xdotool")
        );
        // Nada instalado no Wayland, gerenciador desconhecido: sem comando.
        let s = paste_support_from(true, &|_| false, None);
        assert_eq!(s.missing, vec!["wl-clipboard", "wtype"]);
        assert!(s.install_command.is_none() && !s.clipboard);
        // Tudo presente: nada a sugerir.
        let s = paste_support_from(false, &|_| true, Some("apt"));
        assert!(s.auto_paste && s.missing.is_empty() && s.install_command.is_none());
    }

    #[test]
    fn split_text_for_post_process_preserves_order_and_all_sentences() {
        let sentences: Vec<String> = (1..=40)
            .map(|i| {
                format!(
                    "Frase numero {i} com conteudo suficiente para testar o fatiamento sequencial."
                )
            })
            .collect();
        let full = sentences.join(" ");
        let chunks = split_text_for_post_process(&full, 400);
        assert!(chunks.len() > 1);
        for c in &chunks {
            assert!(c.chars().count() <= 400);
        }
        assert_eq!(chunks.join(" "), full);
    }

    #[test]
    fn strips_think_blocks_and_invisible_chars() {
        let raw = "<think>raciocinando aqui</think>\n\u{200B}Olá, mundo!\u{FEFF}";
        assert_eq!(strip_think_blocks(raw), "Olá, mundo!");
    }

    #[test]
    fn host_microphone_error_and_unload_clear_active_dictation() {
        use host::protocol::Event;
        {
            let mut g = rt().lock().unwrap();
            g.active = true;
            g.state = DictationState {
                phase: "listening".into(),
                ..DictationState::default()
            };
        }
        // A sessão do assistente também precisa ver este erro (fail()).
        assert!(!on_host_event(&Event::Error {
            stage: "microphone".into(),
            message: "Microfone indisponível".into(),
            id: None,
        }));
        assert!(!is_active());
        assert_eq!(current_state().phase, "error");

        {
            let mut g = rt().lock().unwrap();
            g.active = true;
            g.state = DictationState {
                phase: "transcribing".into(),
                ..DictationState::default()
            };
        }
        // `AsrState { state: "unloaded" }` devolve `false` para também atualizar `session`,
        // mas precisa limpar `active` para o próximo atalho não ficar preso.
        assert!(!on_host_event(&Event::AsrState {
            state: "unloaded".into(),
            error: None,
        }));
        assert!(!is_active());
        assert_eq!(current_state().phase, "error");

        // Restaura estado limpo para outros testes no mesmo processo.
        set_state(DictationState::idle());
    }

    #[test]
    fn cleans_fillers_and_applies_custom_words() {
        let custom = vec!["OpenRouter".to_owned(), "Tauri".to_owned()];
        let cleaned = clean_local_text("uh vamos usar openroter com tauri, hmm ok.", true, &custom);
        assert_eq!(cleaned, "vamos usar OpenRouter com Tauri, ok.");
    }

    #[test]
    fn history_roundtrip_and_limit() {
        let conn = open_db_at(None).unwrap();
        let (id, _) = insert_history_in(
            &conn,
            &DictationEntry {
                id: 0,
                created_at_ms: 1_700_000_000_000,
                raw_text: "teste bruto".into(),
                final_text: "Teste bruto.".into(),
                post_processed: true,
                prompt_name: Some("Limpar e pontuar".into()),
                model: Some("anthropic/claude-haiku-5.5".into()),
                audio_ms: 1500,
                stt_ms: 210,
                pasted: true,
                stt_model: Some("parakeet-ultra-int8".into()),
                vocab_reviewed: false,
                has_audio: false,
            },
            Some("dictation-1.wav"),
        )
        .unwrap();
        assert!(id > 0);
        let items = list_history_in(&conn, 10).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].final_text, "Teste bruto.");
        assert!(items[0].post_processed);
        assert_eq!(items[0].stt_model.as_deref(), Some("parakeet-ultra-int8"));
        assert!(!items[0].vocab_reviewed);
    }

    fn entry(ms: i64, raw: &str) -> DictationEntry {
        DictationEntry {
            id: 0,
            created_at_ms: ms,
            raw_text: raw.into(),
            final_text: raw.into(),
            post_processed: false,
            prompt_name: None,
            model: None,
            audio_ms: 1000,
            stt_ms: 100,
            pasted: false,
            stt_model: Some("parakeet-ultra-int8".into()),
            vocab_reviewed: false,
            has_audio: false,
        }
    }

    #[test]
    fn aprendizado_le_pendentes_e_marca_lidos_preservando_o_audio() {
        let conn = open_db_at(None).unwrap();
        let (a, _) =
            insert_history_in(&conn, &entry(1, "abre o jay que grid"), Some("a.wav")).unwrap();
        let (b, _) = insert_history_in(&conn, &entry(2, "   "), None).unwrap();
        let (c, _) = insert_history_in(&conn, &entry(3, "o sisplan caiu"), None).unwrap();
        let pending = pending_vocabulary_in(&conn, 10).unwrap();
        // Vazio fica de fora; mais novo primeiro.
        assert_eq!(pending.iter().map(|p| p.id).collect::<Vec<_>>(), vec![c, a]);
        assert!(pending[1].audio_path.as_ref().unwrap().ends_with("a.wav"));
        assert!(pending[0].audio_path.is_none());
        assert!(pending[0].post_processed.is_none());

        mark_reviewed_in(&conn, &[a]).unwrap();
        // O áudio continua associado no banco após o aprendizado.
        assert_eq!(
            audio_files_where(&conn, "AND id = ?1", Some(a)),
            vec!["a.wav".to_owned()]
        );
        let pending = pending_vocabulary_in(&conn, 10).unwrap();
        assert_eq!(pending.iter().map(|p| p.id).collect::<Vec<_>>(), vec![c]);
        let _ = b;
    }

    #[test]
    fn converte_pcm_legado_para_wav_valido() {
        let dir = std::env::temp_dir().join(format!("pulse-dictation-wav-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pcm = dir.join("legacy.pcm");
        let mut raw = Vec::new();
        for s in [0.0_f32, 0.5, -0.5, 1.0] {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(&pcm, &raw).unwrap();
        let wav = convert_legacy_pcm_to_wav(&pcm).unwrap();
        let bytes = std::fs::read(&wav).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(bytes.len(), 44 + 4 * 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn guarda_so_os_audios_mais_recentes() {
        let conn = open_db_at(None).unwrap();
        let mut dropped = Vec::new();
        for i in 0..(MAX_AUDIO_FILES as i64 + 2) {
            let (_, d) =
                insert_history_in(&conn, &entry(i, "texto"), Some(&format!("{i}.pcm"))).unwrap();
            dropped.extend(d);
        }
        assert_eq!(dropped, vec!["0.pcm".to_owned(), "1.pcm".to_owned()]);
    }

    #[test]
    fn banco_antigo_ganha_as_colunas_novas() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE dictation_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT, created_at_ms INTEGER NOT NULL,
                raw_text TEXT NOT NULL, final_text TEXT NOT NULL,
                post_processed INTEGER NOT NULL DEFAULT 0, prompt_name TEXT, model TEXT,
                audio_ms INTEGER NOT NULL DEFAULT 0, stt_ms INTEGER NOT NULL DEFAULT 0,
                pasted INTEGER NOT NULL DEFAULT 0);
             INSERT INTO dictation_history (created_at_ms, raw_text, final_text) VALUES (1, 'a', 'a');",
        )
        .unwrap();
        assert!(!has_column(&conn, "stt_model"));
        // Mesma migração do open_db_at, aplicada a um banco existente.
        for (column, kind) in [
            ("stt_model", "TEXT"),
            ("audio_file", "TEXT"),
            ("vocab_reviewed", "INTEGER"),
        ] {
            conn.execute_batch(&format!(
                "ALTER TABLE dictation_history ADD COLUMN {column} {kind}"
            ))
            .unwrap();
        }
        let items = list_history_in(&conn, 10).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].stt_model.is_none() && !items[0].vocab_reviewed);
    }
}
