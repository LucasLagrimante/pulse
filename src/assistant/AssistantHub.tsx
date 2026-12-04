import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { type ReactNode, useCallback, useEffect, useState } from "react";
import type { BetaFeaturesConfig } from "../betaFeatures";
import { usePlatform } from "../platform";
import {
  ASSISTANT_CONFIG_CHANGED_EVENT,
  ASSISTANT_DOWNLOAD_EVENT,
  ASSISTANT_STATE_EVENT,
  assistantApi,
  errorText,
  formatBytes,
  sanitizeOverlayState,
  type AssistantConfig,
  type AssistantStatus,
  type DownloadProgress,
  type HotkeyConfig,
  type LocalModelStatus,
  type OverlayState,
} from "./assistantApi";
import { ModelPicker, OpenRouterKeyField, PrivacySettings, WebSearchSettings } from "./ModelPrivacyPanel";
import { DictationPanel } from "./DictationPanel";
import { MeetingPanel } from "./MeetingPanel";
import { MemoryPanel } from "./MemoryPanel";
import { UsagePanel } from "./UsagePanel";
import { VaultPanel } from "./VaultPanel";
import {
  AssistantHistory,
  ConversationSettings,
  suggestedStt,
  VoiceModelChoices,
  WakeTraining,
} from "./VoiceSettings";
import "../BetaHub.css";
import "./AssistantHub.css";

/** Teclas aceitas pelo atalho global (códigos virtuais do Windows). */
export const HOTKEY_KEYS: { code: number; label: string }[] = [
  { code: 0x20, label: "Espaço" },
  ...Array.from({ length: 26 }, (_, i) => ({ code: 0x41 + i, label: String.fromCharCode(65 + i) })),
  ...Array.from({ length: 10 }, (_, i) => ({ code: 0x30 + i, label: String(i) })),
  ...Array.from({ length: 12 }, (_, i) => ({ code: 0x70 + i, label: `F${i + 1}` })),
];

/** Nomes de chamada sugeridos (qualquer outro pode ser digitado). */
export const WAKE_NAME_SUGGESTIONS = ["Pulse", "Clipper", "Clip"];

/** Atalho válido: tecla de função sozinha ou pelo menos um modificador. */
export function hotkeyIsUsable(h: HotkeyConfig): boolean {
  const isFunctionKey = h.key >= 0x70 && h.key <= 0x87;
  return isFunctionKey || h.ctrl || h.alt || h.shift || h.win;
}

const KIND_LABEL: Record<LocalModelStatus["kind"], string> = {
  vad: "Detector de fala",
  stt: "Reconhecimento de voz",
  tts: "Voz",
  embed: "Busca semântica do vault",
};

/** Núcleos e memória (GB) desta máquina, como o WebView informa. */
function machine(): { cores: number | null; memoryGb: number | null } {
  if (typeof navigator === "undefined") return { cores: null, memoryGb: null };
  const memory = (navigator as Navigator & { deviceMemory?: number }).deviceMemory;
  return {
    cores: typeof navigator.hardwareConcurrency === "number" ? navigator.hardwareConcurrency : null,
    memoryGb: typeof memory === "number" ? memory : null,
  };
}

/**
 * Pacote recomendado para a voz funcionar: detector de fala, o
 * reconhecimento escolhido (ou o sugerido para a máquina) e a voz escolhida.
 */
export function recommendedVoicePack(status: AssistantStatus, cores = machine().cores, memoryGb = machine().memoryGb): LocalModelStatus[] {
  const vad = status.models.find(m => m.kind === "vad");
  const stts = status.models.filter(m => m.kind === "stt");
  const suggested = suggestedStt(cores, memoryGb);
  const stt =
    stts.find(m => m.installed && m.id === status.config.sttModel) ??
    stts.find(m => m.id === suggested) ??
    stts.find(m => m.installed) ??
    stts[0];
  const tts =
    status.models.find(m => m.kind === "tts" && m.id === status.config.voice) ?? status.models.find(m => m.kind === "tts");
  return [vad, stt, tts].filter((m): m is LocalModelStatus => m != null);
}

function downloadPercent(p: DownloadProgress | undefined): number | null {
  if (!p || !(p.total > 0)) return null;
  return Math.min(100, Math.round((p.downloaded / p.total) * 100));
}

