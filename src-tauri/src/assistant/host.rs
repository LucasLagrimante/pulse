//! Lado do Pulse do processo de voz `pulse-assistant-host`.
//!
//! O processo é iniciado quando o assistente é ativado e fala JSON-lines pela
//! entrada/saída padrão. Ele sai sozinho quando o Pulse fecha (EOF na entrada).
//! Por ficar em processo separado, os modelos ONNX (centenas de MB) não pesam
//! no Pulse e uma falha neles não derruba o app.

#[path = "../../assistant-host/src/protocol.rs"]
pub mod protocol;
#[path = "../../assistant-host/src/voiceprint.rs"]
pub mod voiceprint;

use protocol::{to_line, Command, Event};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const HOST_EXE: &str = if cfg!(windows) {
    "pulse-assistant-host.exe"
} else {
    "pulse-assistant-host"
};

type Listener = Arc<dyn Fn(Event) + Send + Sync>;
type EmbedReply = mpsc::Sender<Result<Vec<Vec<f32>>, String>>;
type TranscribeReply = mpsc::Sender<Result<(String, u64), String>>;

struct Running {
    child: Child,
    stdin: ChildStdin,
}

struct HostState {
    running: Option<Running>,
    listener: Option<Listener>,
    exe: Option<PathBuf>,
    restarts: Vec<Instant>,
    last_error: Option<String>,
}

static STATE: Mutex<HostState> = Mutex::new(HostState {
    running: None,
    listener: None,
    exe: None,
    restarts: Vec::new(),
    last_error: None,
});
static PENDING_EMBEDS: OnceLock<Mutex<HashMap<u64, EmbedReply>>> = OnceLock::new();
static PENDING_TRANSCRIPTIONS: OnceLock<Mutex<HashMap<u64, TranscribeReply>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn pending() -> &'static Mutex<HashMap<u64, EmbedReply>> {
    PENDING_EMBEDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending_transcriptions() -> &'static Mutex<HashMap<u64, TranscribeReply>> {
    PENDING_TRANSCRIPTIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Procura o executável: recursos do instalador, ao lado do Pulse ou
/// `PULSE_ASSISTANT_HOST` (desenvolvimento).
pub fn locate(resource_dir: Option<PathBuf>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("PULSE_ASSISTANT_HOST") {
        candidates.push(PathBuf::from(p));
    }
    if let Some(dir) = resource_dir {
        candidates.push(dir.join("resources").join("assistant").join(HOST_EXE));
        candidates.push(dir.join("assistant").join(HOST_EXE));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("resources").join("assistant").join(HOST_EXE));
            candidates.push(dir.join("assistant").join(HOST_EXE));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn configure(exe: Option<PathBuf>, listener: Listener) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.exe = exe;
    st.listener = Some(listener);
}

pub fn is_available() -> bool {
    STATE.lock().map(|s| s.exe.is_some()).unwrap_or(false)
}

pub fn is_running() -> bool {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    alive(&mut st)
}

pub fn last_error() -> Option<String> {
    STATE.lock().ok().and_then(|s| s.last_error.clone())
}

fn alive(st: &mut HostState) -> bool {
    match st.running.as_mut() {
        Some(r) => match r.child.try_wait() {
            Ok(None) => true,
            _ => {
                st.running = None;
                false
            }
        },
        None => false,
    }
}

