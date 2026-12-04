import { listen } from "@tauri-apps/api/event";
import { type CSSProperties, useEffect, useLayoutEffect, useRef, useState } from "react";
import { PulseMark } from "../Identity";
import { usePlatform } from "../platform";
import {
  ASSISTANT_STATE_EVENT,
  DICTATION_STATE_EVENT,
  assistantApi,
  formatContext,
  formatCost,
  sanitizeOverlayState,
  type DictationState,
  type OverlayState,
} from "./assistantApi";
import { MiniMarkdown } from "./MiniMarkdown";
import "./AssistantOverlay.css";

/** Pílula "ouvindo/pensando" (o backend usa o mesmo tamanho como reserva). */
export const PILL_WIDTH = 420;
export const PILL_HEIGHT = 104;
export const CARD_WIDTH = 400;
/** Pílula compacta e centralizada do ditado (proporção inspirada no Handy). */
export const DICTATION_PILL_HEIGHT = 42;
export const DICTATION_WAVE_BARS = 9;
/** Barras da onda de voz. */
export const WAVE_BARS = 12;
/** Resposta anterior resumida no topo do cartão. */
const THREAD_PREVIEW = 160;

function preview(text: string): string {
  const plain = text.replace(/[*_`#>]/g, "").replace(/\s+/g, " ").trim();
  return plain.length > THREAD_PREVIEW ? `${plain.slice(0, THREAD_PREVIEW - 1)}…` : plain;
}

const PHASE_LABEL: Record<OverlayState["phase"], string> = {
  idle: "Pronto",
  listening: "Ouvindo",
  transcribing: "Entendendo",
  thinking: "Pensando",
  answer: "Resposta",
  error: "Não deu certo",
};

/** Cartão só quando há texto para mostrar; ouvir sem transcrição é a pílula. */
export function overlayShowsCard(state: OverlayState): boolean {
  if (state.phase === "answer" || state.phase === "error") return true;
  // Conversa em andamento: o cartão continua, sem voltar à pílula.
  if (state.thread.length > 0 && state.phase !== "idle") return true;
  if (state.phase === "thinking" || state.phase === "transcribing") {
    return state.transcript.trim().length > 0 || state.chips.length > 0;
  }
  return false;
}

/**
 * Nível suavizado: sobe rápido e desce devagar, para a onda não tremer a cada
 * amostra (o processo de voz manda ~10 níveis por segundo).
 */
export function smoothLevel(previous: number, next: number): number {
  const target = Math.min(1, Math.max(0, next * 4));
  const factor = target > previous ? 0.6 : 0.25;
  return previous + (target - previous) * factor;
}

/** Fim da transcrição ao vivo (o começo sai pela esquerda). */
export function liveTail(text: string, max = 46): string {
  const t = text.trim();
  return t.length > max ? `…${t.slice(t.length - max + 1)}` : t;
}

function subtitle(state: OverlayState): string {
  const cancel = state.hotkey ? `${state.hotkey} cancela` : "toque no atalho para cancelar";
  switch (state.phase) {
    case "listening":
      return `Pode falar · ${cancel}`;
    case "transcribing":
      return "Transcrevendo no seu computador";
    case "thinking":
      return "Consultando o modelo";
    default:
      return "";
  }
}

/** Orbe com anel giratório e halo que acompanha a voz. */
function Orb({ phase, level, small }: { phase: OverlayState["phase"]; level: number; small?: boolean }) {
  return (
    <span
      className={`assistant-orb${small ? " is-small" : ""} is-${phase}`}
      style={{ "--orb-level": level.toFixed(3) } as CSSProperties}
      aria-hidden="true"
    >
      <span className="assistant-orb-halo" />
      <span className="assistant-orb-ring" />
      <span className="assistant-orb-core">
        <PulseMark animated={phase === "thinking" || phase === "transcribing"} />
      </span>
    </span>
  );
}

/** Contexto ocupado da conversa contra o teto (100 mil tokens). */
export function ContextMeter({ state }: { state: OverlayState }) {
  const ratio = Math.min(1, state.contextTokens / Math.max(1, state.contextLimit));
  const label = formatContext(state.contextTokens, state.contextLimit, state.contextEstimated);
  return (
    <span
      className={`assistant-context${ratio >= 0.8 ? " is-high" : ""}`}
      title={`Contexto da conversa: ${label}${state.compacted ? " · trocas antigas resumidas" : ""}`}
    >
      <span className="assistant-context-bar" aria-hidden="true">
        <i style={{ width: `${(ratio * 100).toFixed(1)}%` }} />
      </span>
      <span>
        {label}
        {state.compacted && " · resumida"}
      </span>
    </span>
  );
}

/**
 * Janela `assistant-overlay`: nunca recebe foco (WS_EX_NOACTIVATE no Rust).
 * Mede o próprio conteúdo e pede ao backend o tamanho exato — é esse pedido,
 * feito depois de desenhar, que mostra a janela (sem quadro antigo piscando).
 */
export function AssistantOverlay() {
  const [state, setState] = useState<OverlayState>(() => sanitizeOverlayState(null));
  const [dictation, setDictation] = useState<DictationState | null>(null);
  const [level, setLevel] = useState(0);
  const [bars, setBars] = useState<number[]>(() => Array(WAVE_BARS).fill(0));
  const [dictBars, setDictBars] = useState<number[]>(() => Array(DICTATION_WAVE_BARS).fill(0));
  const [dictAudioReady, setDictAudioReady] = useState(false);
  const [dictNoAudioHint, setDictNoAudioHint] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const lastSize = useRef("");
  const levelRef = useRef(0);
  const dictLevelRef = useRef(0);
  // Cada aparição (saindo de idle) remonta o conteúdo e repete a animação.
  const [appearance, setAppearance] = useState(0);
  const previousPhase = useRef<OverlayState["phase"]>("idle");
  // "Ver completa": a resposta inteira, sem o corte de parágrafos.
  const [expanded, setExpanded] = useState(false);
  const { os } = usePlatform();

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let unlistenDict: (() => void) | undefined;
    listen<DictationState>(DICTATION_STATE_EVENT, event => {
      const d = event.payload;
      if (!d || typeof d !== "object" || !("lastText" in d)) return;
      if (d.phase === "idle") {
        setDictation(null);
        return;
      }
      setDictation(d);
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlistenDict = cleanup;
      })
      .catch(() => undefined);
    listen<unknown>(ASSISTANT_STATE_EVENT, event => {
      const next = sanitizeOverlayState(event.payload);
      if (next.phase !== "idle") setDictation(null);
      setState(next);
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);
    assistantApi
      .overlayState()
      .then(initial => {
        if (!disposed) setState(initial);
      })
      .catch(() => undefined);
    assistantApi
      .dictationState()
      .then(initial => {
        if (!disposed && initial && typeof initial === "object" && initial.phase && initial.phase !== "idle") {
          setDictation(initial);
        }
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
      unlistenDict?.();
    };
  }, []);

  useEffect(() => {
    if (previousPhase.current === "idle" && state.phase !== "idle") {
      setAppearance(n => n + 1);
      lastSize.current = "";
      levelRef.current = 0;
      setLevel(0);
      setBars(Array(WAVE_BARS).fill(0));
    }
    previousPhase.current = state.phase;
  }, [state.phase]);

  // Reset da waveform do ditado ao iniciar nova gravação.
  const dictPhase = dictation?.phase ?? null;
  const dictLevel = dictation?.level ?? 0;
  useEffect(() => {
    if (dictPhase === "listening") {
      lastSize.current = "";
      dictLevelRef.current = 0;
      setDictAudioReady(false);
      setDictNoAudioHint(false);
      setDictBars(Array(DICTATION_WAVE_BARS).fill(0));
    } else if (dictPhase == null) {
      lastSize.current = "";
      setDictAudioReady(false);
      setDictNoAudioHint(false);
    }
  }, [dictPhase]);

  // Se ficar 6s gravando sem nenhum sinal de microfone, exibe aviso discreto
  // na própria pílula sem encerrar a gravação.
  useEffect(() => {
    if (dictPhase !== "listening" || dictAudioReady) {
      setDictNoAudioHint(false);
      return;
    }
    const timer = window.setTimeout(() => setDictNoAudioHint(true), 6000);
    return () => window.clearTimeout(timer);
  }, [dictPhase, dictAudioReady]);

  useEffect(() => {
    if (dictPhase !== "listening") return;
    if (dictLevel > 0.004) setDictAudioReady(true);
    const next = smoothLevel(dictLevelRef.current, dictLevel);
    dictLevelRef.current = next;
    setDictBars(prev => [...prev.slice(1), next]);
  }, [dictLevel, dictPhase]);

  // Nível de voz suavizado + histórico curto para a onda (buffer em ref).
  useEffect(() => {
    if (state.phase !== "listening") return;
    const next = smoothLevel(levelRef.current, state.level);
    levelRef.current = next;
    setLevel(next);
    setBars(prev => [...prev.slice(1), next]);
  }, [state.level, state.phase]);

  // Outra resposta chegou: volta ao resumo.
  useEffect(() => {
    setExpanded(false);
  }, [state.fullDisplay]);

  const card = overlayShowsCard(state);
  // A pílula depende do recorte da janela que só o Windows faz (SetWindowRgn).
  // Fora dele o estado curto é um cartão compacto, com o mesmo cabeçalho,
  // largura e fundo do cartão completo.
  const compact = !card && os !== "windows";
  const canExpand = state.phase === "answer" && state.fullDisplay.length > state.display.length;

  useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    if (dictation && dictation.phase !== "idle") {
      const width =
        dictation.phase === "transcribing" || dictation.phase === "polishing"
          ? 216
          : dictation.phase === "error"
            ? 272
            : dictation.phase === "listening" && dictNoAudioHint
              ? 224
              : 176;
      const height = DICTATION_PILL_HEIGHT;
      const key = `dict:${width}x${height}`;
      if (key === lastSize.current) return;
      lastSize.current = key;
      const frame = requestAnimationFrame(() => {
        void assistantApi.overlayResize(width, height, true, true).catch(() => undefined);
      });
      return () => cancelAnimationFrame(frame);
    }
    if (state.phase === "idle") return;
    let frame = 0;
    const report = () => {
      const pill = !card && !compact;
      const width = pill ? PILL_WIDTH : CARD_WIDTH;
      const height = pill ? PILL_HEIGHT : Math.ceil(root.scrollHeight);
      const key = `${width}x${height}`;
      if (key === lastSize.current) return;
      lastSize.current = key;
      void assistantApi.overlayResize(width, height, pill, false).catch(() => undefined);
    };
    // Dois quadros: garante que o WebView pintou o estado novo antes de a
    // janela aparecer ou mudar de tamanho.
    frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(report);
    });
    if (typeof ResizeObserver === "undefined") return () => cancelAnimationFrame(frame);
    const observer = new ResizeObserver(report);
    observer.observe(root);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [card, compact, dictation, dictNoAudioHint, state.phase, appearance]);

  if (dictation && dictation.phase !== "idle") {
    const working = dictation.phase === "transcribing" || dictation.phase === "polishing";
    const workLabel = dictation.phase === "polishing" ? "Polindo…" : "Transcrevendo…";
    const isError = dictation.phase === "error";
    const isDone = dictation.phase === "done";
    return (
      <div
        ref={rootRef}
        className={`dictation-pill is-${dictation.phase}`}
        role="status"
        aria-live="polite"
        aria-label={`Ditado: ${dictation.phase}`}
      >
        <div className="dictation-pill-l">
          {working ? (
            <span className="dictation-spinner" aria-hidden="true" />
          ) : (
            <span
              className={`dictation-dot${dictation.phase === "listening" ? (dictNoAudioHint ? " is-warn" : dictAudioReady ? " is-ready" : " is-arming") : ""}${isDone ? " is-done" : ""}${isError ? " is-error" : ""}`}
              aria-hidden="true"
            />
          )}
        </div>

        <div className="dictation-pill-c">
          {dictation.phase === "listening" &&
            (dictNoAudioHint ? (
              <span className="dictation-label is-warn">Sem áudio detectado</span>
            ) : (
              <span className={`dictation-wave${dictAudioReady ? " is-ready" : " is-arming"}`} aria-hidden="true">
                {dictBars.map((b, i) => (
                  <i
                    key={i}
                    style={{
                      height: `${Math.max(3, Math.min(18, 3 + Math.pow(b, 0.7) * 15)).toFixed(1)}px`,
                      "--i": i,
                    } as CSSProperties}
                  />
                ))}
              </span>
            ))}
          {working && <span className="dictation-label">{workLabel}</span>}
          {isDone && <span className="dictation-label">Colado</span>}
          {isError && (
            <span className="dictation-label is-error" title={dictation.lastError ?? undefined}>
              {dictation.lastError || "Falha no ditado"}
            </span>
          )}
        </div>

        <div className="dictation-pill-r">
          {!isDone && (
            <button
              type="button"
              className="dictation-cancel"
              aria-label="Cancelar ditado"
              title="Cancelar ditado"
              onClick={() => void assistantApi.dictationCancel().catch(() => undefined)}
            >
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path
                  d="M4 4 L12 12 M12 4 L4 12"
                  stroke="currentColor"
                  strokeWidth="1.7"
                  strokeLinecap="round"
                />
              </svg>
            </button>
          )}
        </div>
      </div>
    );
  }

  if (state.phase === "idle") {
    return <div ref={rootRef} className="assistant-overlay-idle" aria-hidden="true" />;
  }

  if (compact) {
    return (
      <div
        key={appearance}
        ref={rootRef}
        className={`assistant-card is-compact is-${state.phase}`}
        role="status"
        aria-live="polite"
        aria-label={`Pulse Assistente: ${PHASE_LABEL[state.phase]}`}
      >
        <header className="assistant-card-head">
          <Orb phase={state.phase} level={level} small />
          <div className="assistant-card-title assistant-compact-text">
            <strong>
              {PHASE_LABEL[state.phase]}
              <span className="assistant-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
            </strong>
            {state.phase === "listening" && state.transcript ? (
              <span className="assistant-pill-live" title={state.transcript}>
                {liveTail(state.transcript)}
              </span>
            ) : (
              <span>{subtitle(state)}</span>
            )}
          </div>
          <span className={`assistant-wave is-${state.phase}`} aria-hidden="true">
            {bars.map((b, i) => (
              <i key={i} style={{ "--bar": Math.max(0.12, b).toFixed(3), "--i": i } as CSSProperties} />
            ))}
          </span>
        </header>
      </div>
    );
  }

  if (!card) {
    return (
      <div
        key={appearance}
        ref={rootRef}
        className={`assistant-pill is-${state.phase}`}
        role="status"
        aria-live="polite"
        aria-label={`Pulse Assistente: ${PHASE_LABEL[state.phase]}`}
      >
        <Orb phase={state.phase} level={level} />
        <div className="assistant-pill-text">
          <strong>
            {PHASE_LABEL[state.phase]}
            <span className="assistant-dots" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
          </strong>
          {state.phase === "listening" && state.transcript ? (
            <span className="assistant-pill-live" title={state.transcript}>
              {liveTail(state.transcript)}
            </span>
          ) : (
            <span>{subtitle(state)}</span>
          )}
        </div>
        <span className={`assistant-wave is-${state.phase}`} aria-hidden="true">
          {bars.map((b, i) => (
            <i key={i} style={{ "--bar": Math.max(0.12, b).toFixed(3), "--i": i } as CSSProperties} />
          ))}
        </span>
      </div>
    );
  }

  return (
    <div
      key={appearance}
      ref={rootRef}
      className={`assistant-card is-${state.phase}`}
      role="dialog"
      aria-label="Pulse Assistente"
    >
      <header className="assistant-card-head">
        <Orb phase={state.phase} level={0} small />
        <div className="assistant-card-title">
          <strong>{PHASE_LABEL[state.phase]}</strong>
          {state.speaking && <span className="assistant-card-tag">FALANDO</span>}
        </div>
        {(state.thread.length > 0 || state.contextTokens > 0) && (
          <button
            type="button"
            className="assistant-card-new"
            title="Começar uma conversa nova (ou diga “nova conversa”)"
            onClick={() => void assistantApi.newConversation().catch(() => undefined)}
          >
            Nova conversa
          </button>
        )}
        <button
          type="button"
          className="assistant-card-close"
          aria-label="Fechar"
          title="Fechar"
          onClick={() => void assistantApi.overlayDismiss().catch(() => undefined)}
        >
          ✕
        </button>
      </header>

      {state.thread.length > 0 && (
        <ol className="assistant-card-thread" aria-label="Conversa até aqui">
          {state.thread.map((turn, i) => (
            <li key={i}>
              <span className="assistant-thread-q">“{turn.question}”</span>
              <span className="assistant-thread-a">{preview(turn.answer)}</span>
            </li>
          ))}
        </ol>
      )}

      {state.phase === "listening" && (
        <div className="assistant-card-listening" role="status">
          <span className="assistant-wave is-listening" aria-hidden="true">
            {bars.map((b, i) => (
              <i key={i} style={{ "--bar": Math.max(0.12, b).toFixed(3), "--i": i } as CSSProperties} />
            ))}
          </span>
          <span>{state.followUp ? "Pode continuar falando…" : "Ouvindo…"}</span>
        </div>
      )}

      {state.transcript && (
        <p className="assistant-card-question" title="O que eu entendi">
          “{state.transcript}”
        </p>
      )}

      {state.chips.length > 0 && (
        <ul className="assistant-card-chips" aria-label="Ações executadas">
          {state.chips.map((chip, i) => (
            <li key={`${chip}-${i}`}>{chip}</li>
          ))}
        </ul>
      )}

      {state.phase === "error" && state.error && (
        <p className="assistant-card-error" role="alert">
          {state.error}
        </p>
      )}

      {(state.phase === "thinking" || state.phase === "transcribing") && (
        <span className="assistant-card-shimmer" aria-hidden="true" />
      )}

      {state.phase === "answer" && state.display && (
        <div className={`assistant-card-body${expanded ? " is-expanded" : ""}`}>
          <MiniMarkdown className="assistant-card-answer" text={expanded ? state.fullDisplay : state.display} />
        </div>
      )}

      {(state.phase === "answer" || state.note) && (
        <footer className="assistant-card-foot">
          <span className="assistant-card-meta">
            {state.costUsd != null ? formatCost(state.costUsd) : "Custo indisponível"}
            {state.truncated && " · resposta resumida"}
          </span>
          {canExpand && (
            <button
              type="button"
              className="assistant-card-expand"
              aria-expanded={expanded}
              onClick={() => setExpanded(v => !v)}
            >
              {expanded ? "Resumir" : "Ver completa"}
            </button>
          )}
          {state.contextTokens > 0 && <ContextMeter state={state} />}
          {state.note && (
            <button
              type="button"
              className="assistant-card-btn"
              onClick={() => void assistantApi.openNote(state.note ?? "").catch(() => undefined)}
            >
              Abrir no Obsidian
            </button>
          )}
        </footer>
      )}
    </div>
  );
}
