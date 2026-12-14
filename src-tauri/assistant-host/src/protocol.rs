//! Protocolo JSON-lines entre o Pulse e o processo de voz `pulse-assistant-host`.
//!
//! Compartilhado pelos dois crates via `#[path]`: o Pulse envia `Command` pela
//! entrada padrão do processo filho e lê `Event` da saída padrão, uma mensagem
//! por linha. Nada aqui depende de sherpa-onnx, cpal ou Tauri.

use serde::{Deserialize, Serialize};

use super::voiceprint::VoicePrint;

/// Caminhos dos modelos já baixados e verificados pelo Pulse.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelPaths {
    /// `silero_vad.onnx`.
    pub vad: Option<String>,
    /// Pasta do Parakeet-TDT (encoder/decoder/joiner/tokens).
    pub asr_dir: Option<String>,
    /// Pasta da voz: Piper (VITS), Kokoro ou Supertonic — o tipo é
    /// reconhecido pelos arquivos da pasta.
    pub tts_dir: Option<String>,
    /// Pasta do modelo de embeddings Model2Vec.
    pub embed_dir: Option<String>,
}

fn default_sid() -> i32 {
    -1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum Command {
    /// Atualiza os caminhos dos modelos (carregados sob demanda).
    Configure {
        models: ModelPaths,
        /// Velocidade da fala (0.6..=1.6).
        speech_rate: f32,
        /// Threads de inferência (1..=8).
        threads: i32,
        /// Locutor dentro do modelo de voz (-1 = padrão do modelo).
        #[serde(default = "default_sid")]
        voice_sid: i32,
        /// Idioma fixo da fala ("pt", "en"…; vazio = detectar). Só modelos
        /// que aceitam idioma (Whisper) usam; o Parakeet detecta sozinho.
        #[serde(default)]
        language: String,
        /// Arquivo com as impressões acústicas do nome treinado.
        #[serde(default)]
        wake_templates: Option<String>,
    },
    /// Começa a ouvir um pedido; o VAD encerra no silêncio.
    ListenStart {
        /// Tempo máximo esperando a fala começar.
        wait_seconds: f32,
        /// Duração máxima da fala.
        max_seconds: f32,
        /// Depois do pedido, continua ouvindo por até N segundos: se o
        /// usuário seguir falando, a fala vira `More` (complemento). 0 = não.
        #[serde(default)]
        continue_seconds: f32,
        /// Treino do nome: devolve também a impressão acústica da fala.
        #[serde(default)]
        collect_voice: bool,
        /// Ditado manual: não encerra automaticamente no silêncio (VAD);
        /// grava continuamente até receber `ListenFlush` ou `ListenCancel`.
        #[serde(default)]
        manual_stop: bool,
        /// Ditado manual: grava o áudio transcrito em `ListenFlush` neste
        /// arquivo (PCM f32 little-endian, 16 kHz), para o aprendizado de
        /// palavras retranscrevê-lo depois com um modelo mais preciso.
        #[serde(default)]
        save_audio: Option<String>,
    },
    /// Cancela a escuta em andamento sem transcrever.
    ListenCancel,
    /// Encerra a escuta em andamento e transcreve imediatamente o áudio acumulado (ditado).
    ListenFlush,
    /// Transcreve um arquivo PCM f32 little-endian arbitrário sem interferir na captura ao vivo.
    TranscribePcm {
        id: u64,
        sample_rate: u32,
        path: String,
        /// Transcreve com outro modelo (pasta do modelo de referência do
        /// aprendizado de palavras), carregado à parte, sem trocar o modelo
        /// do ditado. `None` usa o modelo configurado.
        #[serde(default)]
        asr_dir: Option<String>,
    },
    /// Libera da memória o modelo de referência carregado por `TranscribePcm`.
    ReleaseReferenceAsr,
    /// Escuta contínua da palavra de ativação (cada fala vira `Heard`).
    SetWakeListening { enabled: bool },
    /// Arquivo com as impressões acústicas do treino (`None` = sem treino).
    SetWakeTemplates { path: Option<String> },
    /// Enfileira uma frase para a síntese de voz.
    Speak { id: u64, text: String },
    /// Interrompe a fala e descarta a fila.
    StopSpeaking,
    /// Calcula embeddings dos textos.
    Embed { id: u64, texts: Vec<String> },
    /// Carrega o modelo de reconhecimento de fala na memória sem esperar fala.
    PreloadAsr,
    /// Libera os modelos da memória (o processo continua vivo).
    Unload,
    /// Encerra o processo.
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "ev", rename_all = "camelCase")]
pub enum Event {
    Ready {
        version: String,
    },
    /// Microfone aberto e ouvindo o pedido.
    Listening,
    /// O cancelamento foi recebido pelo processo de voz. Nenhuma transcrição
    /// da escuta anterior pode chegar depois deste evento.
    ListenStopped,
    /// Nível de entrada (0..1), no máximo ~10 por segundo, para animar o orbe.
    Level {
        rms: f32,
    },
    /// Transcrição parcial enquanto o usuário ainda fala (ao vivo).
    Partial {
        text: String,
    },
    /// Fala detectada e encerrada; transcrição em andamento.
    Transcribing,
    /// Resultado da escuta de um pedido (vazio = ninguém falou).
    Transcript {
        text: String,
        audio_ms: u64,
        stt_ms: u64,
        /// Impressão acústica da fala (só no treino do nome).
        #[serde(default)]
        voice: Option<VoicePrint>,
    },
    /// Complemento falado logo depois do pedido (o usuário fez uma pausa e
    /// continuou): o Pulse interrompe a resposta e une as duas falas.
    More {
        text: String,
    },
    /// Fala captada durante a escuta da palavra de ativação.
    Heard {
        text: String,
    },
    /// O segmento combina com as gravações do treino (mesma pessoa dizendo o
    /// nome), mesmo que o reconhecimento tenha escrito outra palavra.
    Wake {
        score: f32,
    },
    /// Começou a tocar a frase `id`.
    SpeakStarted {
        id: u64,
    },
    /// Terminou de tocar a frase `id` (ou ela foi descartada).
    SpeakDone {
        id: u64,
        interrupted: bool,
    },
    Embedded {
        id: u64,
        vectors: Vec<Vec<f32>>,
        dim: usize,
    },
    /// Resultado de `Command::TranscribePcm`.
    Transcribed {
        id: u64,
        text: String,
        stt_ms: u64,
    },
    /// Estado do modelo de reconhecimento de fala na memória do processo de voz.
    /// `state`: `"unloaded"` | `"loading"` | `"ready"` | `"error"`.
    AsrState {
        state: String,
        #[serde(default)]
        error: Option<String>,
    },
    /// Modelos liberados da memória.
    Unloaded,
    Error {
        stage: String,
        message: String,
        id: Option<u64>,
    },
}

