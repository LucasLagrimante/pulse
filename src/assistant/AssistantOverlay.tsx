import { listen } from "@tauri-apps/api/event";
import { type CSSProperties, useEffect, useLayoutEffect, useRef, useState } from "react";
import { PulseMark } from "../Identity";
import { usePlatform } from "../platform";
import {
  ASSISTANT_STATE_EVENT,
  DICTATION_STATE_EVENT,
  MEETING_STATE_EVENT,
  assistantApi,
  formatContext,
  formatCost,
  sanitizeOverlayState,
  type DictationState,
  type MeetingStatus,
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
/** Tempo contínuo sem áudio acima do limiar até exibir o aviso no overlay. */
export const SILENCE_ALERT_MS = 30_000;
/** Largura do cartão flutuante de reunião (encerrar / pós-reunião). */
export const MEETING_CARD_WIDTH = 340;
/** Barras da onda de voz. */
export const WAVE_BARS = 12;

function fmtMeetingTime(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** Bip discreto (Web Audio) tocado uma vez por trecho silencioso de 30s. */
function playSilenceCue(): void {
  try {
    const AudioCtx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(520, ctx.currentTime);
    osc.frequency.exponentialRampToValueAtTime(380, ctx.currentTime + 0.14);
    gain.gain.setValueAtTime(0.0001, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.06, ctx.currentTime + 0.02);
    gain.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 0.16);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 0.17);
    window.setTimeout(() => void ctx.close().catch(() => undefined), 250);
  } catch {
    // Sem áudio disponível no ambiente de teste ou WebView restrito.
  }
}

const MEETING_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <circle cx="5.5" cy="5" r="2.2" fill="currentColor" />
    <circle cx="11" cy="5.5" r="1.8" fill="currentColor" opacity="0.7" />
    <path d="M1.5 13 C1.5 10.2 3.3 8.8 5.5 8.8 C7.7 8.8 9.5 10.2 9.5 13 Z" fill="currentColor" />
    <path
      d="M10 13 C10 11.4 9.6 10.2 8.9 9.5 C9.5 9.2 10.2 9 11 9 C12.9 9 14.5 10.3 14.5 13 Z"
      fill="currentColor"
      opacity="0.7"
    />
  </svg>
);

const CLOSE_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M4 4 L12 12 M12 4 L4 12" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
  </svg>
);

const STOP_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <rect x="4" y="4" width="8" height="8" rx="1.5" fill="currentColor" />
  </svg>
);

const CHECK_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path
      d="M3.5 8.5 L6.5 11.5 L12.5 4.5"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      fill="none"
    />
  </svg>
);

const SPARK_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M8 1.5 L9.4 6.6 L14.5 8 L9.4 9.4 L8 14.5 L6.6 9.4 L1.5 8 L6.6 6.6 Z" fill="currentColor" />
  </svg>
);

const COPY_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <rect x="5.5" y="5.5" width="8" height="8" rx="1.6" stroke="currentColor" strokeWidth="1.5" fill="none" />
    <path
      d="M10.5 3.5 V3.2 C10.5 2.5 10 2 9.3 2 H3.7 C3 2 2.5 2.5 2.5 3.2 V8.8 C2.5 9.5 3 10 3.7 10 H4"
      stroke="currentColor"
      strokeWidth="1.5"
      fill="none"
    />
  </svg>
);

