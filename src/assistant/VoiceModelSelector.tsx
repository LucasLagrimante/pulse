import { listen } from "@tauri-apps/api/event";
import { ChevronUp, Mic, MicOff } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ASSISTANT_CONFIG_CHANGED_EVENT,
  ASSISTANT_DOWNLOAD_EVENT,
  ASSISTANT_MODEL_STATE_EVENT,
  ASSISTANT_STATE_EVENT,
  assistantApi,
  errorText,
  sanitizeOverlayState,
  sanitizeVoiceModelState,
  type AssistantStatus,
  type LocalModelStatus,
  type OverlayPhase,
  type VoiceModelStateName,
} from "./assistantApi";
import { DialogA11y } from "../ui/dialogA11y";
import "./VoiceModelSelector.css";

export type VoiceSelectorVisualState = "ready" | "loading" | "unloaded" | "error" | "none";

export function resolveActiveSttModel(status: AssistantStatus | null): LocalModelStatus | null {
  if (!status) return null;
  const installedStts = status.models.filter(m => m.kind === "stt" && m.installed);
  if (installedStts.length === 0) return null;
  return installedStts.find(m => m.id === status.config.sttModel) ?? installedStts[0];
}

export function resolveVisualState(
  status: AssistantStatus | null,
  modelState: VoiceModelStateName,
  pendingModelId: string | null,
  actionError: string | null,
): VoiceSelectorVisualState {
  if (!status) return "unloaded";
  const active = resolveActiveSttModel(status);
  if (!active) return "none";
  if (pendingModelId != null || modelState === "loading") return "loading";
  if (actionError || modelState === "error") return "error";
  if (modelState === "ready") return "ready";
  return "unloaded";
}

function statusTooltip(
  visual: VoiceSelectorVisualState,
  modelLabel: string | null,
  errorMessage: string | null,
): string {
  switch (visual) {
    case "ready":
      return `Status do modelo: ${modelLabel ?? "Voz"} — Ativo na memória`;
    case "loading":
      return `Status do modelo: Carregando ${modelLabel ?? "modelo de voz"}…`;
    case "unloaded":
      return `Status do modelo: ${modelLabel ?? "Voz"} — Em espera (clique para trocar ou carregar)`;
    case "error":
      return `Status do modelo: ${errorMessage ?? "Falha ao carregar modelo de voz"}`;
    case "none":
      return "Status do modelo: Nenhum modelo de voz instalado";
  }
}

function buttonLabel(visual: VoiceSelectorVisualState, modelLabel: string | null): string {
  switch (visual) {
    case "loading":
      return modelLabel ? `Carregando ${modelLabel}…` : "Carregando modelo…";
    case "none":
      return "Sem modelo de voz";
    case "error":
      return modelLabel ? `${modelLabel} (erro)` : "Erro no modelo";
    case "ready":
    case "unloaded":
      return modelLabel ?? "Modelo de voz";
  }
}

export type VoiceModelSelectorProps = {
  onOpenAssistant?: () => void;
};

/**
 * Seletor compacto de modelo de reconhecimento de voz no canto inferior
 * esquerdo da barra lateral (inspirado no Handy):
 * - Bolinha cinza: modelo descarregado (em espera)
 * - Bolinha âmbar pulsando: carregando modelo na memória
 * - Bolinha verde: modelo ativo na memória
 * - Popover para cima listando modelos instalados, com troca imediata.
 */