fn spawn_locked(st: &mut HostState) -> Result<(), String> {
    let exe = st
        .exe
        .clone()
        .ok_or("Componente de voz do assistente não encontrado nesta instalação.")?;
    // Até 3 reinícios a cada 5 minutos: evita laço de falha.
    st.restarts
        .retain(|t| t.elapsed() < Duration::from_secs(300));
    if st.restarts.len() >= 3 {
        return Err("O processo de voz falhou repetidamente; reative o assistente.".into());
    }
    st.restarts.push(Instant::now());

    let mut cmd = std::process::Command::new(&exe);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        // As DLLs do sherpa-onnx ficam ao lado do executável.
        cmd.current_dir(dir);
        // Linux: as `.so` (sherpa-onnx, onnxruntime) também ficam ao lado. O
        // binário já traz `rpath=$ORIGIN` (assistant-host/build.rs); isto
        // cobre um host compilado sem ele (desenvolvimento).
        #[cfg(target_os = "linux")]
        {
            let mut paths = vec![dir.to_path_buf()];
            if let Some(existing) = std::env::var_os("LD_LIBRARY_PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("LD_LIBRARY_PATH", joined);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Não foi possível iniciar o processo de voz: {e}"))?;
    let stdin = child.stdin.take().ok_or("stdin indisponível")?;
    let stdout = child.stdout.take().ok_or("stdout indisponível")?;
    let listener = st.listener.clone();
    std::thread::Builder::new()
        .name("pulse-assistant-host-reader".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(event) = serde_json::from_str::<Event>(&line) else {
                    continue;
                };
                match &event {
                    Event::Embedded { id, vectors, .. } => {
                        if let Some(tx) = pending().lock().ok().and_then(|mut p| p.remove(id)) {
                            let _ = tx.send(Ok(vectors.clone()));
                        }
                        continue;
                    }
                    Event::Error {
                        stage,
                        message,
                        id: Some(id),
                    } if stage == "embed" => {
                        if let Some(tx) = pending().lock().ok().and_then(|mut p| p.remove(id)) {
                            let _ = tx.send(Err(message.clone()));
                        }
                        continue;
                    }
                    Event::Transcribed { id, text, stt_ms } => {
                        if let Some(tx) = pending_transcriptions()
                            .lock()
                            .ok()
                            .and_then(|mut p| p.remove(id))
                        {
                            let _ = tx.send(Ok((text.clone(), *stt_ms)));
                        }
                        continue;
                    }
                    Event::Error {
                        stage,
                        message,
                        id: Some(id),
                    } if stage == "transcribe" => {
                        if let Some(tx) = pending_transcriptions()
                            .lock()
                            .ok()
                            .and_then(|mut p| p.remove(id))
                        {
                            let _ = tx.send(Err(message.clone()));
                        }
                        continue;
                    }
                    _ => {}
                }
                if let Some(l) = listener.as_ref() {
                    l(event);
                }
            }
            // Processo saiu: libera quem espera embeddings/transcrições e avisa que o modelo foi descarregado.
            if let Ok(mut p) = pending().lock() {
                for (_, tx) in p.drain() {
                    let _ = tx.send(Err("O processo de voz encerrou.".into()));
                }
            }
            if let Ok(mut p) = pending_transcriptions().lock() {
                for (_, tx) in p.drain() {
                    let _ = tx.send(Err("O processo de voz encerrou.".into()));
                }
            }
            if let Some(l) = listener.as_ref() {
                l(Event::AsrState {
                    state: "unloaded".into(),
                    error: None,
                });
            }
        })
        .map_err(|e| e.to_string())?;
    st.running = Some(Running { child, stdin });
    st.last_error = None;
    Ok(())
}

/// Garante o processo vivo e envia o comando.
pub fn wake_templates_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("assistant-wake-voice.bin")
}

pub fn send(cmd: &Command) -> Result<(), String> {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !alive(&mut st) {
        if let Err(e) = spawn_locked(&mut st) {
            st.last_error = Some(e.clone());
            return Err(e);
        }
        // Reaplica a configuração atual num processo novo.
        let configure = super::host_configure_command();
        if let Some(r) = st.running.as_mut() {
            let _ = writeln!(r.stdin, "{}", to_line(&configure));
        }
    }
    let line = to_line(cmd);
    let r = st.running.as_mut().ok_or("processo de voz indisponível")?;
    writeln!(r.stdin, "{line}")
        .and_then(|_| r.stdin.flush())
        .map_err(|_| {
            st.running = None;
            "O processo de voz não respondeu.".to_owned()
        })
}

/// Envia só se o processo já estiver vivo (não inicia por causa disso).
pub fn send_if_running(cmd: &Command) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if alive(&mut st) {
        if let Some(r) = st.running.as_mut() {
            let _ = writeln!(r.stdin, "{}", to_line(cmd));
            let _ = r.stdin.flush();
        }
    }
}

