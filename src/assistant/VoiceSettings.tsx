import { History } from "lucide-react";
import { SettingsSummary } from "./AssistantUi";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { ContextMeter } from "./AssistantOverlay";
import { MiniMarkdown } from "./MiniMarkdown";
import {
  ASSISTANT_CALIBRATION_EVENT,
  assistantApi,
  type HistoryEntry,
  errorText,
  formatBytes,
  type AssistantConfig,
  type AssistantStatus,
  type DownloadProgress,
  type LocalModelStatus,
  type OverlayState,
  type WakeTake,
} from "./assistantApi";

/** Locutores dentro de cada modelo de voz (índice `sid` do sherpa-onnx). */
export const VOICE_SPEAKERS: Record<string, { sid: number; label: string }[]> = {
  "supertonic-3": [
    { sid: 0, label: "Feminina 1" },
    { sid: 1, label: "Feminina 2" },
    { sid: 2, label: "Feminina 3" },
    { sid: 3, label: "Feminina 4" },
    { sid: 4, label: "Feminina 5" },
    { sid: 5, label: "Masculina 1" },
    { sid: 6, label: "Masculina 2" },
    { sid: 7, label: "Masculina 3" },
    { sid: 8, label: "Masculina 4" },
    { sid: 9, label: "Masculina 5" },
  ],
  "kokoro-int8": [
    { sid: 42, label: "Dora (feminina)" },
    { sid: 43, label: "Alex (masculina)" },
    { sid: 44, label: "Santa (masculina)" },
  ],
};

/**
 * Reconhecimento sugerido: sempre o Ultra int8 (~650 MB), leve para qualquer
 * máquina. A precisão total (~2,4 GB, ~3 GB de RAM) fica como escolha manual
 * do usuário, nunca como recomendado.
 */
export function suggestedStt(_cores?: number | null, _memoryGb?: number | null): string {
  return "parakeet-ultra-int8";
}

/** Idiomas para forçar a transcrição (só modelos Whisper aceitam). */
export const SPEECH_LANGUAGES = [
  { code: "pt", label: "Português" },
  { code: "en", label: "Inglês" },
  { code: "es", label: "Espanhol" },
  { code: "fr", label: "Francês" },
  { code: "de", label: "Alemão" },
  { code: "it", label: "Italiano" },
  { code: "", label: "Detectar sozinho" },
];

/** Modelo de reconhecimento que aceita idioma fixo. */
export function sttForcesLanguage(id: string | undefined): boolean {
  return id != null && id.startsWith("whisper");
}

/** Gravações do treino do nome. */
export const WAKE_TAKES = 5;

type ModelProps = {
  downloads: Record<string, DownloadProgress>;
  busyId: string | null;
  onAction: (id: string, remove: boolean) => void;
};

function ModelChoice({
  model,
  selected,
  suggested,
  busy,
  onSelect,
  downloads,
  busyId,
  onAction,
  children,
}: ModelProps & {
  model: LocalModelStatus;
  selected: boolean;
  suggested: boolean;
  busy: boolean;
  onSelect: () => void;
  children?: React.ReactNode;
}) {
  const progress = downloads[model.id];
  const active = progress != null || busyId === model.id;
  const pct = progress && progress.total > 0 ? Math.round((progress.downloaded / progress.total) * 100) : null;
  return (
    <li className={`assistant-choice${selected ? " is-selected" : ""}`}>
      <label className="assistant-choice-main">
        <input
          type="radio"
          name={`assistant-${model.kind}`}
          checked={selected}
          disabled={busy || !model.installed}
          onChange={onSelect}
        />
        <span>
          <strong>
            {model.label}
            {suggested && <em className="assistant-choice-tag">Sugerido para este PC</em>}
          </strong>
          <small>{model.description}</small>
        </span>
      </label>
      {children}
      <div className="assistant-model-actions">
        <small>{active && pct != null ? `${pct}%` : formatBytes(model.bytes)}</small>
        {model.installed ? (
          !selected && (
            <button type="button" className="beta-btn-small" disabled={active} onClick={() => onAction(model.id, true)}>
              Remover
            </button>
          )
        ) : (
          <button type="button" className="beta-btn-small" disabled={active} onClick={() => onAction(model.id, false)}>
            {active ? "Baixando…" : "Baixar"}
          </button>
        )}
      </div>
    </li>
  );
}

