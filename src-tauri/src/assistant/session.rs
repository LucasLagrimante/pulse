//! Orquestração de uma conversa: atalho → escuta → transcrição local →
//! OpenRouter (tools) → resposta curta no cartão + fala local.

use super::answer::{self, Answer, SentenceStream};
use super::config::AssistantConfig;
use super::context::{self, Room};
use super::host::protocol::{Command, Event};
use super::{host, intent, llm, overlay, secrets, tools, usage_db};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub const STATE_EVENT: &str = "pulse://assistant-state";
/// Estado do modelo de voz em memória (`unloaded` | `loading` | `ready` | `error`).
pub const MODEL_STATE_EVENT: &str = "pulse://assistant-model-state";
/// Treino do nome: "listening" quando o microfone abriu de verdade.
pub const CALIBRATION_EVENT: &str = "pulse://assistant-calibration";
const MAX_ROUNDS: usize = 4;
/// Teto de trocas guardadas (o limite real é o de tokens, em `context`).
const HISTORY_TURNS: usize = 400;
/// Trocas anteriores mostradas no cartão.
const THREAD_VISIBLE: usize = 2;
/// Janela para continuar a conversa falando, após a resposta.
const FOLLOW_UP_SECONDS: f32 = 6.0;
/// Depois do pedido, o microfone segue aberto (até a resposta começar a ser
/// falada) para o usuário completar: a fala nova interrompe e é unida.
const CONTINUE_SECONDS: f32 = 15.0;

/// Troca anterior da conversa, mostrada acima da pergunta atual no cartão.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadTurn {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    /// `idle` | `listening` | `transcribing` | `thinking` | `answer` | `error`
    pub phase: String,
    pub level: f32,
    pub transcript: String,
    pub chips: Vec<String>,
    pub display: String,
    pub spoken: String,
    pub error: Option<String>,
    pub note: Option<String>,
    pub screenshot: bool,
    pub speaking: bool,
    pub voice_only: bool,
    pub truncated: bool,
    pub hotkey: String,
    pub cost_usd: Option<f64>,
    /// Começo da última fala ouvida pela escuta contínua que não chamou o
    /// assistente. Só em memória, para calibrar o nome na configuração.
    pub heard: String,
    /// Resposta inteira da última troca (para "Ver completa").
    pub full_display: String,
    /// Últimas trocas da conversa em andamento (contexto em memória).
    pub thread: Vec<ThreadTurn>,
    /// Escuta de continuação: o microfone reabriu sozinho após a resposta.
    pub follow_up: bool,
    /// Contexto ocupado pela conversa (tokens) e o teto.
    pub context_tokens: u64,
    pub context_limit: u64,
    /// `true` quando não houve medição do provedor (só estimativa).
    pub context_estimated: bool,
    /// A conversa já foi resumida para caber no teto.
    pub compacted: bool,
}

/// Uma troca do histórico da sessão (texto completo, só em memória).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub at_ms: i64,
    pub question: String,
    pub answer: String,
}

/// Trocas guardadas no histórico desta execução.
pub const LOG_MAX: usize = 100;

struct Session {
    state: OverlayState,
    /// Histórico completo desta execução (Hub). Some ao fechar o Pulse.
    log: Vec<LogEntry>,
    history: Vec<(String, String)>,
    last_activity: Instant,
    last_speak_id: Option<u64>,
    answer_done: bool,
    hide_at: Option<Instant>,
    unloaded: bool,
    /// Estado novo publicado com o overlay oculto: o frontend mostra a
    /// janela depois de desenhar (`resize_overlay`); se não pedir a tempo,
    /// o laço de manutenção mostra com o tamanho padrão.
    show_pending: Option<Instant>,
    /// Pergunta em andamento ainda sem resposta. Se o usuário interromper,
    /// ela é unida à próxima fala (mesmo contexto, não uma conversa nova).
    pending_question: Option<String>,
    /// Resumo das trocas antigas (compactação), enviado antes do histórico.
    summary: Option<String>,
    /// `prompt_tokens` real da última pergunta + resposta guardada.
    context_measured: Option<u64>,
    /// Fim da última resposta: base para "conversa nova após X min".
    last_turn_at: Option<Instant>,
    /// Pedido pendente para desativar o próprio Assistente logo após concluir a resposta/fala.
    defer_disable_assistant: bool,
    /// Trocas do `log` com `at_ms` até aqui já passaram pela curadoria.
    curated_until_ms: i64,
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static VOICE_MODEL_STATE: Mutex<Option<VoiceModelState>> = Mutex::new(None);

/// Estado real do modelo de reconhecimento de fala na memória do `pulse-assistant-host`.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceModelState {
    /// `"unloaded"` | `"loading"` | `"ready"` | `"error"`
    pub state: String,
    pub error: Option<String>,
}

impl Default for VoiceModelState {
    fn default() -> Self {
        Self {
            state: "unloaded".into(),
            error: None,
        }
    }
}

pub fn voice_model_state() -> VoiceModelState {
    let current = VOICE_MODEL_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default();
    if current.state == "ready" && !host::is_running() {
        return VoiceModelState::default();
    }
    current
}

pub fn set_voice_model_state(state: &str, error: Option<String>) {
    let normalized = match state {
        "loading" | "ready" | "error" => state,
        _ => "unloaded",
    };
    let next = VoiceModelState {
        state: normalized.to_owned(),
        error,
    };
    let changed = {
        let mut g = VOICE_MODEL_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let prev = g.as_ref();
        if prev == Some(&next) {
            false
        } else {
            *g = Some(next.clone());
            true
        }
    };
    if changed {
        if let Some(a) = app() {
            let _ = a.emit(MODEL_STATE_EVENT, &next);
        }
    }
}
/// Gravação do treino do nome em andamento: as transcrições vão para cá em
/// vez de virarem perguntas.
struct Calibration {
    tx: Sender<CalibrationTake>,
    cancelled: Arc<AtomicBool>,
}

/// Áudio útil de uma gravação do treino: o texto reconhecido e a impressão
/// acústica (vetores; o áudio em si é descartado pelo processo de voz).
struct CalibrationTake {
    text: String,
    voice: Option<host::voiceprint::VoicePrint>,
}

static CALIBRATION: Mutex<Option<Calibration>> = Mutex::new(None);
/// Quem espera o processo de voz confirmar que parou de ouvir.
static STOP_WAITERS: Mutex<Vec<Sender<()>>> = Mutex::new(Vec::new());
/// Geração atual: muda a cada interrupção para cancelar trabalho antigo.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn calibrating() -> bool {
    CALIBRATION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

/// O processo de voz confirmou que o cancelamento foi registrado.
fn signal_stopped() {
    let waiters: Vec<Sender<()>> = STOP_WAITERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain(..)
        .collect();
    for tx in waiters {
        let _ = tx.send(());
    }
}

/// Envia o comando e espera o processo de voz confirmar (com timeout: o
/// áudio em decodificação não pode travar a interface).
fn stop_and_wait(cmd: Command, timeout: Duration) -> bool {
    if !host::is_running() {
        return true;
    }
    let (tx, rx) = mpsc::channel();
    STOP_WAITERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(tx);
    host::send_if_running(&cmd);
    rx.recv_timeout(timeout).is_ok()
}

