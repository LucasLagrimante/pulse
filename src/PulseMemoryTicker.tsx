import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import "./PulseMemoryTicker.css";

export type PulseMemorySegment = {
  id: string;
  label: string;
  processName: string;
  processCount: number;
  memoryBytes: number;
  memoryMb: number;
  sharePercent: number;
  tone: string;
};

export type PulseOwnProcess = {
  pid: number;
  name: string;
  category: string;
  categoryLabel: string;
  memoryBytes: number;
  memoryMb: number;
  sharePercent: number;
};

export type PulseSelfMemory = {
  totalBytes: number;
  totalMb: number;
  processCount: number;
  status: "optimal" | "moderate" | "heavy" | "unavailable" | string;
  budgetMb: number;
  segments: PulseMemorySegment[];
  processes: PulseOwnProcess[];
  unavailableReason: string | null;
  collectedAtUnixMs: number;
};

const POLL_INTERVAL_MS = 5_000;

const MB_FORMATTER = new Intl.NumberFormat("pt-BR", {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

const PCT_FORMATTER = new Intl.NumberFormat("pt-BR", {
  minimumFractionDigits: 0,
  maximumFractionDigits: 0,
});

export function formatMemoryMb(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || Number.isNaN(value)) {
    return "Indisponível";
  }
  if (value >= 1024) {
    return `${MB_FORMATTER.format(value / 1024)} GB`;
  }
  return `${MB_FORMATTER.format(value)} MB`;
}

export function formatSharePercent(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || Number.isNaN(value)) {
    return "—";
  }
  return `${PCT_FORMATTER.format(value)}%`;
}

function statusMeta(status: string): { label: string; className: string } {
  switch (status) {
    case "optimal":
      return { label: "Otimizado", className: "is-optimal" };
    case "moderate":
      return { label: "Moderado", className: "is-moderate" };
    case "heavy":
      return { label: "Alto", className: "is-heavy" };
    default:
      return { label: "Indisponível", className: "is-unavailable" };
  }
}

function toneClass(tone: string): string {
  switch (tone) {
    case "accent":
      return "tone-accent";
    case "secondary":
      return "tone-secondary";
    case "warning":
      return "tone-warning";
    case "success":
      return "tone-success";
    default:
      return "tone-muted";
  }
}