/** Escolha do reconhecimento de voz (fala → texto) e da voz que responde. */
export function VoiceModelChoices({
  status,
  busy,
  onSave,
  onTestVoice,
  ...modelProps
}: ModelProps & {
  status: AssistantStatus;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
  onTestVoice: () => void;
}) {
  const { config } = status;
  const stts = status.models.filter(m => m.kind === "stt");
  const voices = status.models.filter(m => m.kind === "tts");
  const activeStt = stts.find(m => m.id === config.sttModel && m.installed) ?? stts.find(m => m.installed);
  const activeVoice = voices.find(m => m.id === config.voice && m.installed) ?? voices.find(m => m.installed);
  const cores = typeof navigator !== "undefined" ? navigator.hardwareConcurrency : null;
  const suggestion = suggestedStt(cores);

  return (
    <div className="assistant-voice-choices">
      <h4 className="assistant-label">RECONHECIMENTO DE VOZ</h4>
      <p className="assistant-muted">
        Roda no processador. O de precisão total erra menos com nomes e frases curtas, mas usa ~3 GB de memória
        enquanto carregado (descarrega após 5 min parado).
      </p>
      <label className="assistant-field">
        <span>Idioma da fala</span>
        <select
          value={config.speechLanguage}
          disabled={busy}
          onChange={e => onSave({ speechLanguage: e.target.value })}
        >
          {SPEECH_LANGUAGES.map(l => (
            <option key={l.code} value={l.code}>
              {l.label}
            </option>
          ))}
        </select>
        <small className="assistant-muted">
          {sttForcesLanguage(activeStt?.id)
            ? "Forçado na transcrição: o Whisper não tenta adivinhar o idioma."
            : "O Parakeet detecta o idioma sozinho e às vezes troca palavras curtas por inglês. Para forçar, use o Whisper Turbo."}
        </small>
      </label>
      <ul className="assistant-choice-list">
        {stts.map(m => (
          <ModelChoice
            key={m.id}
            model={m}
            selected={activeStt?.id === m.id}
            suggested={m.id === suggestion}
            busy={busy}
            onSelect={() => onSave({ sttModel: m.id })}
            {...modelProps}
          />
        ))}
      </ul>

      <h4 className="assistant-label">VOZ QUE RESPONDE</h4>
      <ul className="assistant-choice-list">
        {voices.map(m => {
          const speakers = VOICE_SPEAKERS[m.id];
          const selected = activeVoice?.id === m.id;
          return (
            <ModelChoice
              key={m.id}
              model={m}
              selected={selected}
              suggested={m.id === "supertonic-3"}
              busy={busy}
              onSelect={() => onSave({ voice: m.id, voiceSid: speakers?.[0]?.sid ?? -1 })}
              {...modelProps}
            >
              {selected && speakers && (
                <select
                  aria-label={`Locutor de ${m.label}`}
                  className="assistant-choice-speaker"
                  value={speakers.some(s => s.sid === config.voiceSid) ? config.voiceSid : speakers[0].sid}
                  disabled={busy}
                  onChange={e => onSave({ voiceSid: Number(e.target.value) })}
                >
                  {speakers.map(s => (
                    <option key={s.sid} value={s.sid}>
                      {s.label}
                    </option>
                  ))}
                </select>
              )}
            </ModelChoice>
          );
        })}
      </ul>
      <button type="button" className="beta-btn-small" disabled={!status.voiceReady} onClick={onTestVoice}>
        Ouvir a voz escolhida
      </button>
    </div>
  );
}

/**
 * Treino do nome: o usuário fala o nome algumas vezes e guardamos o texto
 * literal que o reconhecimento escreveu (o mesmo da transcrição ao vivo) e o
 * apelido que ele ensina. Lista persistente; cada gravação pode ser apagada.
 * Nunca o áudio.
 */