/// Embeddings via processo de voz (bloqueante, até 60 s).
pub fn embed(texts: Vec<String>) -> Result<Vec<Vec<f32>>, String> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let id = next_id();
    let (tx, rx) = mpsc::channel();
    pending()
        .lock()
        .map_err(|_| "fila de embeddings indisponível")?
        .insert(id, tx);
    if let Err(e) = send(&Command::Embed { id, texts }) {
        let _ = pending().lock().map(|mut p| p.remove(&id));
        return Err(e);
    }
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(r) => r,
        Err(_) => {
            let _ = pending().lock().map(|mut p| p.remove(&id));
            Err("Os embeddings demoraram demais.".into())
        }
    }
}

/// Transcreve um arquivo WAV/PCM já gravado, com o modelo da pasta
/// `asr_dir` carregado à parte (`None` = modelo configurado). Bloqueante; o
/// prazo escala com o tamanho do áudio (mínimo 180 s, teto 1800 s).
pub fn transcribe_pcm_file(
    path: &std::path::Path,
    asr_dir: Option<String>,
) -> Result<String, String> {
    let est_audio_secs = std::fs::metadata(path)
        .map(|m| m.len() / 32_000)
        .unwrap_or(0);
    let timeout = Duration::from_secs(180u64.saturating_add(est_audio_secs).min(1800));
    let id = next_id();
    let (tx, rx) = mpsc::channel();
    pending_transcriptions()
        .lock()
        .map_err(|_| "fila de transcrição indisponível")?
        .insert(id, tx);
    if let Err(e) = send(&Command::TranscribePcm {
        id,
        sample_rate: 16_000,
        path: path.to_string_lossy().into_owned(),
        asr_dir,
    }) {
        let _ = pending_transcriptions().lock().map(|mut p| p.remove(&id));
        return Err(e);
    }
    match rx.recv_timeout(timeout) {
        Ok(r) => r.map(|(text, _)| text),
        Err(_) => {
            let _ = pending_transcriptions().lock().map(|mut p| p.remove(&id));
            Err("A retranscrição demorou demais.".into())
        }
    }
}

/// Libera o modelo de referência do processo de voz, se ele estiver vivo.
pub fn release_reference_asr() {
    send_if_running(&Command::ReleaseReferenceAsr);
}

/// Transcreve um buffer PCM `f32` via processo de voz (bloqueante, até 90 s).
pub fn transcribe_pcm(sample_rate: u32, samples: &[f32]) -> Result<(String, u64), String> {
    if samples.is_empty() {
        return Ok((String::new(), 0));
    }
    let id = next_id();
    let dir = crate::storage::paths::pulse_local_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("tmp-stt-{id}.pcm"));
    {
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for &s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(&path, &bytes).map_err(|e| format!("Falha ao gravar buffer PCM: {e}"))?;
    }
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(path.clone());

    let (tx, rx) = mpsc::channel();
    pending_transcriptions()
        .lock()
        .map_err(|_| "fila de transcrição indisponível")?
        .insert(id, tx);
    if let Err(e) = send(&Command::TranscribePcm {
        id,
        sample_rate,
        path: path.to_string_lossy().into_owned(),
        asr_dir: None,
    }) {
        let _ = pending_transcriptions().lock().map(|mut p| p.remove(&id));
        return Err(e);
    }
    match rx.recv_timeout(Duration::from_secs(90)) {
        Ok(r) => r,
        Err(_) => {
            let _ = pending_transcriptions().lock().map(|mut p| p.remove(&id));
            Err("A transcrição demorou demais.".into())
        }
    }
}

/// Encerra o processo de voz.
pub fn stop() {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut r) = st.running.take() {
        let _ = writeln!(r.stdin, "{}", to_line(&Command::Shutdown));
        let _ = r.stdin.flush();
        drop(r.stdin);
        // Dá um instante para sair limpo; senão encerra.
        for _ in 0..20 {
            if matches!(r.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = r.child.kill();
        let _ = r.child.wait();
    }
    st.restarts.clear();
}