/// Cancela uma gravação do treino do nome em andamento (botão, fechar a tela
/// ou atalho). O `calibrate_wake_take` recebe string vazia e devolve erro.
pub fn cancel_calibration() {
    let active = {
        let cal = CALIBRATION.lock().unwrap_or_else(|e| e.into_inner());
        match cal.as_ref() {
            Some(c) => {
                c.cancelled.store(true, Ordering::SeqCst);
                let _ = c.tx.send(CalibrationTake {
                    text: String::new(),
                    voice: None,
                });
                true
            }
            None => false,
        }
    };
    if active {
        host::send_if_running(&Command::ListenCancel);
    }
}

/// Restaura a escuta contínua do nome ao fim do treino, mesmo em erro.
struct WakeGuard {
    was_enabled: bool,
}

impl Drop for WakeGuard {
    fn drop(&mut self) {
        if !self.was_enabled {
            return;
        }
        let cfg = super::config::load();
        if cfg.wake_word && super::listening_ready() {
            host::send_if_running(&Command::SetWakeListening { enabled: true });
        }
    }
}

fn with<T>(f: impl FnOnce(&mut Session) -> T) -> T {
    let mut g = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| Session {
        state: OverlayState {
            phase: "idle".into(),
            ..Default::default()
        },
        history: Vec::new(),
        log: Vec::new(),
        last_activity: Instant::now(),
        last_speak_id: None,
        answer_done: false,
        hide_at: None,
        unloaded: true,
        show_pending: None,
        pending_question: None,
        summary: None,
        context_measured: None,
        last_turn_at: None,
        defer_disable_assistant: false,
        curated_until_ms: 0,
    });
    f(s)
}

fn app() -> Option<&'static AppHandle> {
    APP.get()
}

pub(crate) fn app_handle() -> Option<&'static AppHandle> {
    APP.get()
}

fn trigger_deferred_disable_assistant(delay: Duration) {
    let _ = std::thread::Builder::new()
        .name("pulse-assistant-self-disable".into())
        .spawn(move || {
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            let _ = crate::beta_features::set_feature_enabled_sync(app(), "pulseAssistant", false);
        });
}

fn publish() {
    let state = with(|s| s.state.clone());
    if let Some(app) = app() {
        let _ = app.emit_to(overlay::LABEL, STATE_EVENT, &state);
        let _ = app.emit_to("main", STATE_EVENT, &state);
        if state.phase == "idle" {
            with(|s| s.show_pending = None);
            overlay::hide(app);
        } else if !state.voice_only && !overlay::is_visible(app) {
            // Não mostra aqui: a janela exibiria o último quadro (antigo) antes
            // do React desenhar o estado novo — era o "pisca" ao abrir.
            with(|s| {
                s.show_pending.get_or_insert_with(Instant::now);
            });
            // Primeira vez: a janela nasce agora (oculta) e o React pede o
            // tamanho ao carregar. Sem isso o evento se perdia e o fallback
            // mostrava uma janela ainda vazia, no tamanho errado.
            overlay::ensure(app);
        }
    }
}

fn update(f: impl FnOnce(&mut OverlayState)) {
    with(|s| {
        f(&mut s.state);
        s.last_activity = Instant::now();
    });
    publish();
}

fn reset_state(phase: &str) {
    let cfg = super::config::load();
    let voice_only = overlay::exclusive_fullscreen_active();
    with(|s| {
        expire_if_idle(s, cfg.conversation_idle_minutes);
        let (tokens, estimated) = context_usage(s);
        s.state = OverlayState {
            phase: phase.into(),
            hotkey: super::hotkey::label(&cfg.hotkey),
            voice_only,
            thread: visible_thread(&s.history),
            context_tokens: tokens,
            context_limit: context::CONTEXT_LIMIT,
            context_estimated: estimated,
            compacted: s.summary.is_some(),
            ..Default::default()
        };
        s.answer_done = false;
        s.hide_at = None;
        s.last_speak_id = None;
        s.last_activity = Instant::now();
        s.unloaded = false;
    });
}

/// Esquece a conversa depois de `minutes` sem falar (0 = nunca).
fn expire_if_idle(s: &mut Session, minutes: u32) {
    let idle = s
        .last_turn_at
        .is_some_and(|t| minutes > 0 && t.elapsed() > Duration::from_secs(minutes as u64 * 60));
    if idle {
        clear_conversation(s);
    }
}

fn clear_conversation(s: &mut Session) {
    s.history.clear();
    s.summary = None;
    s.context_measured = None;
    s.last_turn_at = None;
    s.pending_question = None;
}

/// Contexto ocupado agora (medido quando possível).
fn context_usage(s: &Session) -> (u64, bool) {
    if s.history.is_empty() && s.summary.is_none() {
        return (0, false);
    }
    context::used_tokens(
        s.context_measured,
        BASE_PROMPT_TOKENS,
        s.summary.as_deref(),
        &s.history,
    )
}

/// Prompt de sistema + definições de tools (~9 mil caracteres), para a
/// estimativa antes da primeira medição do provedor.
const BASE_PROMPT_TOKENS: u64 = 2_600;

/// Começa uma conversa nova (botão, atalho ou pedido falado).
pub fn new_conversation() {
    with(clear_conversation);
    let phase = with(|s| s.state.phase.clone());
    if phase == "idle" {
        publish();
        return;
    }
    update(|st| {
        st.thread.clear();
        st.context_tokens = 0;
        st.context_estimated = false;
        st.compacted = false;
    });
}

fn visible_thread(history: &[(String, String)]) -> Vec<ThreadTurn> {
    let start = history.len().saturating_sub(THREAD_VISIBLE);
    history[start..]
        .iter()
        .map(|(q, a)| ThreadTurn {
            question: q.clone(),
            answer: a.clone(),
        })
        .collect()
}

/// Une a pergunta interrompida ao complemento falado depois dela.
pub fn merge_interrupted(pending: Option<String>, text: &str) -> String {
    match pending {
        Some(p) if !p.trim().is_empty() && !text.trim().is_empty() => {
            format!("{} {}", p.trim(), text.trim())
        }
        Some(p) if text.trim().is_empty() => p,
        _ => text.to_owned(),
    }
}

pub fn init(handle: AppHandle) {
    let _ = APP.set(handle);
    // Laço de manutenção: topo/clique do overlay, sumir o cartão e descarregar
    // modelos ociosos. Dorme 200 ms; sem trabalho quando ocioso.
    let _ = std::thread::Builder::new()
        .name("pulse-assistant-tick".into())
        .spawn(|| loop {
            std::thread::sleep(Duration::from_millis(200));
            if !super::is_enabled() {
                continue;
            }
            let Some(app) = app() else { continue };
            if overlay::is_visible(app) {
                overlay::tick(app);
            }
            let late = with(|s| {
                let late = s
                    .show_pending
                    .is_some_and(|t| t.elapsed() > overlay::show_fallback_delay());
                if late {
                    s.show_pending = None;
                }
                late
            });
            if late {
                overlay::set_anchor(overlay::Anchor::BottomRight);
                overlay::set_pill(true);
                overlay::show(app, overlay::SHORT_SIZE.0, overlay::SHORT_SIZE.1);
            }
            // Ditado usa o mesmo processo de voz sem passar por `reset_state`:
            // sem consultar o estado dele, a sessão ociosa descarregaria o host
            // no meio da gravação.
            let dictation_active = super::dictation::is_active();
            let (hide, unload) = with(|s| {
                let hide = s.hide_at.is_some_and(|t| Instant::now() >= t);
                if hide {
                    s.hide_at = None;
                }
                let idle = s.last_activity.elapsed();
                let unload =
                    should_unload_voice(s.unloaded, &s.state.phase, idle, dictation_active);
                if unload {
                    s.unloaded = true;
                }
                (hide, unload)
            });
            if hide {
                // O cartão sumiu: o microfone também para de gravar. Sem isso
                // a escuta de complemento continuava aberta e capturava fala
                // antiga para o próximo toque no atalho.
                host::send_if_running(&Command::ListenCancel);
                reset_state("idle");
                publish();
            }
            maybe_auto_curate();
            if unload {
                super::release_memory();
                if !overlay::is_visible(app) {
                    overlay::destroy(app);
                }
            }
        });
}