const FOLDER_ICON = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path
      d="M2 4.5 C2 3.7 2.6 3 3.4 3 H6.2 L7.6 4.5 H12.6 C13.4 4.5 14 5.2 14 6 V11.6 C14 12.4 13.4 13 12.6 13 H3.4 C2.6 13 2 12.4 2 11.6 Z"
      fill="currentColor"
    />
  </svg>
);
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
  const [meeting, setMeeting] = useState<MeetingStatus | null>(null);
  const [meetingElapsed, setMeetingElapsed] = useState(0);
  const [meetingParticipants, setMeetingParticipants] = useState("");
  const [meetingCopied, setMeetingCopied] = useState(false);
  const [level, setLevel] = useState(0);
  const [bars, setBars] = useState<number[]>(() => Array(WAVE_BARS).fill(0));
  const [dictBars, setDictBars] = useState<number[]>(() => Array(DICTATION_WAVE_BARS).fill(0));
  const [dictAudioReady, setDictAudioReady] = useState(false);
  const [silenceAlert, setSilenceAlert] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const participantsRef = useRef<HTMLInputElement | null>(null);
  const keyboardRef = useRef(false);
  const loadedCardNameRef = useRef("");
  const lastAudioAtRef = useRef(Date.now());
  const lastSize = useRef("");
  const levelRef = useRef(0);
  const dictLevelRef = useRef(0);
  // Cada aparição (saindo de idle) remonta o conteúdo e repete a animação.
  const [appearance, setAppearance] = useState(0);
  const previousPhase = useRef<OverlayState["phase"]>("idle");
  // "Ver completa": a resposta inteira, sem o corte de parágrafos.
  const [expanded, setExpanded] = useState(false);
  const { os } = usePlatform();

  // No Linux a janela é transparente e a curva vem do CSS (não há recorte do
  // DWM): marca o SO no <html> para o AssistantOverlay.css arredondar.
  useEffect(() => {
    document.documentElement.dataset.os = os;
  }, [os]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let unlistenDict: (() => void) | undefined;
    let unlistenMeet: (() => void) | undefined;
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
    listen<MeetingStatus>(MEETING_STATE_EVENT, event => {
      const m = event.payload;
      if (!m || typeof m !== "object" || !("phase" in m)) return;
      setMeeting(m);
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlistenMeet = cleanup;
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
    assistantApi
      .meetingStatus()
      .then(initial => {
        if (!disposed && initial && typeof initial === "object" && "phase" in initial) {
          setMeeting(initial);
        }
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
      unlistenDict?.();
      unlistenMeet?.();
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

  // Reset da waveform ao iniciar nova gravação (ditado ou reunião).
  const dictPhase = dictation?.phase ?? null;
  const dictLevel = dictation?.level ?? 0;
  const meetingPhase = meeting?.phase ?? "idle";
  const meetingActive = meetingPhase === "recording" || meetingPhase === "stopmenu";
  const meetingAudioLevel = Math.max(meeting?.micLevel ?? 0, meeting?.systemLevel ?? 0);
  const meetingOverlayMode:
    | null
    | "invite"
    | "recording"
    | "stopmenu"
    | "finishing"
    | "done"
    | "summarizing"
    | "summarized" =
    meeting && meeting.phase !== "idle"
      ? meeting.phase
      : meeting?.inviteVisible && meeting.detectedCall
        ? "invite"
        : null;

  useEffect(() => {
    if (dictPhase === "listening") {
      lastSize.current = "";
      dictLevelRef.current = 0;
      lastAudioAtRef.current = Date.now();
      setDictAudioReady(false);
      setSilenceAlert(false);
      setDictBars(Array(DICTATION_WAVE_BARS).fill(0));
    } else if (dictPhase == null) {
      lastSize.current = "";
      setDictAudioReady(false);
    }
  }, [dictPhase]);

  // Sincroniza cronômetro da reunião (congela no stopmenu; retoma o tempo real ao voltar).
  const meetingElapsedSecs = meeting?.elapsedSecs ?? null;
  useEffect(() => {
    if (meetingPhase === "recording" && meetingElapsedSecs != null) {
      setMeetingElapsed(meetingElapsedSecs);
    }
  }, [meetingPhase, meetingElapsedSecs]);

  useEffect(() => {
    if (meetingPhase !== "recording") return;
    const id = window.setInterval(() => setMeetingElapsed(e => e + 1), 1000);
    return () => window.clearInterval(id);
  }, [meetingPhase]);

  // Reseta participantes ao iniciar nova reunião e carrega nomes salvos ao abrir cartão pós-reunião.
  useEffect(() => {
    if (meetingPhase === "recording" && meeting?.name && loadedCardNameRef.current !== meeting.name) {
      loadedCardNameRef.current = meeting.name;
      setMeetingParticipants("");
      setMeetingCopied(false);
      lastAudioAtRef.current = Date.now();
      setSilenceAlert(false);
    }
    const cardName = meeting?.overlayCardName ?? "";
    if ((meetingPhase === "done" || meetingPhase === "summarized") && cardName && loadedCardNameRef.current !== cardName) {
      loadedCardNameRef.current = cardName;
      setMeetingCopied(false);
      void assistantApi
        .meetingGetParticipants(cardName)
        .then(names => {
          if (Array.isArray(names) && names.length > 0) {
            setMeetingParticipants(names.join(", "));
          }
        })
        .catch(() => undefined);
    }
  }, [meetingPhase, meeting?.name, meeting?.overlayCardName]);

  // Devolve o foco de teclado assim que o campo de participantes sai de tela.
  useEffect(() => {
    if (meetingOverlayMode === "stopmenu" || meetingOverlayMode === "done") return;
    if (keyboardRef.current) {
      keyboardRef.current = false;
      void assistantApi.overlaySetKeyboard(false).catch(() => undefined);
    }
  }, [meetingOverlayMode]);

  // Aviso de silêncio ao vivo (30s contínuos sem áudio, tanto em ditado quanto em reunião).
  const capturingAudio = dictPhase === "listening" || meetingActive;
  useEffect(() => {
    if (!capturingAudio) {
      setSilenceAlert(false);
      return;
    }
    lastAudioAtRef.current = Date.now();
    const id = window.setInterval(() => {
      if (Date.now() - lastAudioAtRef.current < SILENCE_ALERT_MS) return;
      setSilenceAlert(was => {
        if (!was) playSilenceCue();
        return true;
      });
    }, 1000);
    return () => window.clearInterval(id);
  }, [capturingAudio]);

  useEffect(() => {
    if (dictPhase !== "listening") return;
    if (dictLevel > 0.004) {
      setDictAudioReady(true);
      lastAudioAtRef.current = Date.now();
      setSilenceAlert(false);
    }
    const next = smoothLevel(dictLevelRef.current, dictLevel);
    dictLevelRef.current = next;
    setDictBars(prev => [...prev.slice(1), next]);
  }, [dictLevel, dictPhase]);

  useEffect(() => {
    if (!meetingActive) return;
    if (meetingAudioLevel > 0.008) {
      lastAudioAtRef.current = Date.now();
      setSilenceAlert(false);
    }
    const next = smoothLevel(dictLevelRef.current, meetingAudioLevel);
    dictLevelRef.current = next;
    setDictBars(prev => [...prev.slice(1), next]);
  }, [meetingAudioLevel, meetingActive]);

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
            : dictation.phase === "listening" && silenceAlert
              ? 268
              : 204;
      const height = DICTATION_PILL_HEIGHT;
      const key = `dict:${width}x${height}`;
      if (key === lastSize.current) return;
      lastSize.current = key;
      const frame = requestAnimationFrame(() => {
        void assistantApi.overlayResize(width, height, true, true).catch(() => undefined);
      });
      return () => cancelAnimationFrame(frame);
    }
    if (meetingOverlayMode) {
      const isPill =
        meetingOverlayMode === "invite" ||
        meetingOverlayMode === "recording" ||
        meetingOverlayMode === "finishing" ||
        meetingOverlayMode === "summarizing";
      if (isPill) {
        const width =
          meetingOverlayMode === "invite"
            ? 340
            : meetingOverlayMode === "recording"
              ? silenceAlert
                ? 288
                : 224
              : 268;
        const height = meetingOverlayMode === "invite" ? 48 : DICTATION_PILL_HEIGHT;
        const key = `meet:${meetingOverlayMode}:${width}x${height}`;
        if (key === lastSize.current) return;
        lastSize.current = key;
        const frame = requestAnimationFrame(() => {
          void assistantApi.overlayResize(width, height, true, true).catch(() => undefined);
        });
        return () => cancelAnimationFrame(frame);
      }
      // Cartões de reunião (stopmenu, done, summarized): altura medida do conteúdo.
      let frame = 0;
      const report = () => {
        const width = MEETING_CARD_WIDTH;
        const height = Math.max(96, Math.ceil(root.scrollHeight));
        const key = `meetcard:${meetingOverlayMode}:${width}x${height}`;
        if (key === lastSize.current) return;
        lastSize.current = key;
        void assistantApi.overlayResize(width, height, false, true).catch(() => undefined);
      };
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
  }, [card, compact, dictation, meetingOverlayMode, silenceAlert, state.phase, appearance]);

  const participantsInput = (onSubmit: () => void) => (
    <input
      ref={participantsRef}
      type="text"
      className="meeting-ov-input"
      value={meetingParticipants}
      placeholder="Participantes (seu nome primeiro)"
      title="Nomes separados por vírgula, o seu primeiro. A IA usa os nomes no resumo e na ata."
      aria-label="Participantes da reunião"
      spellCheck={false}
      autoComplete="off"
      onChange={e => setMeetingParticipants(e.target.value)}
      onPointerDown={() => {
        if (keyboardRef.current) return;
        keyboardRef.current = true;
        void assistantApi
          .overlaySetKeyboard(true)
          .then(() => participantsRef.current?.focus())
          .catch(() => undefined);
      }}
      onBlur={() => {
        if (!keyboardRef.current) return;
        keyboardRef.current = false;
        void assistantApi.overlaySetKeyboard(false).catch(() => undefined);
      }}
      onKeyDown={e => {
        if (e.key === "Enter") onSubmit();
        else if (e.key === "Escape") participantsRef.current?.blur();
      }}
    />
  );

  if (dictation && dictation.phase !== "idle") {
    const working = dictation.phase === "transcribing" || dictation.phase === "polishing";
    const workLabel = dictation.phase === "polishing" ? "Polindo…" : "Transcrevendo…";
    const isError = dictation.phase === "error";
    const isDone = dictation.phase === "done";
    const callSuggested = Boolean(meeting?.detectedCall);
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
              className={`dictation-dot${dictation.phase === "listening" ? (silenceAlert ? " is-warn" : dictAudioReady ? " is-ready" : " is-arming") : ""}${isDone ? " is-done" : ""}${isError ? " is-error" : ""}`}
              aria-hidden="true"
            />
          )}
        </div>

        <div className="dictation-pill-c">
          {dictation.phase === "listening" &&
            (silenceAlert ? (
              <span
                className="dictation-label is-warn"
                title="Nenhum áudio foi captado há bastante tempo. Você está aí?"
              >
                Sem áudio… você está aí?
              </span>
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
          {dictation.phase === "listening" && (
            <button
              type="button"
              className={`dictation-action-btn${callSuggested ? " is-suggest" : ""}`}
              aria-label="Trocar para reunião"
              title={callSuggested ? "Chamada detectada: trocar para reunião" : "Trocar para reunião"}
              onClick={() => void assistantApi.meetingConvertFromDictation().catch(() => undefined)}
            >
              {MEETING_ICON}
            </button>
          )}
          {!isDone && (
            <button
              type="button"
              className="dictation-cancel"
              aria-label="Cancelar ditado"
              title="Cancelar ditado"
              onClick={() => void assistantApi.dictationCancel().catch(() => undefined)}
            >
              {CLOSE_ICON}
            </button>
          )}
        </div>
      </div>
    );
  }

  if (meetingOverlayMode && meeting) {
    if (meetingOverlayMode === "invite") {
      return (
        <div ref={rootRef} className="meeting-ov-pill is-invite" role="status" aria-live="polite">
          <span className="meeting-ov-live-icon">{MEETING_ICON}</span>
          <span className="meeting-ov-invite-label" title={`Chamada no ${meeting.detectedCall}: transcrever a reunião?`}>
            Chamada no {meeting.detectedCall}: transcrever?
          </span>
          <button
            type="button"
            className="meeting-ov-btn is-primary"
            onClick={() => void assistantApi.meetingStart().catch(() => undefined)}
          >
            Transcrever
          </button>
          <button
            type="button"
            className="dictation-cancel"
            aria-label="Dispensar"
            title="Dispensar"
            onClick={() => void assistantApi.meetingDismissOverlay().catch(() => undefined)}
          >
            {CLOSE_ICON}
          </button>
        </div>
      );
    }

    if (meetingOverlayMode === "recording") {
      return (
        <div ref={rootRef} className="dictation-pill is-meeting" role="status" aria-live="polite" aria-label="Gravando reunião">
          <div className="dictation-pill-l">
            <span className="meeting-ov-live-icon">{MEETING_ICON}</span>
          </div>
          <div className="dictation-pill-c">
            {silenceAlert ? (
              <span
                className="dictation-label is-warn"
                title="Nenhum áudio foi captado há bastante tempo. Você está aí?"
              >
                Sem áudio… você está aí?
              </span>
            ) : (
              <span className="dictation-wave is-ready" aria-hidden="true">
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
            )}
          </div>
          <div className="dictation-pill-r">
            <span className="meeting-ov-timer">{fmtMeetingTime(meetingElapsed)}</span>
            <button
              type="button"
              className="dictation-cancel is-stop"
              aria-label="Encerrar reunião"
              title="Encerrar reunião"
              onClick={() => void assistantApi.meetingShowStopMenu(true).catch(() => undefined)}
            >
              {STOP_ICON}
            </button>
          </div>
        </div>
      );
    }

    if (meetingOverlayMode === "stopmenu") {
      const stopWith = (action: "summarize" | "transcribe" | "nothing") => {
        const trimmed = meetingParticipants.trim();
        void assistantApi.meetingStop(action, trimmed || null).catch(() => undefined);
      };
      return (
        <div ref={rootRef} className="meeting-ov-card is-stopmenu" role="dialog" aria-label="Encerrar reunião">
          <header className="meeting-ov-head">
            <span className="meeting-ov-badge is-live">{MEETING_ICON}</span>
            <div className="meeting-ov-title-group">
              <strong>Encerrar reunião</strong>
              <span>{fmtMeetingTime(meetingElapsed)} gravados</span>
            </div>
            <button
              type="button"
              className="dictation-cancel"
              aria-label="Continuar gravando"
              title="Continuar gravando"
              onClick={() => void assistantApi.meetingShowStopMenu(false).catch(() => undefined)}
            >
              {CLOSE_ICON}
            </button>
          </header>
          <div className="meeting-ov-options">
            {participantsInput(() => stopWith("summarize"))}
            <button type="button" className="meeting-ov-opt is-primary" onClick={() => stopWith("summarize")}>
              {SPARK_ICON}
              <span>Finalizar, transcrever e resumir</span>
            </button>
            <button type="button" className="meeting-ov-opt" onClick={() => stopWith("transcribe")}>
              {CHECK_ICON}
              <span>Finalizar e transcrever</span>
            </button>
            <button
              type="button"
              className="meeting-ov-opt is-plain"
              title="Áudio e transcrição ao vivo ficam salvos; finalize depois pelo histórico"
              onClick={() => stopWith("nothing")}
            >
              {STOP_ICON}
              <span>Encerrar sem fazer nada</span>
            </button>
          </div>
        </div>
      );
    }

    if (meetingOverlayMode === "finishing" || meetingOverlayMode === "summarizing") {
      const baseLabel =
        meetingOverlayMode === "finishing" ? "Finalizando a transcrição…" : "Gerando resumo e ata…";
      const stepSuffix = meeting.overlayChained
        ? meetingOverlayMode === "finishing"
          ? " · 1/2"
          : " · 2/2"
        : "";
      return (
        <div ref={rootRef} className="dictation-pill is-working" role="status" aria-live="polite">
          <div className="dictation-pill-l">
            <span className="dictation-spinner" aria-hidden="true" />
          </div>
          <div className="dictation-pill-c">
            <span className="dictation-label">
              {baseLabel}
              {stepSuffix}
            </span>
          </div>
          <div className="dictation-pill-r" />
        </div>
      );
    }

    if (meetingOverlayMode === "done" || meetingOverlayMode === "summarized") {
      const isDone = meetingOverlayMode === "done";
      const cardName = meeting.overlayCardName ?? "";
      const triggerSummarize = () => {
        if (!cardName) return;
        const trimmed = meetingParticipants.trim();
        void assistantApi.meetingSummarize(cardName, trimmed || null).catch(() => undefined);
      };
      const copySummary = async () => {
        if (!cardName) return;
        try {
          const text = await assistantApi.meetingReadSummary(cardName);
          await navigator.clipboard.writeText(text);
          setMeetingCopied(true);
          window.setTimeout(() => setMeetingCopied(false), 1600);
        } catch {
          // Erro silencioso se clipboard indisponível.
        }
      };
      return (
        <div ref={rootRef} className="meeting-ov-card is-result" role="dialog" aria-label="Resultado da reunião">
          <header className="meeting-ov-head">
            <span className="meeting-ov-badge is-done">{CHECK_ICON}</span>
            <div className="meeting-ov-title-group">
              <strong>{isDone ? "Transcrição finalizada" : "Resumo e ata prontos"}</strong>
              {meeting.overlayCardNote && (
                <span title={meeting.overlayCardNote}>{meeting.overlayCardNote}</span>
              )}
            </div>
            <button
              type="button"
              className="dictation-cancel"
              aria-label="Fechar"
              title="Fechar"
              onClick={() => void assistantApi.meetingDismissOverlay().catch(() => undefined)}
            >
              {CLOSE_ICON}
            </button>
          </header>
          {isDone && <div className="meeting-ov-field">{participantsInput(triggerSummarize)}</div>}
          <div className="meeting-ov-actions">
            {isDone ? (
              <button type="button" className="meeting-ov-btn is-primary" onClick={triggerSummarize}>
                {SPARK_ICON}
                <span>Resumir com IA</span>
              </button>
            ) : (
              <button type="button" className="meeting-ov-btn is-primary" onClick={() => void copySummary()}>
                {meetingCopied ? CHECK_ICON : COPY_ICON}
                <span>{meetingCopied ? "Copiado" : "Copiar resumo"}</span>
              </button>
            )}
            <button
              type="button"
              className="meeting-ov-btn"
              onClick={() => cardName && void assistantApi.meetingOpenFolder(cardName).catch(() => undefined)}
            >
              {FOLDER_ICON}
              <span>Abrir pasta</span>
            </button>
          </div>
        </div>
      );
    }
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