function progressLabel(p: DownloadProgress): string {
  const pct = downloadPercent(p);
  if (p.stage === "verify") return "Verificando…";
  if (p.stage === "extract") return "Descompactando…";
  return pct != null ? `${pct}% de ${formatBytes(p.total)}` : "Baixando…";
}

function ModelList({
  models,
  downloads,
  busyId,
  onAction,
}: {
  models: LocalModelStatus[];
  downloads: Record<string, DownloadProgress>;
  busyId: string | null;
  onAction: (id: string, remove: boolean) => void;
}) {
  return (
    <ul className="assistant-local-models">
      {models.map(m => {
        const progress = downloads[m.id];
        const pct = downloadPercent(progress);
        const active = progress != null || busyId === m.id;
        return (
          <li key={m.id} className={m.installed ? "is-installed" : ""}>
            <div>
              <small className="assistant-label">{KIND_LABEL[m.kind] ?? m.kind}</small>
              <strong>{m.label}</strong>
              <span>{m.description}</span>
              {progress && (
                <div
                  className="assistant-progress"
                  role="progressbar"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={pct ?? undefined}
                >
                  <span style={{ width: `${pct ?? 0}%` }} />
                  <small>{progressLabel(progress)}</small>
                </div>
              )}
            </div>
            <div className="assistant-model-actions">
              <small>{formatBytes(m.bytes)}</small>
              {m.installed ? (
                <button type="button" className="beta-btn-small" disabled={active} onClick={() => onAction(m.id, true)}>
                  Remover
                </button>
              ) : (
                <button type="button" className="beta-btn-small" disabled={active} onClick={() => onAction(m.id, false)}>
                  {active ? "Baixando…" : "Baixar"}
                </button>
              )}
            </div>
          </li>
        );
      })}
    </ul>
  );
}

type StepState = "done" | "current" | "locked";