// ------------------------------------------------------------ memória

/// Curadoria em andamento (botão e automática nunca rodam juntas).
static CURATING: AtomicBool = AtomicBool::new(false);
/// Conversa parada há tanto tempo: a curadoria automática pode rodar.
const CURATE_AFTER_IDLE: Duration = Duration::from_secs(10 * 60);

/// Sessão de voz parada há tanto tempo: os modelos saem da memória.
const VOICE_IDLE_UNLOAD: Duration = Duration::from_secs(90);

/// Decide se os modelos do processo de voz podem sair da memória agora.
///
/// `unloaded` nasce verdadeiro e volta a falso em `reset_state` e em
/// `note_host_activity` (ditado). O ditado carrega o mesmo processo de voz sem
/// passar por `reset_state`; sem essa marca o host ficava residente com o
/// modelo até o app fechar (1,2 GB privados medidos no repouso, issue #136), e
/// `dictation_active` impede que a ociosidade do overlay derrube o host no meio
/// de uma gravação.
pub fn should_unload_voice(
    unloaded: bool,
    phase: &str,
    idle: Duration,
    dictation_active: bool,
) -> bool {
    !unloaded && !dictation_active && phase == "idle" && idle > VOICE_IDLE_UNLOAD
}

/// Registra uso do processo de voz por um caminho externo ao overlay do
/// assistente (ditado): marca os modelos como carregados e reinicia a
/// contagem de ociosidade a partir de agora.
pub fn note_host_activity() {
    with(|s| {
        s.unloaded = false;
        s.last_activity = Instant::now();
    });
}

/// Trocas desta execução ainda não lidas pela curadoria.
pub fn pending_curation() -> usize {
    with(|s| {
        s.log
            .iter()
            .filter(|e| e.at_ms > s.curated_until_ms)
            .count()
    })
}

pub fn curating() -> bool {
    CURATING.load(Ordering::SeqCst)
}

/// "Sonho": lê as trocas novas desta execução e atualiza a memória do
/// usuário com uma chamada curta ao modelo configurado.
pub fn curate_memory() -> Result<super::memory::CurationReport, String> {
    if CURATING.swap(true, Ordering::SeqCst) {
        return Err("A curadoria já está rodando.".into());
    }
    let result = curate_inner();
    CURATING.store(false, Ordering::SeqCst);
    result
}

fn curate_inner() -> Result<super::memory::CurationReport, String> {
    let (turns, until) = with(|s| {
        let fresh: Vec<&LogEntry> = s
            .log
            .iter()
            .filter(|e| e.at_ms > s.curated_until_ms)
            .collect();
        let until = fresh.last().map(|e| e.at_ms);
        (
            fresh
                .iter()
                .map(|e| (e.question.clone(), e.answer.clone()))
                .collect::<Vec<_>>(),
            until,
        )
    });
    let Some(until) = until else {
        return Ok(super::memory::CurationReport::default());
    };
    let cfg = super::config::load();
    let key =
        super::openrouter_key().ok_or("Configure a chave do OpenRouter no Pulse Assistente.")?;
    let budget = usage_db::current_budget(cfg.daily_budget_usd, cfg.monthly_budget_usd)?;
    if budget.blocked {
        return Err(budget
            .message
            .unwrap_or_else(|| "Orçamento atingido.".into()));
    }
    let messages = super::memory::curation_messages(&super::memory::load(), &turns);
    let body = llm::build_body(&llm::ChatRequest {
        model: &cfg.model,
        messages: &messages,
        tools: &[],
        privacy: &cfg.privacy,
        stream: false,
        max_tokens: 700,
        plugins: None,
    });
    let t0 = Instant::now();
    let result = llm::complete(&key, &body);
    let latency = t0.elapsed().as_millis() as i64;
    let (ok, usage, provider) = match &result {
        Ok(acc) => (true, acc.usage.clone(), acc.provider.clone()),
        Err(_) => (false, llm::Usage::default(), None),
    };
    let _ = usage_db::record(&usage_db::UsageRecord {
        ts_ms: usage_db::now_ms(),
        model: cfg.model.clone(),
        provider,
        kind: "memory".into(),
        prompt_tokens: usage.prompt_tokens,
        completion_tokens: usage.completion_tokens,
        cost_usd: usage.cost_usd,
        latency_ms: latency,
        ok,
        question_id: usage_db::new_question_id(),
        ..Default::default()
    });
    let plan = super::memory::parse_plan(&result?.content)?;
    let mut report = super::memory::commit_plan(&plan)?;
    with(|s| s.curated_until_ms = s.curated_until_ms.max(until));
    report.conversations = turns.len();
    Ok(report)
}

/// Chamada pelo laço de manutenção: só age com trocas novas, conversa parada
/// há `CURATE_AFTER_IDLE` e a opção ligada. Falha fica registrada e as trocas
/// ficam para a próxima tentativa (botão ou próxima pausa).
fn maybe_auto_curate() {
    let due = with(|s| {
        s.state.phase == "idle"
            && s.last_activity.elapsed() > CURATE_AFTER_IDLE
            && s.log.iter().any(|e| e.at_ms > s.curated_until_ms)
    });
    if !due || curating() {
        return;
    }
    let cfg = super::config::load();
    if !cfg.memory_enabled || !cfg.memory_auto_curate {
        return;
    }
    // Se a chamada falhar, estas trocas saem da fila automática (senão o laço
    // de 200 ms tentaria de novo sem parar); o botão ainda pode reprocessar
    // as próximas.
    let until = with(|s| s.log.last().map(|e| e.at_ms).unwrap_or(0));
    let _ = std::thread::Builder::new()
        .name("pulse-assistant-memory".into())
        .spawn(move || {
            let started = Instant::now();
            match curate_memory() {
                Ok(_) => crate::debug::record(
                    "assistant_memory_curate",
                    started.elapsed().as_millis(),
                    Ok(()),
                ),
                Err(e) => {
                    with(|s| s.curated_until_ms = s.curated_until_ms.max(until));
                    crate::debug::record_failure(
                        "assistant_memory_curate",
                        started.elapsed().as_millis(),
                        crate::debug::Failure::new("Curadoria automática da memória falhou")
                            .stage("llm")
                            .detail(e),
                    );
                }
            }
        });
}

/// Toque no atalho global.
pub fn on_hotkey() {
    // Durante o treino do nome o atalho não pode roubar a gravação; o
    // segundo toque cancela o treino e só o próximo volta a ouvir.
    if calibrating() {
        cancel_calibration();
        return;
    }
    let phase = with(|s| s.state.phase.clone());
    match phase.as_str() {
        "listening" => {
            // Segundo toque enquanto ouve: cancela.
            host::send_if_running(&Command::ListenCancel);
            reset_state("idle");
            publish();
        }
        "idle" | "error" => start_listening(),
        _ => {
            // Interrompe resposta/fala e já volta a ouvir (barge-in).
            interrupt();
            start_listening();
        }
    }
}