export function PulseMemoryTicker() {
  const [data, setData] = useState<PulseSelfMemory | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [unloading, setUnloading] = useState(false);
  const [hoveredId, setHoveredId] = useState<string | null>(null);

  const fetchMemory = useCallback(async () => {
    try {
      const snapshot = await invoke<PulseSelfMemory>("get_pulse_self_memory");
      if (
        snapshot &&
        typeof snapshot === "object" &&
        Array.isArray(snapshot.segments) &&
        Array.isArray(snapshot.processes) &&
        typeof snapshot.status === "string"
      ) {
        setData(snapshot);
      }
    } catch {
      // Ambiente sem runtime Tauri (ex.: testes ou preview web): mantém estado silencioso.
    }
  }, []);

  useEffect(() => {
    let active = true;
    const poll = () => {
      if (!active) return;
      if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
      void fetchMemory();
    };

    poll();
    const timer = window.setInterval(poll, POLL_INTERVAL_MS);
    const onVisibility = () => {
      if (document.visibilityState === "visible") {
        poll();
      }
    };
    document.addEventListener("visibilitychange", onVisibility);

    return () => {
      active = false;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [fetchMemory]);

  const handleUnloadVoice = useCallback(async () => {
    setUnloading(true);
    try {
      await invoke<boolean>("assistant_unload_memory");
      window.setTimeout(() => {
        void fetchMemory();
        setUnloading(false);
      }, 450);
    } catch {
      setUnloading(false);
    }
  }, [fetchMemory]);

  if (!data) {
    return null;
  }

  const unavailable = data.status === "unavailable" || data.unavailableReason != null;
  const badge = statusMeta(data.status);
  const hasAssistantHost = data.segments.some(seg => seg.id === "assistant_host");

  return (
    <section
      className={`pulse-mem-ticker${expanded ? " is-expanded" : ""}`}
      aria-label="Consumo próprio de memória RAM do Pulse"
    >
      {expanded && (
        <div className="pulse-mem-drawer" role="region" aria-label="Detalhamento por processo do Pulse">
          <div className="pulse-mem-drawer-head">
            <div>
              <strong>Processos do Pulse ({data.processCount})</strong>
              <span className="pulse-mem-drawer-sub">
                {unavailable
                  ? data.unavailableReason
                  : `Total em memória: ${formatMemoryMb(data.totalMb)} · referência leve ≤ ${formatMemoryMb(data.budgetMb)}`}
              </span>
            </div>
            <div className="pulse-mem-drawer-actions">
              {hasAssistantHost && (
                <button
                  type="button"
                  className="pulse-mem-action-btn"
                  onClick={() => void handleUnloadVoice()}
                  disabled={unloading}
                >
                  {unloading ? "Liberando…" : "Liberar RAM da voz"}
                </button>
              )}
              <button
                type="button"
                className="pulse-mem-action-btn"
                onClick={() => void fetchMemory()}
              >
                Atualizar
              </button>
            </div>
          </div>

          {!unavailable && data.processes.length > 0 && (
            <div className="pulse-mem-proc-list">
              {data.processes.map(proc => (
                <div key={proc.pid} className="pulse-mem-proc-row">
                  <span className="pulse-mem-proc-name">
                    <span
                      className={`pulse-mem-dot ${toneClass(
                        data.segments.find(s => s.id === proc.category)?.tone ?? "muted",
                      )}`}
                      aria-hidden="true"
                    />
                    <strong>{proc.name}</strong>
                    <small className="pulse-mem-proc-cat">{proc.categoryLabel}</small>
                  </span>
                  <span className="pulse-mem-proc-meta">
                    <span className="pulse-mem-proc-pid">PID {proc.pid}</span>
                    <span className="pulse-mem-proc-val">{formatMemoryMb(proc.memoryMb)}</span>
                    <span className="pulse-mem-proc-pct">{formatSharePercent(proc.sharePercent)}</span>
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      <div className="pulse-mem-bar-row">
        <button
          type="button"
          className="pulse-mem-summary-btn"
          onClick={() => setExpanded(prev => !prev)}
          aria-expanded={expanded}
          title="Ver detalhes de memória de cada processo do Pulse"
        >
          <span className="pulse-mem-title">RAM DO PULSE</span>
          <strong className="pulse-mem-total">
            {unavailable ? "Indisponível" : formatMemoryMb(data.totalMb)}
          </strong>
          <span className={`pulse-mem-badge ${badge.className}`}>{badge.label}</span>
        </button>

        {unavailable ? (
          <span className="pulse-mem-unavail">{data.unavailableReason ?? "Leitura indisponível"}</span>
        ) : (
          <>
            <div
              className="pulse-mem-stack"
              role="img"
              aria-label={`Distribuição de memória do Pulse em 100%: ${data.segments
                .map(s => `${s.label} ${formatMemoryMb(s.memoryMb)} (${formatSharePercent(s.sharePercent)})`)
                .join(", ")}`}
            >
              {data.segments.map(seg => {
                const isDimmed = hoveredId != null && hoveredId !== seg.id;
                return (
                  <div
                    key={seg.id}
                    className={`pulse-mem-segment ${toneClass(seg.tone)}${isDimmed ? " is-dimmed" : ""}`}
                    style={{ width: `${Math.max(seg.sharePercent, 0)}%` }}
                    title={`${seg.label} (${seg.processCount} proc.): ${formatMemoryMb(seg.memoryMb)} — ${formatSharePercent(seg.sharePercent)}`}
                    onMouseEnter={() => setHoveredId(seg.id)}
                    onMouseLeave={() => setHoveredId(null)}
                  />
                );
              })}
            </div>

            <div className="pulse-mem-legend" aria-label="Composição da memória do Pulse">
              {data.segments.map(seg => (
                <span
                  key={seg.id}
                  className={`pulse-mem-legend-item${hoveredId === seg.id ? " is-highlighted" : ""}`}
                  onMouseEnter={() => setHoveredId(seg.id)}
                  onMouseLeave={() => setHoveredId(null)}
                  title={`${seg.processName} (${seg.processCount} proc.)`}
                >
                  <span className={`pulse-mem-dot ${toneClass(seg.tone)}`} aria-hidden="true" />
                  <span className="pulse-mem-legend-label">{seg.label}</span>
                  <span className="pulse-mem-legend-val">{formatMemoryMb(seg.memoryMb)}</span>
                  <span className="pulse-mem-legend-pct">{formatSharePercent(seg.sharePercent)}</span>
                </span>
              ))}
            </div>
          </>
        )}

        <button
          type="button"
          className="pulse-mem-toggle"
          onClick={() => setExpanded(prev => !prev)}
          aria-expanded={expanded}
          aria-label={expanded ? "Recolher processos do Pulse" : "Expandir processos do Pulse"}
        >
          {expanded ? "Ocultar" : `${data.processCount} proc.`}
        </button>
      </div>
    </section>
  );
}