export function WakeTraining({
  config,
  busy,
  ready,
  onSave,
}: {
  config: AssistantConfig;
  busy: boolean;
  ready: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
}) {
  const [recording, setRecording] = useState<"idle" | "opening" | "listening">("idle");
  const [last, setLast] = useState<WakeTake | null>(null);
  const [error, setError] = useState<string | null>(null);
  const samples = config.wakeSamples;
  const recordingRef = useRef(recording);
  recordingRef.current = recording;

  // Fechar/desmontar a tela durante a gravação cancela o microfone: nada
  // continua ouvindo escondido.
  useEffect(
    () => () => {
      if (recordingRef.current !== "idle") {
        void assistantApi.cancelCalibrate().catch(() => undefined);
      }
    },
    [],
  );

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<string>(ASSISTANT_CALIBRATION_EVENT, event => {
      if (event.payload === "listening") setRecording(r => (r === "opening" ? "listening" : r));
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const record = async () => {
    setError(null);
    setLast(null);
    setRecording("opening");
    try {
      const take = await assistantApi.calibrateWake();
      setLast(take);
      onSave({
        wakeSamples: [...samples, { text: take.text, alias: take.alias, id: take.sampleId }].slice(-WAKE_TAKES),
      });
    } catch (err) {
      setError(errorText(err, "Não foi possível gravar."));
    } finally {
      setRecording("idle");
    }
  };

  const full = samples.length >= WAKE_TAKES;
  const name = config.wakeName.toLocaleLowerCase("pt-BR");
  return (
    <div className="assistant-training">
      <span className="assistant-label">TREINAR O NOME</span>
      <p className="assistant-muted">
        Fale “Ei, {config.wakeName}” ou só “{config.wakeName}”, do jeito que você chamaria, até {WAKE_TAKES} vezes. Cada
        gravação guarda o texto reconhecido e um padrão acústico da <em>sua</em> voz, para reconhecer o nome mesmo quando o
        texto sai diferente — apague as que não gostar. Nem o áudio nem esse padrão saem deste computador.
      </p>
      <div className="assistant-test-row">
        <button
          type="button"
          className="assistant-primary"
          disabled={!ready || busy || recording !== "idle" || full}
          onClick={() => void record()}
        >
          {recording === "opening"
            ? "Abrindo o microfone… espere"
            : recording === "listening"
              ? "Fale agora"
              : full
                ? `${WAKE_TAKES} de ${WAKE_TAKES} gravações`
                : `Gravar ${samples.length + 1} de ${WAKE_TAKES}`}
        </button>
        {recording !== "idle" && (
          <button
            type="button"
            className="beta-btn-small"
            onClick={() => void assistantApi.cancelCalibrate().catch(() => undefined)}
          >
            Cancelar
          </button>
        )}
        {samples.length > 0 && (
          <button type="button" className="beta-btn-small" disabled={busy} onClick={() => onSave({ wakeSamples: [] })}>
            Apagar todas
          </button>
        )}
      </div>
      {error && (
        <p className="assistant-error" role="alert">
          {error}
        </p>
      )}
      {last?.recognized && (
        <p className="assistant-muted" role="status">
          Essa já chamava o assistente sem treino.
        </p>
      )}
      {samples.length > 0 && (
        <ol className="assistant-takes" aria-label="Gravações do treino">
          {samples.map((sample, i) => (
            <li key={`${i}-${sample.text}`}>
              <q>{sample.text}</q>
              <span className={sample.alias ? (sample.alias === name ? "is-ok" : "is-new") : "is-miss"}>
                {sample.alias
                  ? sample.alias === name
                    ? "reconhece o nome"
                    : `também vale “${sample.alias}”`
                  : "não parece o nome — não ensina nada"}
              </span>
              <button
                type="button"
                className="assistant-take-remove"
                aria-label={`Apagar a gravação ${i + 1}`}
                disabled={busy}
                onClick={() => onSave({ wakeSamples: samples.filter((_, k) => k !== i) })}
              >
                ✕
              </button>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

const IDLE_CHOICES = [
  { minutes: 5, label: "5 minutos" },
  { minutes: 10, label: "10 minutos" },
  { minutes: 30, label: "30 minutos" },
  { minutes: 60, label: "1 hora" },
  { minutes: 0, label: "Nunca (só no limite)" },
];

/** Quando começar conversa nova e o que fazer ao encher o contexto. */
export function ConversationSettings({
  config,
  overlay,
  busy,
  onSave,
}: {
  config: AssistantConfig;
  overlay: OverlayState | null;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
}) {
  const [message, setMessage] = useState<string | null>(null);
  const reset = async () => {
    try {
      await assistantApi.newConversation();
      setMessage("Conversa esquecida. A próxima pergunta começa do zero.");
    } catch (err) {
      setMessage(errorText(err, "Não foi possível começar uma conversa nova."));
    }
  };
  return (
    <div className="assistant-conversation">
      <p className="assistant-muted">
        Cada pergunta reenvia a conversa ao modelo. Perto de 32 mil tokens, as trocas antigas são resumidas (ou a
        conversa recomeça) — o resumo só é feito quando você volta a falar, então conversa abandonada não gasta nada.
        Diga “nova conversa” a qualquer momento.
      </p>
      <div className="assistant-fields-row">
        <label className="assistant-field">
          <span>Começar conversa nova depois de</span>
          <select
            value={config.conversationIdleMinutes}
            disabled={busy}
            onChange={e => onSave({ conversationIdleMinutes: Number(e.target.value) })}
          >
            {IDLE_CHOICES.map(c => (
              <option key={c.minutes} value={c.minutes}>
                {c.label} sem falar
              </option>
            ))}
          </select>
        </label>
        <label className="assistant-field">
          <span>Quando o contexto encher</span>
          <select
            value={config.compactContext ? "compact" : "new"}
            disabled={busy}
            onChange={e => onSave({ compactContext: e.target.value === "compact" })}
          >
            <option value="compact">Resumir e continuar</option>
            <option value="new">Começar outra (sem custo)</option>
          </select>
        </label>
      </div>
      <div className="assistant-test-row">
        {overlay && overlay.contextTokens > 0 ? (
          <ContextMeter state={overlay} />
        ) : (
          <span className="assistant-muted">Nenhuma conversa em andamento.</span>
        )}
        <button type="button" className="beta-btn-small" onClick={() => void reset()}>
          Nova conversa
        </button>
      </div>
      {message && (
        <p className="assistant-muted" role="status">
          {message}
        </p>
      )}
    </div>
  );
}

/**
 * Histórico das suas mensagens e das respostas inteiras desta execução. Fica
 * só em memória: some quando o Pulse fecha; nada é gravado em disco.
 */
export function AssistantHistory() {
  const [entries, setEntries] = useState<HistoryEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    setError(null);
    try {
      setEntries(await assistantApi.history());
    } catch (err) {
      setError(errorText(err, "Não foi possível ler o histórico."));
    }
  };

  const clear = async () => {
    setError(null);
    try {
      await assistantApi.clearHistory();
      setEntries([]);
    } catch (err) {
      setError(errorText(err, "Não foi possível apagar o histórico."));
    }
  };

  return (
    <details
      className="assistant-settings-item"
      onToggle={e => {
        if ((e.currentTarget as HTMLDetailsElement).open) void load();
      }}
    >
      <SettingsSummary icon={<History size={16} />} title="Histórico desta sessão" hint="Perguntas e respostas desde que o Pulse abriu" />
      <div className="assistant-history">
        <p className="assistant-muted">
          Suas perguntas e as respostas completas desde que o Pulse abriu. Fica só na memória: some ao fechar o Pulse
          e nada é salvo no disco.
        </p>
        <div className="assistant-test-row">
          <button type="button" className="beta-btn-small" onClick={() => void load()}>
            Atualizar
          </button>
          <button
            type="button"
            className="beta-btn-small"
            disabled={!entries?.length}
            onClick={() => void clear()}
          >
            Apagar histórico
          </button>
        </div>
        {error && (
          <p className="assistant-error" role="alert">
            {error}
          </p>
        )}
        {entries && entries.length === 0 && <p className="assistant-muted">Nenhuma pergunta nesta sessão ainda.</p>}
        {entries && entries.length > 0 && (
          <ol className="assistant-history-list" aria-label="Histórico de perguntas">
            {[...entries].reverse().map((e, i) => (
              <li key={`${e.atMs}-${i}`}>
                <span className="assistant-label">
                  {e.atMs > 0 ? new Date(e.atMs).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" }) : ""}
                </span>
                <q className="assistant-history-question">{e.question}</q>
                <details>
                  <summary>Resposta</summary>
                  <MiniMarkdown className="assistant-history-answer" text={e.answer} />
                </details>
              </li>
            ))}
          </ol>
        )}
      </div>
    </details>
  );
}