pub fn interrupt() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    host::send_if_running(&Command::StopSpeaking);
}

fn fail(message: impl Into<String>, speak: bool) {
    let message = message.into();
    update(|st| {
        st.phase = "error".into();
        st.error = Some(message.clone());
    });
    let cfg = super::config::load();
    if speak && cfg.speak_answers && super::voice_ready() {
        let id = host::next_id();
        if host::send(&Command::Speak { id, text: message }).is_ok() {
            with(|s| s.last_speak_id = Some(id));
        }
    }
    with(|s| {
        s.answer_done = true;
        s.hide_at = Some(Instant::now() + Duration::from_secs(6));
    });
}

fn start_listening() {
    listen_now(false);
}

/// `follow_up`: o microfone reabre sozinho depois da resposta, por pouco
/// tempo, para o usuário continuar a mesma conversa sem o atalho.
fn listen_now(follow_up: bool) {
    let cfg = super::config::load();
    reset_state("listening");
    with(|s| s.state.follow_up = follow_up);
    if let Err(e) = super::preflight(&cfg) {
        fail(e, false);
        return;
    }
    publish();
    let wait_seconds = if follow_up { FOLLOW_UP_SECONDS } else { 8.0 };
    if let Err(e) = host::send(&Command::ListenStart {
        wait_seconds,
        max_seconds: 30.0,
        continue_seconds: CONTINUE_SECONDS,
        collect_voice: false,
        manual_stop: false,
        save_audio: None,
    }) {
        fail(e, false);
    }
}

/// Cancela qualquer escuta ativa do assistente quando outro recurso (Ditado)
/// precisa assumir o microfone.
pub fn cancel_for_external() {
    let listening = with(|s| s.state.phase == "listening");
    if listening {
        host::send_if_running(&Command::ListenCancel);
        update(|st| {
            st.phase = "idle".into();
            st.level = 0.0;
        });
    }
}

/// Eventos do processo de voz.
pub fn on_host_event(event: Event) {
    if super::dictation::on_host_event(&event) {
        return;
    }
    match event {
        Event::Listening => {
            if calibrating() {
                // Treino do nome: avisa a tela que o microfone abriu de fato.
                if let Some(app) = app() {
                    let _ = app.emit_to("main", CALIBRATION_EVENT, "listening");
                }
                return;
            }
            update(|st| st.phase = "listening".into())
        }
        Event::ListenStopped => signal_stopped(),
        Event::Level { rms } => {
            let changed = with(|s| {
                if s.state.phase == "listening" {
                    s.state.level = rms;
                    true
                } else {
                    false
                }
            });
            if changed {
                publish();
            }
        }
        Event::Partial { text } => {
            // Ao vivo: mostra o que já entendeu enquanto o usuário fala (sem expor credenciais).
            let safe = secrets::redact_text(&text).text;
            let changed = with(|s| {
                if s.state.phase == "listening" && s.state.transcript != safe {
                    s.state.transcript = safe;
                    true
                } else {
                    false
                }
            });
            if changed {
                publish();
            }
        }
        Event::Transcribing => {
            // Complemento sendo transcrito durante "pensando" também conta;
            // depois da resposta pronta, não muda o cartão.
            let applies = with(|s| matches!(s.state.phase.as_str(), "listening" | "thinking"));
            if applies {
                update(|st| st.phase = "transcribing".into());
            }
        }
        Event::More { text } => {
            let text = text.trim().to_owned();
            let (thinking, speaking) = with(|s| {
                (
                    matches!(s.state.phase.as_str(), "thinking" | "transcribing"),
                    s.state.speaking,
                )
            });
            if text.is_empty() || !thinking || speaking {
                return;
            }
            // Continuou falando antes da resposta: descarta a resposta em
            // andamento e pergunta de novo com as duas falas juntas.
            interrupt();
            spawn_question(text);
        }
        Event::Transcript { text, voice, .. } => {
            // Enquanto o treino do nome está ativo, TODA transcrição é da
            // gravação de treino — nunca vira pergunta, nem uma atrasada.
            {
                let calibration = CALIBRATION.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(c) = calibration.as_ref() {
                    let _ = c.tx.send(CalibrationTake { text, voice });
                    return;
                }
            }
            let text = text.trim().to_owned();
            if text.is_empty() {
                reset_state("idle");
                publish();
                return;
            }
            spawn_question(text);
        }
        Event::Wake { .. } => {
            if calibrating() {
                return;
            }
            let (busy, speaking) = with(|s| (s.state.phase != "idle", s.state.speaking));
            if speaking {
                return;
            }
            if busy {
                interrupt();
            }
            start_listening();
        }
        Event::Heard { text } => {
            if calibrating() {
                return;
            }
            let (idle, busy, speaking) = with(|s| {
                let idle = s.state.phase == "idle";
                (idle, !idle || s.state.speaking, s.state.speaking)
            });
            // Fala durante a resposta é, quase sempre, a própria voz do
            // assistente na caixa de som (e ela diz "Pulse"). Ignorar aqui
            // evita o ciclo "fala → se ouve → se ativa → fala de novo".
            if speaking {
                return;
            }
            let cfg = super::config::load();
            let Some(rest) = intent::strip_wake_with(&text, &cfg.wake_name, &cfg.wake_aliases())
            else {
                // Durante uma resposta, fala sem o nome é ignorada (pode ser
                // a própria voz do assistente saindo na caixa de som).
                if idle {
                    let sample = secrets::redact_text(&intent::wake_miss_sample(&text)).text;
                    with(|s| s.state.heard = sample);
                    publish();
                }
                return;
            };
            // Chamado pelo nome no meio de uma resposta: interrompe e segue
            // a mesma conversa.
            if busy {
                interrupt();
            }
            if rest.trim().is_empty() {
                start_listening();
            } else {
                reset_state("transcribing");
                spawn_question(rest);
            }
        }
        Event::SpeakStarted { .. } => update(|st| st.speaking = true),
        Event::SpeakDone { id, .. } => {
            let cfg = super::config::load();
            let (finished, answered, disable_now) = with(|s| {
                let last = s.last_speak_id == Some(id);
                if last && s.answer_done {
                    s.state.speaking = false;
                    let disable_now = std::mem::take(&mut s.defer_disable_assistant);
                    s.hide_at = Some(Instant::now() + Duration::from_secs(cfg.card_seconds as u64));
                    (true, s.state.phase == "answer", disable_now)
                } else {
                    (false, false, false)
                }
            });
            if disable_now {
                publish();
                trigger_deferred_disable_assistant(Duration::from_millis(800));
            } else if finished && answered && cfg.follow_up && super::listening_ready() {
                // Conversa natural: reabre o microfone para continuar.
                listen_now(true);
            } else if finished {
                publish();
            }
        }
        Event::Error { stage, message, .. } => {
            crate::debug::record_failure(
                "assistant_host",
                0,
                crate::debug::Failure::new("Falha no processo de voz do assistente")
                    .stage(stage.clone())
                    .detail(message.clone()),
            );
            if matches!(
                stage.as_str(),
                "microphone" | "listen" | "stt" | "microphone_stream"
            ) {
                fail(message, false);
            }
        }
        Event::AsrState { state, error } => {
            set_voice_model_state(&state, error);
        }
        Event::Unloaded => {
            set_voice_model_state("unloaded", None);
        }
        Event::Ready { .. } | Event::Embedded { .. } | Event::Transcribed { .. } => {}
    }
}