/// Serializa uma mensagem numa linha (sem `\n` interno).
pub fn to_line<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_roundtrip_uses_tag_cmd() {
        let cmd = Command::Speak {
            id: 7,
            text: "Olá".into(),
        };
        let line = to_line(&cmd);
        assert!(line.contains("\"cmd\":\"speak\""));
        assert_eq!(serde_json::from_str::<Command>(&line).unwrap(), cmd);
    }

    #[test]
    fn listen_start_accepts_old_payload_without_continue() {
        let cmd: Command =
            serde_json::from_str(r#"{"cmd":"listenStart","wait_seconds":8,"max_seconds":20}"#)
                .unwrap();
        assert_eq!(
            cmd,
            Command::ListenStart {
                wait_seconds: 8.0,
                max_seconds: 20.0,
                continue_seconds: 0.0,
                collect_voice: false,
                manual_stop: false,
                save_audio: None,
            }
        );
    }

    #[test]
    fn transcribe_pcm_accepts_old_payload_without_reference() {
        let cmd: Command = serde_json::from_str(
            r#"{"cmd":"transcribePcm","id":3,"sample_rate":16000,"path":"/tmp/a.pcm"}"#,
        )
        .unwrap();
        assert_eq!(
            cmd,
            Command::TranscribePcm {
                id: 3,
                sample_rate: 16000,
                path: "/tmp/a.pcm".into(),
                asr_dir: None,
            }
        );
        let release = to_line(&Command::ReleaseReferenceAsr);
        assert!(release.contains("\"cmd\":\"releaseReferenceAsr\""));
    }

    #[test]
    fn event_roundtrip_uses_tag_ev() {
        let ev = Event::Transcript {
            text: "abre o spotify".into(),
            audio_ms: 1200,
            stt_ms: 180,
            voice: None,
        };
        let line = to_line(&ev);
        assert!(line.contains("\"ev\":\"transcript\""));
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), ev);
    }

    #[test]
    fn asr_state_and_preload_roundtrip() {
        let cmd = Command::PreloadAsr;
        let cmd_line = to_line(&cmd);
        assert!(cmd_line.contains("\"cmd\":\"preloadAsr\""));
        assert_eq!(serde_json::from_str::<Command>(&cmd_line).unwrap(), cmd);

        let ev = Event::AsrState {
            state: "loading".into(),
            error: None,
        };
        let ev_line = to_line(&ev);
        assert!(ev_line.contains("\"ev\":\"asrState\""));
        assert_eq!(serde_json::from_str::<Event>(&ev_line).unwrap(), ev);
    }
}