export function VoiceModelSelector({ onOpenAssistant }: VoiceModelSelectorProps) {
  const [status, setStatus] = useState<AssistantStatus | null>(null);
  const [modelState, setModelState] = useState<VoiceModelStateName>("unloaded");
  const [modelError, setModelError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [pendingModelId, setPendingModelId] = useState<string | null>(null);
  const [phase, setPhase] = useState<OverlayPhase>("idle");
  const [open, setOpen] = useState(false);
  const [unloading, setUnloading] = useState(false);
  const [togglingWake, setTogglingWake] = useState(false);
  const [popoverStyle, setPopoverStyle] = useState<{ left: number; bottom: number } | null>(null);

  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  /** `Esc` fecha e devolve o foco; o `DialogA11y` do popover cuida dos dois. */
  const closePopover = useCallback(() => setOpen(false), []);

  const refreshStatus = useCallback(async () => {
    try {
      const next = await assistantApi.status();
      if (!next || typeof next !== "object") return;
      setStatus(next);
      const normalized = sanitizeVoiceModelState({
        state: next.voiceModelState,
        error: next.voiceModelError,
      });
      setModelState(normalized.state);
      setModelError(normalized.error);
      if (normalized.state !== "loading") {
        setPendingModelId(null);
      }
    } catch {
      // Ambiente sem runtime Tauri (preview web ou testes isolados).
    }
  }, []);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    let disposed = false;
    const cleanups: Array<() => void> = [];

    const bind = <T,>(eventName: string, handler: (payload: T) => void) => {
      listen<T>(eventName, event => {
        if (!disposed) handler(event.payload);
      })
        .then(unlisten => {
          if (disposed) unlisten();
          else cleanups.push(unlisten);
        })
        .catch(() => undefined);
    };

    bind<unknown>(ASSISTANT_MODEL_STATE_EVENT, payload => {
      const next = sanitizeVoiceModelState(payload);
      setModelState(next.state);
      setModelError(next.error);
      if (next.state !== "loading") {
        setPendingModelId(null);
      }
      if (next.state === "ready" || next.state === "unloaded") {
        setActionError(null);
      }
    });

    bind<unknown>(ASSISTANT_STATE_EVENT, payload => {
      setPhase(sanitizeOverlayState(payload).phase);
    });

    bind<unknown>(ASSISTANT_CONFIG_CHANGED_EVENT, () => {
      void refreshStatus();
    });

    bind<{ stage?: string }>(ASSISTANT_DOWNLOAD_EVENT, payload => {
      if (payload?.stage === "done") {
        void refreshStatus();
      }
    });

    return () => {
      disposed = true;
      for (const unlisten of cleanups) unlisten();
    };
  }, [refreshStatus]);

  const updatePopoverPosition = useCallback(() => {
    const el = buttonRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    setPopoverStyle({
      left: Math.max(12, Math.round(rect.left)),
      bottom: Math.max(12, Math.round(window.innerHeight - rect.top + 8)),
    });
  }, []);

  useEffect(() => {
    if (!open) return;
    updatePopoverPosition();

    const onPointerDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (buttonRef.current?.contains(target) || popoverRef.current?.contains(target)) {
        return;
      }
      setOpen(false);
    };

    const onResize = () => updatePopoverPosition();

    document.addEventListener("mousedown", onPointerDown);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("resize", onResize);
    };
  }, [open, updatePopoverPosition]);

  const installedModels = useMemo(
    () => (status ? status.models.filter(m => m.kind === "stt" && m.installed) : []),
    [status],
  );

  const activeModel = useMemo(() => resolveActiveSttModel(status), [status]);

  const displayModel = useMemo(() => {
    if (pendingModelId) {
      return installedModels.find(m => m.id === pendingModelId) ?? activeModel;
    }
    return activeModel;
  }, [pendingModelId, installedModels, activeModel]);

  const visual = resolveVisualState(status, modelState, pendingModelId, actionError);
  const locked = phase === "listening" || phase === "transcribing";
  const busyListening = visual === "ready" && locked;
  const effectiveError = actionError ?? modelError;

  const handleSelectModel = async (modelId: string) => {
    if (locked) return;
    setActionError(null);
    setOpen(false);
    // Se já está selecionado e carregado na memória, não precisa recarregar.
    if (activeModel?.id === modelId && modelState === "ready") {
      return;
    }
    setPendingModelId(modelId);
    setModelState("loading");
    try {
      const next = await assistantApi.selectSttModel(modelId, true);
      if (next && typeof next === "object") {
        setStatus(next);
        const normalized = sanitizeVoiceModelState({
          state: next.voiceModelState,
          error: next.voiceModelError,
        });
        setModelState(normalized.state);
        setModelError(normalized.error);
        if (normalized.state !== "loading") {
          setPendingModelId(null);
        }
      }
    } catch (err) {
      setPendingModelId(null);
      setModelState("error");
      setActionError(errorText(err, "Não foi possível trocar o modelo de voz."));
    }
  };

  const handleUnload = async () => {
    if (locked || unloading) return;
    setUnloading(true);
    setActionError(null);
    try {
      await assistantApi.unloadMemory();
      setModelState("unloaded");
      setPendingModelId(null);
      setOpen(false);
    } catch (err) {
      setActionError(errorText(err, "Não foi possível liberar a RAM do modelo."));
    } finally {
      setUnloading(false);
    }
  };

  const wakeWordEnabled = Boolean(status?.config.wakeWord);
  const wakeName = status?.config.wakeName || "Pulse";
  const canToggleWake = Boolean(status?.listeningReady) && !locked && !togglingWake;

  const handleToggleWakeWord = async () => {
    if (!status || !canToggleWake) return;
    setTogglingWake(true);
    setActionError(null);
    try {
      const next = await assistantApi.saveConfig({
        ...status.config,
        wakeWord: !status.config.wakeWord,
      });
      if (next && typeof next === "object") {
        setStatus(next);
      }
    } catch (err) {
      setActionError(errorText(err, "Não foi possível alterar o responder pelo nome."));
    } finally {
      setTogglingWake(false);
    }
  };

  const label = buttonLabel(visual, displayModel?.label ?? null);
  const title = statusTooltip(visual, displayModel?.label ?? null, effectiveError);
  const wakeTitle = !status?.listeningReady
    ? "Responder pelo nome indisponível: baixe um modelo de voz primeiro"
    : wakeWordEnabled
      ? `Responder pelo nome ativo (“${wakeName}”) — clique para desativar`
      : `Responder pelo nome desligado — clique para ativar (“${wakeName}”)`;

  return (
    <div className="voice-model-selector">
      <div className="voice-model-bar">
        <button
          ref={buttonRef}
          type="button"
          className={`voice-model-trigger is-${visual}${open ? " is-open" : ""}`}
          aria-haspopup="listbox"
          aria-expanded={open}
          aria-label={title}
          title={title}
          onClick={() => setOpen(prev => !prev)}
        >
          <span
            className={`voice-model-dot is-${visual}${busyListening ? " is-busy" : ""}`}
            aria-hidden="true"
          />
          <span className="voice-model-name">{label}</span>
          <ChevronUp
            size={14}
            className={`voice-model-chevron${open ? " is-open" : ""}`}
            aria-hidden="true"
          />
        </button>

        <button
          type="button"
          className={`voice-wake-toggle${wakeWordEnabled ? " is-active" : ""}`}
          aria-pressed={wakeWordEnabled}
          aria-label={wakeTitle}
          title={wakeTitle}
          disabled={!canToggleWake}
          onClick={() => void handleToggleWakeWord()}
        >
          {wakeWordEnabled ? <Mic size={14} aria-hidden="true" /> : <MicOff size={14} aria-hidden="true" />}
        </button>
      </div>

      {open && (
        <div
          ref={popoverRef}
          className="voice-model-popover"
          role="dialog"
          aria-label="Selecionar modelo de reconhecimento de voz"
          style={popoverStyle ? { left: `${popoverStyle.left}px`, bottom: `${popoverStyle.bottom}px` } : undefined}
        >
          <DialogA11y target={popoverRef} onClose={closePopover} trapFocus={false} />
          {locked && (
            <div className="voice-model-notice" role="status">
              Troca bloqueada enquanto o microfone está ouvindo.
            </div>
          )}

          {effectiveError && (
            <div className="voice-model-error" role="alert">
              {effectiveError}
            </div>
          )}

          <button
            type="button"
            role="switch"
            aria-checked={wakeWordEnabled}
            disabled={!canToggleWake}
            className={`voice-wake-row${wakeWordEnabled ? " is-active" : ""}`}
            onClick={() => void handleToggleWakeWord()}
          >
            <span className="voice-wake-row-text">
              <strong>Responder pelo nome</strong>
              <small>
                {!status?.listeningReady
                  ? "Instale um modelo de voz para ativar"
                  : wakeWordEnabled
                    ? `Ouvindo “${wakeName}” localmente`
                    : `Desligado · clique para ativar (“${wakeName}”)`}
              </small>
            </span>
            <span className={`voice-wake-pill${wakeWordEnabled ? " is-on" : ""}`} aria-hidden="true">
              {togglingWake ? "…" : wakeWordEnabled ? "Ativo" : "Off"}
            </span>
          </button>

          {installedModels.length > 0 ? (
            <ul className="voice-model-list" role="listbox" aria-label="Modelos de voz instalados">
              {installedModels.map(model => {
                const isSelected = (pendingModelId ?? activeModel?.id) === model.id;
                const badgeText = isSelected
                  ? visual === "ready"
                    ? "Ativo"
                    : visual === "loading"
                      ? "Carregando…"
                      : "Em espera"
                  : null;
                return (
                  <li key={model.id}>
                    <button
                      type="button"
                      role="option"
                      aria-selected={isSelected}
                      disabled={locked}
                      className={`voice-model-option${isSelected ? " is-selected" : ""}${
                        isSelected && visual === "ready" ? " is-active" : ""
                      }`}
                      onClick={() => void handleSelectModel(model.id)}
                    >
                      <span className="voice-model-option-text">
                        <strong>{model.label}</strong>
                        <small>{model.description}</small>
                      </span>
                      {badgeText && (
                        <span
                          className={`voice-model-badge${
                            visual === "ready"
                              ? " is-ready"
                              : visual === "loading"
                                ? " is-loading"
                                : " is-unloaded"
                          }`}
                        >
                          {badgeText}
                        </span>
                      )}
                    </button>
                  </li>
                );
              })}
            </ul>
          ) : (
            <div className="voice-model-empty">
              <strong>Nenhum modelo de voz instalado</strong>
              <p>Baixe um modelo de reconhecimento de voz nas configurações do Assistente.</p>
            </div>
          )}

          <div className="voice-model-footer">
            {visual === "ready" && (
              <button
                type="button"
                className="voice-model-footer-btn"
                disabled={locked || unloading}
                onClick={() => void handleUnload()}
              >
                {unloading ? "Descarregando…" : "Descarregar RAM"}
              </button>
            )}
            {onOpenAssistant && (
              <button
                type="button"
                className="voice-model-footer-btn is-primary"
                onClick={() => {
                  setOpen(false);
                  onOpenAssistant();
                }}
              >
                {installedModels.length > 0 ? "Gerenciar modelos" : "Baixar modelos"}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