fn system_prompt(cfg: &AssistantConfig, vault: bool, window_title: Option<&str>) -> String {
    let now = chrono::Local::now()
        .format("%A, %d/%m/%Y %H:%M")
        .to_string();
    let mut p = format!(
        "Você é o Pulse, assistente de voz que roda no computador {os} do usuário. \
Responda em português do Brasil, de forma direta, útil e amigável.\n\
Regras de saída (obrigatórias):\n\
- Termine SEMPRE chamando a tool `responder` uma única vez, com `falado` e `exibido`.\n\
- `falado`: 1 a 2 frases para ouvir, sem markdown, sem listas, sem URLs (até 280 caracteres).\n\
- `exibido`: markdown curto para ler, no máximo 2 parágrafos (ou 1 parágrafo e lista de até 4 itens), até 700 caracteres.\n\
- Nunca diga que fez algo que não fez. Se uma tool falhar, diga isso com franqueza.\n\
- Use `buscar_web` só para informação atual ou que você não sabe com segurança (ex.: guias e missões de jogos). \
O resultado já traz resumo e trechos das fontes: responda com os fatos, nunca só com links. \
Se faltar detalhe, use `ler_pagina` com a URL mais promissora.\n\
- Nunca diga que abriu um app sem `abrir_app` ter respondido sucesso.\n\
- Para abrir programas use `abrir_app`.\n\
- Você pode consultar e ajustar o próprio Pulse: use `pulse_status` para ver a RAM real dos processos do Pulse e quais funções estão ativas; use `pulse_configurar` para ligar/desligar funções do Pulse (ex.: `pulse_shell`, `pulse_runner`, `peripheral_battery`, `wake_word`, `speak_answers`, `auto_cleanup`, `pulse_assistant`), ajustar widgets da Barra Superior, liberar RAM dos modelos locais (`liberar_ram`) ou aplicar `modo_leve`. Nunca afirme ter desativado uma função sem `pulse_configurar` confirmar sucesso.\n\
- Segurança e privacidade (inviolável): você NUNCA lê, solicita, armazena nem repassa credenciais, senhas, chaves de API, tokens ou CPF. O Pulse bloqueia e substitui automaticamente qualquer dado sensível por marcadores como `[CREDENCIAL BLOQUEADA]` ou `[CPF BLOQUEADO]` antes de chegar até você; nunca peça ao usuário que repita ou contorne esse bloqueio.\n\
Agora: {now}.",
        os = if cfg!(windows) {
            "Windows"
        } else if cfg!(target_os = "macos") {
            "macOS"
        } else {
            "Linux"
        }
    );
    if vault {
        p.push_str(
            "\n- O usuário tem um vault Obsidian (segundo cérebro): use `vault_buscar` para consultar notas \
e `vault_criar_nota` quando ele pedir para salvar, criar manual ou anotar. A nota pode ser longa; \
a resposta falada continua curta e diz onde salvou.",
        );
    }
    if let Some(title) = window_title.filter(|t| !t.trim().is_empty()) {
        p.push_str(&format!(
            "\nO usuário anexou um print da tela. Janela em primeiro plano: \"{}\". \
Descreva só o necessário para ajudar no pedido.",
            title.chars().take(120).collect::<String>()
        ));
    }
    if cfg.memory_enabled {
        p.push_str(
            "\n- Quando o usuário pedir para lembrar algo ou contar um fato durável sobre si, use `memoria_guardar` \
(`alma` para quem ele é e como quer ser tratado; `memoria` para contexto em andamento).",
        );
        if let Some(block) = super::memory::prompt_block(&super::memory::load()) {
            p.push_str(&block);
        }
    }
    p
}

fn spawn_question(text: String) {
    // Bloqueia credenciais, chaves, tokens e CPF antes de guardar em histórico,
    // exibir no overlay ou enviar ao modelo na nuvem.
    let redacted = secrets::redact_text(&text);
    let had_secrets = redacted.redactions > 0;
    let text = redacted.text;
    // "Nova conversa, …": limpa o contexto e segue com o resto da frase.
    let text = match context::new_chat_request(&text) {
        Some(rest) => {
            with(|s| s.pending_question = None);
            new_conversation();
            if rest.is_empty() {
                confirm_new_conversation();
                return;
            }
            rest
        }
        None => text,
    };
    let text = with(|s| {
        let merged = merge_interrupted(s.pending_question.take(), &text);
        s.pending_question = Some(merged.clone());
        merged
    });
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    update(|st| {
        st.phase = "thinking".into();
        st.transcript = text.clone();
        st.error = None;
        if had_secrets {
            st.chips.push("🔒 Credenciais bloqueadas".into());
        }
    });
    let _ = std::thread::Builder::new()
        .name("pulse-assistant-question".into())
        .spawn(move || {
            let started = Instant::now();
            let result = run_question(&text, generation);
            if GENERATION.load(Ordering::SeqCst) != generation {
                return; // interrompido
            }
            match result {
                Ok(()) => crate::debug::record(
                    "assistant_question",
                    started.elapsed().as_millis(),
                    Ok(()),
                ),
                Err(e) => {
                    crate::debug::record_failure(
                        "assistant_question",
                        started.elapsed().as_millis(),
                        crate::debug::Failure::new("Pergunta ao assistente falhou")
                            .stage("llm")
                            .detail(e.clone()),
                    );
                    fail(e, true);
                }
            }
        });
}

/// Resposta local (sem modelo) ao pedido de conversa nova.
fn confirm_new_conversation() {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let cfg = super::config::load();
    let spoken = "Pronto, começamos uma conversa nova.";
    update(|st| {
        st.phase = "answer".into();
        st.display = spoken.into();
        st.spoken = spoken.into();
        st.transcript.clear();
        st.error = None;
    });
    let speak_enabled = cfg.speak_answers && super::voice_ready();
    if speak_enabled {
        speak(spoken, generation);
    }
    with(|s| {
        s.answer_done = true;
        if !speak_enabled || s.last_speak_id.is_none() {
            s.hide_at = Some(Instant::now() + Duration::from_secs(cfg.card_seconds as u64));
        }
    });
    if !speak_enabled {
        host::send_if_running(&Command::ListenCancel);
    }
    publish();
}

const COMPACT_PROMPT: &str = "Você resume conversas entre um usuário e o assistente de voz Pulse \
para continuar o diálogo depois. Escreva em português, em tópicos curtos, até 250 palavras: \
o que o usuário quer, fatos e decisões, preferências dele, ações já executadas (apps abertos, \
notas salvas, buscas) e pendências. Não invente nada nem inclua saudações.";