/** Passo do fluxo guiado: concluído fica recolhido com resumo e "Alterar". */
function Step({
  index,
  title,
  summary,
  state,
  open,
  onToggle,
  children,
}: {
  index: number;
  title: string;
  summary: string;
  state: StepState;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  const bodyId = `assistant-step-${index}-body`;
  return (
    <li className={`assistant-step is-${state}${open ? " is-open" : ""}`}>
      <button
        type="button"
        className="assistant-step-head"
        aria-expanded={open}
        aria-controls={bodyId}
        disabled={state === "locked"}
        onClick={onToggle}
      >
        <span className="assistant-step-index" aria-hidden="true">
          {state === "done" ? "✓" : index}
        </span>
        <span className="assistant-step-title">
          <strong>{title}</strong>
          <small>{summary}</small>
        </span>
        {state === "done" && !open && <span className="assistant-step-edit">Alterar</span>}
      </button>
      {open && (
        <div className="assistant-step-body" id={bodyId}>
          {children}
        </div>
      )}
    </li>
  );
}

const CALL_CONFIRMED_KEY = "pulse.assistant.callConfirmed";

function readCallConfirmed(): boolean {
  try {
    return window.localStorage.getItem(CALL_CONFIRMED_KEY) === "1";
  } catch {
    return false;
  }
}

function writeCallConfirmed() {
  try {
    window.localStorage.setItem(CALL_CONFIRMED_KEY, "1");
  } catch {
    // conveniência por usuário: sem storage, o passo só volta aberto
  }
}

function WakeNameField({ value, disabled, onCommit }: { value: string; disabled: boolean; onCommit: (name: string) => void }) {
  const isSuggestion = WAKE_NAME_SUGGESTIONS.some(n => n.toLocaleLowerCase("pt-BR") === value.toLocaleLowerCase("pt-BR"));
  const [text, setText] = useState(isSuggestion ? "" : value);
  const commit = () => {
    const clean = text.trim().replace(/\s+/g, " ");
    if (clean.length >= 2 && clean !== value) onCommit(clean);
  };
  return (
    <div className="assistant-wake-name">
      <span className="assistant-label">NOME DE CHAMADA</span>
      <div className="assistant-chips" role="radiogroup" aria-label="Nome de chamada">
        {WAKE_NAME_SUGGESTIONS.map(name => (
          <button
            key={name}
            type="button"
            role="radio"
            aria-checked={value.toLocaleLowerCase("pt-BR") === name.toLocaleLowerCase("pt-BR")}
            className="assistant-chip"
            disabled={disabled}
            onClick={() => {
              setText("");
              onCommit(name);
            }}
          >
            {name}
          </button>
        ))}
        <input
          type="text"
          className={`assistant-chip-input${!isSuggestion ? " is-active" : ""}`}
          aria-label="Outro nome de chamada"
          placeholder="Outro nome…"
          value={text}
          maxLength={24}
          disabled={disabled}
          onChange={e => setText(e.target.value)}
          onBlur={commit}
          onKeyDown={e => {
            if (e.key === "Enter") commit();
          }}
        />
      </div>
      <small className="assistant-muted">
        Diga “Ei, {value}” ou só “{value}”, seguido do pedido. Variações como “Rei {value}” também valem.
      </small>
    </div>
  );
}

export function AssistantHub({
  betaConfig,
  onBetaConfigChange,
}: {
  betaConfig: BetaFeaturesConfig;
  onBetaConfigChange: (next: BetaFeaturesConfig) => void;
}) {
  const { os } = usePlatform();
  const [status, setStatus] = useState<AssistantStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [toggling, setToggling] = useState(false);
  const [downloads, setDownloads] = useState<Record<string, DownloadProgress>>({});
  const [modelBusy, setModelBusy] = useState<string | null>(null);
  const [packBusy, setPackBusy] = useState(false);
  const [activeTab, setActiveTab] = useState<"assistant" | "dictation" | "meetings">("assistant");
  const [openStep, setOpenStep] = useState<number | null>(null);
  const [callConfirmed, setCallConfirmed] = useState(readCallConfirmed);
  const [heard, setHeard] = useState("");
  const [overlay, setOverlay] = useState<OverlayState | null>(null);
  const [question, setQuestion] = useState("");
  const [testMessage, setTestMessage] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const next = await assistantApi.status();
      setStatus(next);
      setLoadError(null);
      setDownloads(prev => {
        const merged = { ...prev };
        for (const d of next.downloads ?? []) merged[d.id] = d;
        return merged;
      });
    } catch (err) {
      setLoadError(errorText(err, "Não foi possível ler o estado do assistente."));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, betaConfig.pulseAssistant]);

  useEffect(() => {
    let disposed = false;
    const cleanups: (() => void)[] = [];
    const keep = (p: Promise<() => void>) =>
      p
        .then(cleanup => {
          if (disposed) cleanup();
          else cleanups.push(cleanup);
        })
        .catch(() => undefined);
    keep(
      listen<DownloadProgress & { stage: string }>(ASSISTANT_DOWNLOAD_EVENT, event => {
        const p = event.payload;
        if (!p || typeof p.id !== "string") return;
        setDownloads(prev => {
          if (p.stage === "done") {
            if (!(p.id in prev)) return prev;
            const next = { ...prev };
            delete next[p.id];
            return next;
          }
          // Mesmo % e etapa: devolve o estado anterior para não re-renderizar o hub inteiro.
          const cur = prev[p.id];
          if (cur && cur.stage === p.stage && downloadPercent(cur) === downloadPercent(p)) return prev;
          return { ...prev, [p.id]: p };
        });
      }),
    );
    keep(
      listen<unknown>(ASSISTANT_STATE_EVENT, event => {
        const next = sanitizeOverlayState(event.payload);
        setOverlay(next);
        if (next.heard) setHeard(next.heard);
      }),
    );
    keep(
      listen<unknown>(ASSISTANT_CONFIG_CHANGED_EVENT, () => {
        void refresh();
      }),
    );
    return () => {
      disposed = true;
      cleanups.forEach(c => c());
    };
  }, [refresh]);

  const save = useCallback(
    async (patch: Partial<AssistantConfig>) => {
      if (!status) return;
      setBusy(true);
      setError(null);
      const optimistic = { ...status.config, ...patch };
      setStatus({ ...status, config: optimistic });
      try {
        setStatus(await assistantApi.saveConfig(optimistic));
      } catch (err) {
        setError(errorText(err, "Não foi possível salvar as preferências do assistente."));
        void refresh();
      } finally {
        setBusy(false);
      }
    },
    [status, refresh],
  );

  const toggle = async (enabled: boolean) => {
    setToggling(true);
    setError(null);
    try {
      const updated = await invoke<BetaFeaturesConfig>("set_beta_feature_enabled", {
        feature: "pulseAssistant",
        enabled,
      });
      onBetaConfigChange(updated);
      await refresh();
    } catch (err) {
      setError(errorText(err, "Não foi possível alterar o Pulse Assistente."));
      await refresh();
    } finally {
      setToggling(false);
    }
  };

  const runModel = async (id: string, remove: boolean): Promise<boolean> => {
    setModelBusy(id);
    try {
      setStatus(remove ? await assistantApi.removeModel(id) : await assistantApi.downloadModel(id));
      return true;
    } catch (err) {
      setError(errorText(err, remove ? "Não foi possível remover o modelo." : "O download do modelo falhou."));
      return false;
    } finally {
      setDownloads(prev => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      setModelBusy(null);
    }
  };

  const modelAction = (id: string, remove: boolean) => {
    setError(null);
    void runModel(id, remove);
  };

  const downloadPack = async (pack: LocalModelStatus[]) => {
    setError(null);
    setPackBusy(true);
    try {
      let ok = true;
      for (const m of pack.filter(p => !p.installed)) {
        if (!(await runModel(m.id, false))) {
          ok = false;
          break;
        }
      }
      // O pacote baixado vira a escolha (senão o primeiro instalado venceria).
      const stt = pack.find(m => m.kind === "stt");
      const tts = pack.find(m => m.kind === "tts");
      if (ok && stt && tts && status) {
        await save({ sttModel: stt.id, voice: tts.id });
      }
    } finally {
      setPackBusy(false);
    }
  };

  const ask = async () => {
    setTestMessage(null);
    try {
      await assistantApi.askText(question);
      setQuestion("");
      setTestMessage("Pergunta enviada — a resposta aparece no canto da tela.");
    } catch (err) {
      setTestMessage(errorText(err, "Não foi possível enviar a pergunta."));
    }
  };

  const talk = async () => {
    setTestMessage(null);
    try {
      await assistantApi.toggleListening();
    } catch (err) {
      setTestMessage(errorText(err, "Não foi possível começar a ouvir."));
    }
  };

  const testVoice = async () => {
    setTestMessage(null);
    try {
      await assistantApi.testVoice();
    } catch (err) {
      setTestMessage(errorText(err, "Não foi possível testar a voz."));
    }
  };

  if (!status) {
    return (
      <section className="assistant-hub" aria-label="Pulse Assistente">
        {loadError ? (
          <p className="assistant-error" role="alert">
            {loadError}
          </p>
        ) : (
          <p className="assistant-muted">Carregando…</p>
        )}
      </section>
    );
  }

  const { config } = status;
  const enabled = betaConfig.pulseAssistant && status.enabled;
  const pack = recommendedVoicePack(status);
  const packMissing = pack.filter(m => !m.installed);
  const packBytes = packMissing.reduce((sum, m) => sum + m.bytes, 0);
  // Sem o processo de voz empacotado o assistente segue em modo texto.
  const textOnly = status.platformSupported && !status.hostAvailable;
  const voiceDone = textOnly || (status.listeningReady && status.voiceReady);
  const brainDone = status.keyConfigured;
  const done = [voiceDone, brainDone, callConfirmed];
  const firstPending = done.findIndex(d => !d);
  const currentStep = firstPending === -1 ? 4 : firstPending + 1;
  const stepState = (n: number): StepState => {
    if (n < 4 && done[n - 1]) return "done";
    return n <= currentStep ? "current" : "locked";
  };
  const isOpen = (n: number) => (openStep ?? currentStep) === n && stepState(n) !== "locked";
  const toggleStep = (n: number) => setOpenStep(prev => ((prev ?? currentStep) === n ? 0 : n));
  const nextStep = () => setOpenStep(null);
  const hotkey = config.hotkey;
  const patchHotkey = (patch: Partial<HotkeyConfig>) => {
    const next = { ...hotkey, ...patch };
    if (!hotkeyIsUsable(next)) return;
    const dictHk = config.dictation?.hotkey;
    if (
      config.dictation?.enabled &&
      dictHk &&
      dictHk.ctrl === next.ctrl &&
      dictHk.alt === next.alt &&
      dictHk.shift === next.shift &&
      dictHk.win === next.win &&
      dictHk.key === next.key
    ) {
      setError("O atalho do Assistente não pode ser igual ao atalho do Ditado.");
      return;
    }
    void save({ hotkey: next });
  };
  const ready = voiceDone && brainDone && !textOnly;

  return (
    <section className="assistant-hub" aria-label="Pulse Assistente">
      <article className="assistant-hero">
        <div>
          <div className="beta-title-row">
            <h3>Pulse Assistente</h3>
            <span className="beta-badge">BETA</span>
          </div>
          <p>
            Fale com o Pulse sem sair do que está fazendo: ele pesquisa na web, abre programas, olha a tela quando você
            pede e escreve no seu vault do Obsidian. Voz e índice ficam neste computador; só o texto da pergunta (e o
            print, quando pedido) vai ao OpenRouter, com a sua chave e as suas regras de privacidade.
          </p>
        </div>
        <label className="beta-switch">
          <input
            type="checkbox"
            aria-label="Ativar Pulse Assistente"
            checked={enabled}
            disabled={toggling || !status.platformSupported}
            onChange={e => void toggle(e.target.checked)}
          />
          <span>{enabled ? "ATIVADO" : "DESATIVADO"}</span>
        </label>
      </article>

      {!status.platformSupported && (
        <p className="assistant-warning" role="status">
          Indisponível nesta plataforma: o Pulse Assistente roda no Windows e no Linux. O suporte a macOS ainda não
          existe.
        </p>
      )}
      {status.platformSupported && !status.hostAvailable && (
        <p className="assistant-error" role="alert">
          Componente de voz não encontrado nesta instalação (pulse-assistant-host). O assistente funciona em modo texto:
          digite a pergunta em “Testar”. Reinstale o Pulse para usar voz.
        </p>
      )}
      {status.hostError && <p className="assistant-error">Processo de voz: {status.hostError}</p>}
      {error && (
        <p className="assistant-error" role="alert">
          {error}
        </p>
      )}
      {status.budget?.message && (
        <p className={status.budget.blocked ? "assistant-error" : "assistant-warning"}>{status.budget.message}</p>
      )}

      {enabled && (
        <>
          <nav className="assistant-subtabs" aria-label="Modos do Pulse Assistente">
            <button
              type="button"
              className={`assistant-subtab${activeTab === "assistant" ? " is-active" : ""}`}
              onClick={() => setActiveTab("assistant")}
            >
              Assistente
            </button>
            <button
              type="button"
              className={`assistant-subtab${activeTab === "dictation" ? " is-active" : ""}`}
              onClick={() => setActiveTab("dictation")}
            >
              Ditado (STT)
              {config.dictation?.enabled && <span className="assistant-subtab-dot" aria-hidden="true" />}
            </button>
            <button
              type="button"
              className={`assistant-subtab${activeTab === "meetings" ? " is-active" : ""}`}
              onClick={() => setActiveTab("meetings")}
            >
              Reuniões
            </button>
          </nav>

          {activeTab === "dictation" && (
            <DictationPanel status={status} onSaveConfig={save} />
          )}

          {activeTab === "meetings" && (
            <MeetingPanel status={status} onSaveConfig={save} />
          )}

          {activeTab === "assistant" && (
            <>
              <ol className="assistant-steps" aria-label="Configuração guiada">
            <Step
              index={1}
              title="Voz no seu computador"
              summary={
                textOnly
                  ? "Indisponível nesta instalação · modo texto"
                  : voiceDone
                  ? `Pronto · ${pack.map(m => m.label).join(" · ")}`
                  : `Um download de cerca de ${formatBytes(packBytes)}. Nada do que você fala sai daqui.`
              }
              state={stepState(1)}
              open={isOpen(1)}
              onToggle={() => toggleStep(1)}
            >
              <p className="assistant-muted">
                Detector de fala, reconhecimento de voz e a voz que responde. Rodam localmente e são verificados por
                SHA-256 depois do download.
              </p>
              {packMissing.length > 0 && (
                <button
                  type="button"
                  className="assistant-primary"
                  disabled={packBusy || modelBusy != null}
                  onClick={() => void downloadPack(pack)}
                >
                  {packBusy ? "Baixando…" : `Baixar pacote recomendado · ${formatBytes(packBytes)}`}
                </button>
              )}
              <ModelList models={pack} downloads={downloads} busyId={modelBusy} onAction={modelAction} />
              <details className="assistant-details">
                <summary>Busca semântica do vault (opcional)</summary>
                <ModelList
                  models={status.models.filter(m => m.kind === "embed")}
                  downloads={downloads}
                  busyId={modelBusy}
                  onAction={modelAction}
                />
              </details>
              {voiceDone && (
                <button type="button" className="assistant-primary" onClick={nextStep}>
                  Continuar
                </button>
              )}
            </Step>

            <Step
              index={2}
              title="Cérebro na nuvem (OpenRouter)"
              summary={brainDone ? `Chave configurada · ${config.model}` : "Sua chave e o modelo que responde."}
              state={stepState(2)}
              open={isOpen(2)}
              onToggle={() => toggleStep(2)}
            >
              <OpenRouterKeyField status={status} onRefresh={() => void refresh()} />
              {status.keyConfigured && <ModelPicker status={status} busy={busy} onSave={patch => void save(patch)} />}
              {brainDone && (
                <button type="button" className="assistant-primary" onClick={nextStep}>
                  Continuar
                </button>
              )}
            </Step>

            <Step
              index={3}
              title="Como chamar"
              summary={`${status.hotkeyLabel}${config.wakeWord ? ` · ou diga “${config.wakeName}”` : ""}`}
              state={stepState(3)}
              open={isOpen(3)}
              onToggle={() => toggleStep(3)}
            >
              <p className="assistant-muted">
                Aperte o atalho em qualquer lugar, inclusive em jogos: o assistente aparece no canto inferior direito sem
                tirar o foco. Aperte de novo para cancelar ou interromper a fala. Dentro do Pulse também há o botão
                flutuante.
              </p>
              {status.hotkeyNote && (
                <p className="assistant-warning" role="note">
                  {status.hotkeyNote}
                </p>
              )}
              <div className="assistant-hotkey">
                {(["ctrl", "alt", "shift", "win"] as const).map(mod => (
                  <label key={mod} className="assistant-check">
                    <input
                      type="checkbox"
                      checked={hotkey[mod]}
                      disabled={busy}
                      onChange={e => patchHotkey({ [mod]: e.target.checked })}
                    />
                    <span>
                      {mod === "win" ? (os === "linux" ? "Super" : "Win") : mod[0].toUpperCase() + mod.slice(1)}
                    </span>
                  </label>
                ))}
                <span aria-hidden="true">+</span>
                <select
                  aria-label="Tecla do atalho"
                  value={hotkey.key}
                  disabled={busy}
                  onChange={e => patchHotkey({ key: Number(e.target.value) })}
                >
                  {HOTKEY_KEYS.map(k => (
                    <option key={k.code} value={k.code}>
                      {k.label}
                    </option>
                  ))}
                </select>
              </div>
              <label className="beta-option-row">
                <div>
                  <strong>Responder pelo nome</strong>
                  <span>
                    O microfone fica aberto e cada fala é transcrita localmente até ouvir o nome. Nada sai do computador
                    antes disso, mas cada fala perto do microfone usa CPU por um instante.
                  </span>
                </div>
                <input
                  type="checkbox"
                  aria-label="Responder pelo nome"
                  checked={config.wakeWord}
                  disabled={busy || !status.listeningReady}
                  onChange={e => void save({ wakeWord: e.target.checked })}
                />
              </label>
              {config.wakeWord && (
                <>
                  <WakeNameField
                    key={config.wakeName}
                    value={config.wakeName}
                    disabled={busy}
                    onCommit={name => void save({ wakeName: name, wakeSamples: [] })}
                  />
                  <WakeTraining
                    config={config}
                    busy={busy}
                    ready={status.listeningReady}
                    onSave={patch => void save(patch)}
                  />
                  <p className="assistant-heard" role="status">
                    {heard ? (
                      <>
                        Última fala que não chamou o assistente: <q>{heard}</q>
                      </>
                    ) : (
                      "Fale perto do microfone: o começo do que eu ouvir aparece aqui (só na tela, nunca em arquivo)."
                    )}
                  </p>
                </>
              )}
              <button
                type="button"
                className="assistant-primary"
                onClick={() => {
                  writeCallConfirmed();
                  setCallConfirmed(true);
                  nextStep();
                }}
              >
                Continuar
              </button>
            </Step>

            <Step
              index={4}
              title="Testar"
              summary={
                ready
                  ? "Fale ou digite uma pergunta."
                  : textOnly && brainDone
                    ? "Digite uma pergunta (modo texto)."
                    : "Conclua os passos acima."
              }
              state={stepState(4)}
              open={isOpen(4)}
              onToggle={() => toggleStep(4)}
            >
              <div className="assistant-test-row">
                <button type="button" className="assistant-primary is-large" disabled={!ready} onClick={() => void talk()}>
                  Falar agora
                </button>
                <button type="button" className="beta-btn-small" disabled={!status.voiceReady} onClick={() => void testVoice()}>
                  Ouvir a voz
                </button>
              </div>
              <div className="assistant-inline-form">
                <input
                  type="text"
                  value={question}
                  maxLength={2000}
                  placeholder="Ou digite: abre o Spotify"
                  aria-label="Pergunta para o assistente"
                  onChange={e => setQuestion(e.target.value)}
                  onKeyDown={e => {
                    if (e.key === "Enter" && question.trim()) void ask();
                  }}
                />
                <button
                  type="button"
                  className="beta-btn-small"
                  disabled={!question.trim() || !status.keyConfigured}
                  onClick={() => void ask()}
                >
                  Perguntar
                </button>
              </div>
              {testMessage && (
                <p className="assistant-muted" role="status">
                  {testMessage}
                </p>
              )}
            </Step>
          </ol>

          <h3 className="assistant-settings-title">Ajustes</h3>
          <div className="assistant-settings">
            <details className="assistant-settings-item">
              <summary>Voz e fala</summary>
              <label className="beta-option-row">
                <div>
                  <strong>Falar as respostas</strong>
                  <span>Desligado, a resposta só aparece no cartão.</span>
                </div>
                <input
                  type="checkbox"
                  aria-label="Falar as respostas"
                  checked={config.speakAnswers}
                  disabled={busy}
                  onChange={e => void save({ speakAnswers: e.target.checked })}
                />
              </label>
              <label className="beta-option-row">
                <div>
                  <strong>Conversa contínua</strong>
                  <span>Depois de responder, o microfone reabre por alguns segundos para você continuar sem o atalho.</span>
                </div>
                <input
                  type="checkbox"
                  aria-label="Conversa contínua"
                  checked={config.followUp}
                  disabled={busy}
                  onChange={e => void save({ followUp: e.target.checked })}
                />
              </label>
              <div className="assistant-fields-row">
                <label className="assistant-field">
                  <span>Velocidade: {config.speechRate.toLocaleString("pt-BR", { maximumFractionDigits: 2 })}×</span>
                  <input
                    type="range"
                    min={0.6}
                    max={1.6}
                    step={0.05}
                    value={config.speechRate}
                    disabled={busy}
                    onChange={e => void save({ speechRate: Number(e.target.value) })}
                  />
                </label>
              </div>
            </details>
            <details className="assistant-settings-item">
              <summary>Reconhecimento e voz (modelos)</summary>
              <VoiceModelChoices
                status={status}
                busy={busy}
                onSave={patch => void save(patch)}
                onTestVoice={() => void testVoice()}
                downloads={downloads}
                busyId={modelBusy}
                onAction={modelAction}
              />
            </details>
            <details className="assistant-settings-item">
              <summary>Conversa e contexto</summary>
              <ConversationSettings config={config} overlay={overlay} busy={busy} onSave={patch => void save(patch)} />
            </details>
            <details className="assistant-settings-item">
              <summary>Privacidade e busca na web</summary>
              <PrivacySettings status={status} busy={busy} onSave={patch => void save(patch)} />
              <WebSearchSettings status={status} busy={busy} onSave={patch => void save(patch)} onRefresh={() => void refresh()} />
            </details>
            <MemoryPanel config={config} busy={busy} onSave={patch => void save(patch)} />
            <AssistantHistory />
            <details className="assistant-settings-item">
              <summary>Custos e orçamento</summary>
              <UsagePanel config={config} budget={status.budget} busy={busy} onSave={patch => void save(patch)} />
            </details>
            <details className="assistant-settings-item">
              <summary>Obsidian</summary>
              <VaultPanel status={status} busy={busy} onSave={patch => void save(patch)} onRefresh={() => void refresh()} />
            </details>
          </div>
            </>
          )}
        </>
      )}
    </section>
  );
}