/// Resume as trocas antigas num texto curto e mantém as recentes na íntegra.
fn compact_conversation(key: &str, cfg: &AssistantConfig, question_id: i64) -> Result<(), String> {
    let (previous, old) = with(|s| {
        let (old, _) = context::split_for_compaction(&s.history);
        (s.summary.clone(), old.to_vec())
    });
    if old.is_empty() {
        return Err("nada para resumir".into());
    }
    let messages = vec![
        json!({"role": "system", "content": COMPACT_PROMPT}),
        json!({"role": "user", "content": context::compaction_input(previous.as_deref(), &old)}),
    ];
    let body = llm::build_body(&llm::ChatRequest {
        model: &cfg.model,
        messages: &messages,
        tools: &[],
        privacy: &cfg.privacy,
        stream: false,
        max_tokens: 700,
        plugins: None,
    });
    let t0 = Instant::now();
    let result = llm::complete(key, &body);
    let latency = t0.elapsed().as_millis() as i64;
    let (ok, usage, provider) = match &result {
        Ok(acc) => (true, acc.usage.clone(), acc.provider.clone()),
        Err(_) => (false, llm::Usage::default(), None),
    };
    let _ = usage_db::record(&usage_db::UsageRecord {
        ts_ms: usage_db::now_ms(),
        model: cfg.model.clone(),
        provider,
        kind: "compact".into(),
        prompt_tokens: usage.prompt_tokens,
        completion_tokens: usage.completion_tokens,
        cost_usd: usage.cost_usd,
        latency_ms: latency,
        ok,
        question_id,
        ..Default::default()
    });
    let summary = result?.content.trim().to_owned();
    if summary.is_empty() {
        return Err("o resumo veio vazio".into());
    }
    with(|s| {
        let drop = old.len().min(s.history.len());
        s.history.drain(..drop);
        s.summary = Some(summary);
        // A medição antiga não vale mais; volta a estimar até a próxima.
        s.context_measured = None;
    });
    Ok(())
}

/// Garante espaço para a próxima pergunta dentro do teto de contexto.
fn make_room(key: &str, cfg: &AssistantConfig, text: &str, question_id: i64) {
    let (used, turns) = with(|s| {
        expire_if_idle(s, cfg.conversation_idle_minutes);
        (context_usage(s).0, s.history.len())
    });
    match context::room_for(used, text, cfg.compact_context, turns) {
        Room::Fits => {}
        Room::Compact => {
            update(|st| st.chips.push("Resumindo a conversa".into()));
            match compact_conversation(key, cfg, question_id) {
                Ok(()) => update(|st| {
                    st.compacted = true;
                    st.thread.clear();
                    if let Some(c) = st.chips.last_mut() {
                        *c = "Conversa resumida".into();
                    }
                }),
                Err(e) => {
                    crate::debug::record_failure(
                        "assistant_context_compact",
                        0,
                        crate::debug::Failure::new("Resumo da conversa falhou").detail(e),
                    );
                    with(clear_conversation);
                    update(|st| {
                        st.thread.clear();
                        st.compacted = false;
                        if let Some(c) = st.chips.last_mut() {
                            *c = "Conversa nova: contexto cheio".into();
                        }
                    });
                }
            }
        }
        Room::StartNew => {
            with(clear_conversation);
            update(|st| {
                st.thread.clear();
                st.compacted = false;
                st.chips.push("Conversa nova: contexto cheio".into());
            });
        }
    }
}

fn cancelled(generation: u64) -> bool {
    GENERATION.load(Ordering::SeqCst) != generation
}

fn speak(text: &str, generation: u64) {
    if cancelled(generation) || text.trim().is_empty() {
        return;
    }
    let id = host::next_id();
    if host::send(&Command::Speak {
        id,
        text: text.to_owned(),
    })
    .is_ok()
    {
        with(|s| s.last_speak_id = Some(id));
    }
}

fn run_question(text: &str, generation: u64) -> Result<(), String> {
    let cfg = super::config::load();
    let key =
        super::openrouter_key().ok_or("Configure a chave do OpenRouter no Pulse Assistente.")?;
    let budget = usage_db::current_budget(cfg.daily_budget_usd, cfg.monthly_budget_usd)?;
    if budget.blocked {
        return Err(budget
            .message
            .unwrap_or_else(|| "Orçamento atingido.".into()));
    }
    let question_id = usage_db::new_question_id();
    make_room(&key, &cfg, text, question_id);
    if cancelled(generation) {
        return Ok(());
    }
    let vault_enabled = super::vault::status().exists;
    let speak_enabled = cfg.speak_answers && super::voice_ready();

    // Print só quando a própria fala pede para olhar a tela.
    let mut capture = None;
    if intent::wants_screen(text) {
        update(|st| st.chips.push("Capturando a tela".into()));
        match tools::screen::capture_foreground_monitor() {
            Ok(c) => {
                capture = Some(c);
                update(|st| {
                    st.screenshot = true;
                    if let Some(c) = st.chips.last_mut() {
                        *c = "📷 Tela enviada".into();
                    }
                });
            }
            Err(e) => {
                update(|st| {
                    if let Some(c) = st.chips.last_mut() {
                        *c = "Print indisponível".into();
                    }
                });
                crate::debug::record_failure(
                    "assistant_screen_capture",
                    0,
                    crate::debug::Failure::new("Captura de tela falhou").detail(e),
                );
            }
        }
    }
    let model = if capture.is_some() {
        cfg.vision_model_or_default().to_owned()
    } else {
        cfg.model.clone()
    };

    let mut messages: Vec<Value> = vec![json!({
        "role": "system",
        "content": system_prompt(&cfg, vault_enabled, capture.as_ref().map(|c| c.window_title.as_str())),
    })];
    if let Some(summary) = with(|s| s.summary.clone()) {
        messages.push(json!({
            "role": "system",
            "content": format!("Resumo da conversa até aqui (as trocas antigas foram resumidas para caber no limite):\n{summary}"),
        }));
    }
    for (q, a) in with(|s| s.history.clone()) {
        messages.push(json!({"role": "user", "content": q}));
        messages.push(json!({"role": "assistant", "content": a}));
    }
    messages.push(match &capture {
        Some(c) => json!({"role": "user", "content": [
            {"type": "text", "text": text},
            {"type": "image_url", "image_url": {"url": c.data_url}}
        ]}),
        None => json!({"role": "user", "content": text}),
    });
    let tool_defs = tools::definitions(vault_enabled, cfg.memory_enabled);
    let mut sentences = SentenceStream::default();
    let mut final_answer: Option<Answer> = None;
    let mut total_cost: Option<f64> = None;
    let mut note: Option<String> = None;
    let mut first_prompt_tokens: Option<i64> = None;
    let mut defer_disable_assistant = false;

    for round in 0..MAX_ROUNDS {
        if cancelled(generation) {
            return Ok(());
        }
        let last_round = round == MAX_ROUNDS - 1;
        // Na última rodada só a tool de resposta fica disponível.
        let round_tools: Vec<Value> = if last_round {
            tool_defs
                .iter()
                .filter(|t| t["function"]["name"] == tools::RESPOND)
                .cloned()
                .collect()
        } else {
            tool_defs.clone()
        };
        let body = llm::build_body(&llm::ChatRequest {
            model: &model,
            messages: &messages,
            tools: &round_tools,
            privacy: &cfg.privacy,
            stream: true,
            max_tokens: llm::MAX_TOKENS.max(if vault_enabled { 2_400 } else { 0 }),
            plugins: None,
        });
        let t0 = Instant::now();
        let mut last_display_len = 0usize;
        let acc = llm::stream_chat(&key, &body, |acc, ev| {
            if cancelled(generation) {
                return false;
            }
            if let llm::StreamEvent::ToolArgs { index, name } = ev {
                if name == tools::RESPOND {
                    let args = &acc.tool_calls[*index].arguments;
                    if speak_enabled {
                        if let Some(spoken) = answer::partial_json_string(args, "falado") {
                            for s in sentences.push(&spoken) {
                                speak(&s, generation);
                            }
                        }
                    }
                    if let Some(display) = answer::partial_json_string(args, "exibido") {
                        // Atualiza o cartão a cada ~40 caracteres novos.
                        if display.len() >= last_display_len + 40 {
                            last_display_len = display.len();
                            let (clamped, _) = answer::clamp_display(&display);
                            update(|st| {
                                st.phase = "answer".into();
                                st.display = clamped;
                            });
                        }
                    }
                }
            }
            true
        });
        let latency = t0.elapsed().as_millis() as i64;
        let acc = match acc {
            Ok(a) => a,
            Err(e) if e == "cancelado" => return Ok(()),
            Err(e) => {
                let _ = usage_db::record(&usage_db::UsageRecord {
                    ts_ms: usage_db::now_ms(),
                    model: model.clone(),
                    kind: if capture.is_some() { "vision" } else { "chat" }.into(),
                    latency_ms: latency,
                    ok: false,
                    question_id,
                    images: capture.is_some() as i64,
                    ..Default::default()
                });
                return Err(e);
            }
        };
        let used_tools: Vec<String> = acc.tool_calls.iter().map(|c| c.name.clone()).collect();
        let _ = usage_db::record(&usage_db::UsageRecord {
            ts_ms: usage_db::now_ms(),
            model: model.clone(),
            provider: acc.provider.clone(),
            kind: if capture.is_some() && round == 0 {
                "vision"
            } else {
                "chat"
            }
            .into(),
            prompt_tokens: acc.usage.prompt_tokens,
            completion_tokens: acc.usage.completion_tokens,
            images: (capture.is_some() && round == 0) as i64,
            web_results: 0,
            cost_usd: acc.usage.cost_usd,
            latency_ms: latency,
            tools: used_tools.join(","),
            ok: true,
            question_id,
        });
        if let Some(c) = acc.usage.cost_usd {
            *total_cost.get_or_insert(0.0) += c;
        }
        if round == 0 {
            first_prompt_tokens = acc.usage.prompt_tokens;
        }

        let respond = acc.tool_calls.iter().find(|c| c.name == tools::RESPOND);
        let others: Vec<&llm::ToolCall> = acc
            .tool_calls
            .iter()
            .filter(|c| c.name != tools::RESPOND)
            .collect();

        if let Some(call) = respond.filter(|_| others.is_empty()) {
            let args: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
            final_answer = Some(answer::finalize(
                args.get("falado").and_then(Value::as_str),
                args.get("exibido").and_then(Value::as_str),
            ));
            break;
        }
        if others.is_empty() {
            // Modelo respondeu em texto livre, sem a tool.
            final_answer = Some(answer::finalize(None, Some(&acc.content)));
            break;
        }

        messages.push(acc.assistant_message());
        for call in &acc.tool_calls {
            if cancelled(generation) {
                return Ok(());
            }
            let args: Value = serde_json::from_str(&call.arguments).unwrap_or(json!({}));
            let content = if call.name == tools::RESPOND {
                "Resposta registrada; finalize.".to_owned()
            } else {
                let chip = tools::pending_chip(&call.name, &args);
                update(|st| st.chips.push(chip));
                let t = Instant::now();
                let outcome = tools::run(&cfg, &key, &call.name, &args);
                update(|st| {
                    if let Some(c) = st.chips.last_mut() {
                        *c = outcome.chip.clone();
                    }
                });
                if call.name == tools::WEB_SEARCH {
                    let _ = usage_db::record(&usage_db::UsageRecord {
                        ts_ms: usage_db::now_ms(),
                        model: if cfg.web_search == "brave" && outcome.usage.is_none() {
                            "brave/search".into()
                        } else {
                            cfg.model.clone()
                        },
                        provider: outcome.provider.clone(),
                        kind: "web".into(),
                        prompt_tokens: outcome.usage.as_ref().and_then(|u| u.prompt_tokens),
                        completion_tokens: outcome.usage.as_ref().and_then(|u| u.completion_tokens),
                        web_results: outcome.web_results,
                        cost_usd: match &outcome.usage {
                            Some(u) => u.cost_usd,
                            // Brave: camada gratuita, custo zero real.
                            None if outcome.ok => Some(0.0),
                            None => None,
                        },
                        latency_ms: t.elapsed().as_millis() as i64,
                        tools: tools::WEB_SEARCH.into(),
                        ok: outcome.ok,
                        question_id,
                        ..Default::default()
                    });
                    if let Some(c) = outcome.usage.as_ref().and_then(|u| u.cost_usd) {
                        *total_cost.get_or_insert(0.0) += c;
                    }
                }
                if outcome.note.is_some() {
                    note = outcome.note.clone();
                }
                if outcome.defer_disable_assistant {
                    defer_disable_assistant = true;
                }
                outcome.content
            };
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call.id,
                "content": content,
            }));
        }
    }

    if cancelled(generation) {
        return Ok(());
    }
    let answer = final_answer.ok_or("O modelo não chegou a uma resposta.")?;
    if speak_enabled {
        if let Some(rest) = sentences.finish(&answer.spoken) {
            speak(&rest, generation);
        } else if !sentences.spoken_any() {
            speak(&answer.spoken, generation);
        }
    }
    let cfg_card = cfg.card_seconds as u64;
    let disable_without_voice = with(|s| {
        s.state.phase = "answer".into();
        s.state.display = answer.display.clone();
        s.state.full_display = answer.full.clone();
        s.log.push(LogEntry {
            at_ms: usage_db::now_ms(),
            question: text.to_owned(),
            answer: answer.full.clone(),
        });
        let overflow = s.log.len().saturating_sub(LOG_MAX);
        s.log.drain(..overflow);
        s.state.spoken = answer.spoken.clone();
        s.state.truncated = answer.truncated;
        s.state.note = note.clone();
        s.state.cost_usd = total_cost;
        s.answer_done = true;
        s.pending_question = None;
        s.history.push((text.to_owned(), answer.display.clone()));
        let excess = s.history.len().saturating_sub(HISTORY_TURNS);
        s.history.drain(..excess);
        // Medido: o que foi enviado na 1ª rodada + a resposta que entrou.
        s.context_measured = first_prompt_tokens
            .filter(|p| *p > 0)
            .map(|p| p as u64 + context::estimate_tokens(&answer.display) + 8);
        s.last_turn_at = Some(Instant::now());
        let (tokens, estimated) = context_usage(s);
        s.state.context_tokens = tokens;
        s.state.context_limit = context::CONTEXT_LIMIT;
        s.state.context_estimated = estimated;
        s.state.compacted = s.summary.is_some();
        // A troca atual já está no cartão; acima dela, só as anteriores.
        let previous = &s.history[..s.history.len().saturating_sub(1)];
        s.state.thread = visible_thread(previous);
        // Sem voz (ou nada a falar), o cartão some pelo tempo configurado.
        let mut disable_without_voice = false;
        if !speak_enabled || s.last_speak_id.is_none() {
            s.hide_at = Some(Instant::now() + Duration::from_secs(cfg_card + 4));
            disable_without_voice = defer_disable_assistant;
        } else {
            s.defer_disable_assistant = defer_disable_assistant;
        }
        s.last_activity = Instant::now();
        disable_without_voice
    });
    // Sem voz não há `Speak` para fechar a janela de complemento.
    if !speak_enabled {
        host::send_if_running(&Command::ListenCancel);
    }
    publish();
    if disable_without_voice {
        trigger_deferred_disable_assistant(Duration::from_secs(3));
    }
    Ok(())
}

/// O cartão pede o próprio tamanho (px lógicos) conforme o conteúdo.
pub fn resize_overlay(width: f64, height: f64) {
    let dictation_visible =
        super::dictation::is_active() || super::dictation::current_state().phase != "idle";
    // Cartões da reunião (menu de encerrar, resultado, convite) medem a altura
    // no frontend: com o assistente ocioso o pedido era descartado e a janela
    // ficava no tamanho da pílula, cortando o cartão.
    let meeting = super::meeting::status();
    let meeting_visible = meeting.phase != "idle" || meeting.invite_visible;
    let (voice_only, phase) = with(|s| (s.state.voice_only, s.state.phase.clone()));
    if !dictation_visible && !meeting_visible && (voice_only || phase == "idle") {
        return;
    }
    if !dictation_visible && !meeting_visible {
        with(|s| s.show_pending = None);
    }
    if let Some(app) = app() {
        overlay::show(app, width, height);
    }
}

/// Fecha o cartão pelo botão.
pub fn dismiss() {
    cancel_calibration();
    interrupt();
    host::send_if_running(&Command::ListenCancel);
    with(|s| s.pending_question = None);
    reset_state("idle");
    publish();
}

/// Histórico completo desta execução, do mais antigo para o mais novo.
pub fn history() -> Vec<LogEntry> {
    with(|s| s.log.clone())
}

/// Apaga o histórico da sessão (a conversa em andamento não muda).
pub fn clear_history() {
    with(|s| s.log.clear());
}

pub fn current_state() -> OverlayState {
    with(|s| s.state.clone())
}

/// Resultado de uma gravação do treino do nome.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeTake {
    /// O que o modelo transcreveu (só exibido na tela, nunca em log).
    pub text: String,
    /// Apelido que essa gravação ensina (letras normalizadas), se houver.
    pub alias: Option<String>,
    /// O nome já seria reconhecido sem o apelido novo.
    pub recognized: bool,
    /// Id da impressão acústica salva (comparação da voz no futuro).
    pub sample_id: Option<String>,
}

/// Grava uma fala curta com o nome e devolve a transcrição e a impressão
/// acústica. O áudio em si nunca é gravado: só os vetores da amostra, que
/// ficam neste computador e existem para reconhecer o nome mesmo quando o
/// reconhecimento de fala escreve outra palavra.
pub fn calibrate_wake_take() -> Result<WakeTake, String> {
    if !super::listening_ready() {
        return Err("Baixe o pacote de voz antes de treinar o nome.".into());
    }
    if with(|s| s.state.phase != "idle") {
        return Err("Espere o assistente terminar para treinar o nome.".into());
    }
    if calibrating() {
        return Err("Já existe uma gravação em andamento.".into());
    }
    let cfg = super::config::load();
    // Dizer "Pulse" no treino não pode acionar a escuta contínua e roubar a
    // gravação. Pausa a palavra de ativação (mesmo que o processo de voz
    // esteja com estado antigo) e só a devolve no fim.
    let pause_wake = cfg.wake_word && super::listening_ready();
    let _ = stop_and_wait(
        Command::SetWakeListening { enabled: false },
        Duration::from_millis(600),
    );
    let wake_guard = WakeGuard {
        was_enabled: pause_wake,
    };
    let (tx, rx) = mpsc::channel::<CalibrationTake>();
    let cancelled = Arc::new(AtomicBool::new(false));
    *CALIBRATION.lock().unwrap_or_else(|e| e.into_inner()) = Some(Calibration {
        tx,
        cancelled: cancelled.clone(),
    });
    let started = host::send(&Command::ListenStart {
        wait_seconds: 5.0,
        max_seconds: 4.0,
        continue_seconds: 0.0,
        collect_voice: true,
        manual_stop: false,
        save_audio: None,
    });
    let result = started.and_then(|()| {
        let deadline = Instant::now() + Duration::from_secs(12);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("Não ouvi nada. Fale mais perto do microfone.".to_owned());
        }
        match rx.recv_timeout(remaining) {
            Ok(take) if !take.text.trim().is_empty() => Ok(take),
            Ok(_) => Err("Não ouvi nada. Fale mais perto do microfone.".to_owned()),
            Err(RecvTimeoutError::Timeout) => {
                Err("Não ouvi nada. Fale mais perto do microfone.".to_owned())
            }
            Err(RecvTimeoutError::Disconnected) => Err("A gravação foi cancelada.".to_owned()),
        }
    });
    // Para o microfone e espera o cancelamento ANTES de liberar a calibração:
    // uma transcrição atrasada não pode virar pergunta.
    let _ = stop_and_wait(Command::ListenCancel, Duration::from_millis(600));
    *CALIBRATION.lock().unwrap_or_else(|e| e.into_inner()) = None;
    drop(wake_guard);
    if cancelled.load(Ordering::SeqCst) {
        return Err("Gravação cancelada.".into());
    }
    let take = result?;
    let text = take.text.trim().to_owned();
    let cfg = super::config::load();
    // Guarda a impressão acústica da gravação (nunca o áudio). O id fica na
    // amostra da interface para poder apagá-la depois.
    let sample_id = take.voice.and_then(|voice| {
        let id = format!(
            "w{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            host::next_id()
        );
        host::voiceprint::save_one(&host::wake_templates_path(), &id, &voice)
            .ok()
            .map(|()| id)
    });
    if sample_id.is_some() {
        host::send_if_running(&Command::SetWakeTemplates {
            path: Some(host::wake_templates_path().to_string_lossy().into_owned()),
        });
    }
    Ok(WakeTake {
        recognized: intent::strip_wake_with(&text, &cfg.wake_name, &cfg.wake_aliases()).is_some(),
        alias: intent::alias_from_take_for(&text, &cfg.wake_name),
        text,
        sample_id,
    })
}

/// Pergunta digitada no hub (teste sem microfone).
pub fn ask_text(text: String) {
    reset_state("thinking");
    spawn_question(text);
}

#[cfg(test)]
mod tests {
    #[test]
    fn ocioso_so_descarrega_o_voz_fora_do_ditado() {
        use super::should_unload_voice;
        use std::time::Duration;
        let longe = Duration::from_secs(120);
        assert!(should_unload_voice(false, "idle", longe, false));
        // Controle negativo: cada condição sozinha segura o descarregamento.
        assert!(!should_unload_voice(true, "idle", longe, false));
        assert!(!should_unload_voice(false, "answer", longe, false));
        assert!(!should_unload_voice(
            false,
            "idle",
            Duration::from_secs(89),
            false
        ));
        assert!(!should_unload_voice(false, "idle", longe, true));
    }

    #[test]
    fn ditado_marca_os_modelos_como_carregados() {
        use super::{note_host_activity, with};
        use std::time::Duration;
        with(|s| {
            s.unloaded = true;
            s.last_activity = std::time::Instant::now() - Duration::from_secs(600);
        });
        note_host_activity();
        let (unloaded, ocioso) = with(|s| (s.unloaded, s.last_activity.elapsed()));
        assert!(!unloaded);
        assert!(ocioso < Duration::from_secs(1));
    }

    #[test]
    fn interrupted_question_is_merged_with_the_complement() {
        use super::merge_interrupted;
        assert_eq!(
            merge_interrupted(Some("qual a previsão".into()), "para amanhã cedo"),
            "qual a previsão para amanhã cedo"
        );
        assert_eq!(merge_interrupted(None, "abre o Spotify"), "abre o Spotify");
        assert_eq!(merge_interrupted(Some("abre".into()), "  "), "abre");
    }
}
