import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { ProcessFallbackIcon } from "./Identity";
import { usePlatformCopy } from "./platform";

export type ResourceKind = "cpu" | "ram" | "gpu" | "network";

export type ResourceProcess = {
  name: string;
  id: number;
  processIds: number[];
  processCount: number;
  displayName?: string | null;
  publisher?: string | null;
  icon?: string | null;
  path?: string | null;
  systemKind?: "kernel" | "memory" | "virtualization" | "security" | null;
  memoryMb?: number | null;
  cpuPercent?: number | null;
  gpuPercent?: number | null;
  networkConnections?: number | null;
  networkExternalConnections?: number | null;
};

type ResourceProcessRanking = {
  kind: ResourceKind;
  processes: ResourceProcess[];
  unavailableReason?: string | null;
  measuring?: boolean;
  networkEstablishedTotal?: number | null;
  networkExternalTotal?: number | null;
  collectedAtUnixMs?: number;
};

const POLL_INTERVAL_MS = 2000;

const copy: Record<ResourceKind, { title: string; hint: string; value: (process: ResourceProcess) => string }> = {
  cpu: {
    title: "CPU",
    hint: "Aplicativos que mais consomem processador agora.",
    value: process => formatPercent(process.cpuPercent),
  },
  ram: {
    title: "MEMÓRIA RAM",
    hint: "Memória residente somada por aplicativo.",
    value: process => formatMemory(process.memoryMb),
  },
  gpu: {
    title: "GPU",
    hint: "Engine gráfica mais ocupada por aplicativo.",
    value: process => formatPercent(process.gpuPercent),
  },
  network: {
    title: "REDE",
    hint: "Apps com mais conexões ativas.",
    value: process => formatConnections(process.networkConnections),
  },
};

function formatPercent(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || !Number.isFinite(value)) {
    return "—";
  }
  return `${value.toLocaleString("pt-BR", { maximumFractionDigits: 1 })}%`;
}

function formatMemory(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || !Number.isFinite(value)) {
    return "—";
  }
  if (value >= 1024) {
    return `${(value / 1024).toLocaleString("pt-BR", { maximumFractionDigits: 2 })} GB`;
  }
  return `${value.toLocaleString("pt-BR", { maximumFractionDigits: 1 })} MB`;
}

function formatConnections(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || !Number.isFinite(value)) {
    return "—";
  }
  return `${Math.round(value).toLocaleString("pt-BR")} ${Math.round(value) === 1 ? "conexão" : "conexões"}`;
}

function isProtected(process: ResourceProcess): boolean {
  const stem = process.name.replace(/\.exe$/i, "").toLowerCase();
  // vmmemWSL é a exceção útil: o backend desliga o WSL por inteiro e a
  // confirmação existente já explica o efeito.
  if (stem === "vmmemwsl") return false;
  return (
    process.systemKind != null ||
    process.id <= 4 ||
    stem === "system" ||
    stem === "registry" ||
    stem === "idle" ||
    stem === "secure system" ||
    stem === "msmpeng" ||
    stem === "nissrv" ||
    stem === "pulse-windows"
  );
}

export function ResourceProcessPanel({
  kind,
  isForeground,
  closingId,
  refreshToken = 0,
  onRequestClose,
  onOpenPerformance,
}: {
  kind: ResourceKind;
  isForeground: boolean | null;
  closingId?: number | null;
  refreshToken?: number;
  onRequestClose: (process: ResourceProcess) => void;
  onOpenPerformance: () => void;
}) {
  const [ranking, setRanking] = useState<ResourceProcessRanking | null>(null);
  const [error, setError] = useState("");
  const requestId = useRef(0);
  const hasData = useRef(false);

  const load = useCallback(async (silent: boolean) => {
    const current = ++requestId.current;
    try {
      const result = await invoke<ResourceProcessRanking>("get_resource_processes", { kind });
      if (current !== requestId.current) return;
      if (!result || typeof result !== "object" || !Array.isArray(result.processes)) {
        throw new Error("O ranking de processos não retornou uma lista válida.");
      }
      hasData.current = true;
      setRanking(result);
      setError("");
    } catch (failure) {
      if (current !== requestId.current) return;
      if (!silent || !hasData.current) {
        setError(typeof failure === "string" ? failure : "Não foi possível medir os aplicativos agora.");
      }
    }
  }, [kind]);

  useEffect(() => {
    if (isForeground !== true) return;
    let disposed = false;
    void load(true);
    const timer = window.setInterval(() => {
      if (!disposed) void load(true);
    }, POLL_INTERVAL_MS);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [isForeground, load, refreshToken]);

  const pc = usePlatformCopy();
  const info = copy[kind];
  const hint = kind === "network" ? pc.activityNetworkHint : info.hint;
  const processes = ranking?.processes ?? [];
  const emptyMessage = !ranking
    ? "Carregando aplicativos…"
    : ranking.unavailableReason
      ? ranking.unavailableReason
      : ranking.measuring
        ? "Medindo o uso pela primeira vez… o próximo retrato chega em instantes."
        : kind === "gpu"
          ? "Nenhum aplicativo usando a GPU agora."
          : kind === "network"
            ? "Nenhum aplicativo com conexão de rede ativa nesta coleta."
            : "Nenhum aplicativo consumindo este recurso agora.";

  return (
    <section className="flyout-resource" aria-label={`Aplicativos por ${info.title}`}>
      <div className="flyout-resource-head">
        <div>
          <span className="flyout-resource-eyebrow">AO VIVO · ATUALIZA A CADA 2 S</span>
          <h3>{info.title}</h3>
          <p>{hint}</p>
        </div>
        <button
          type="button"
          className="flyout-resource-refresh"
          aria-label="Atualizar ranking agora"
          title="Atualizar agora"
          onClick={() => void load(false)}
        >
          ↻
        </button>
      </div>

      {kind === "network" && ranking && (ranking.networkEstablishedTotal ?? 0) > 0 && (
        <p className="flyout-resource-summary">
          {ranking.networkEstablishedTotal?.toLocaleString("pt-BR")} conexões ativas
          {typeof ranking.networkExternalTotal === "number"
            ? ` · ${ranking.networkExternalTotal.toLocaleString("pt-BR")} externas`
            : ""}
        </p>
      )}

      {error && <p className="flyout-resource-empty" role="status">{error}</p>}

      {!error && !ranking && (
        <ul className="flyout-process-list flyout-resource-list" aria-hidden="true">
          {Array.from({ length: 10 }).map((_, index) => (
            <li key={`resource-skeleton-${index}`} className="flyout-process-skeleton">
              <span className="flyout-skeleton-box rank" />
              <div className="flyout-skeleton-details">
                <span className="flyout-skeleton-box title" />
                <span className="flyout-skeleton-box sub" />
              </div>
              <span className="flyout-skeleton-box mem" />
              <span className="flyout-skeleton-box mem" />
            </li>
          ))}
        </ul>
      )}

      {!error && ranking && processes.length === 0 && (
        <p className="flyout-resource-empty" role="status">
          {emptyMessage}
        </p>
      )}

      {processes.length > 0 && (
        <ul className="flyout-process-list flyout-resource-list">
          {processes.map((process, index) => {
            const closing = closingId != null && closingId === process.id;
            const protectedProcess = isProtected(process);
            return (
              <li key={`${process.id}-${process.name}`} className={closing ? "is-closing" : undefined}>
                <span className="flyout-process-rank">{String(index + 1).padStart(2, "0")}</span>
                <div className="flyout-process-identity">
                  <span
                    className={`flyout-process-icon ${process.icon ? "" : "flyout-process-icon-empty"}`}
                    aria-hidden="true"
                  >
                    {process.icon ? <img src={process.icon} alt="" /> : <ProcessFallbackIcon kind={process.systemKind ?? undefined} />}
                  </span>
                  <span
                    className="flyout-process-name"
                    title={[process.displayName || process.name, process.name, process.publisher].filter(Boolean).join(" · ")}
                  >
                    <strong>{process.displayName || process.name}</strong>
                    <small>
                      {[process.name, process.publisher].filter(Boolean).join(" · ") || `PID ${process.id}`}
                      {process.processCount > 1 ? ` · ${process.processCount} processos` : ""}
                    </small>
                  </span>
                </div>
                <span className="flyout-resource-value" title={info.value(process)}>
                  {info.value(process)}
                </span>
                <button
                  type="button"
                  className="flyout-process-close"
                  aria-label={`Fechar ${process.displayName || process.name}`}
                  title={
                    protectedProcess
                      ? "Processo do sistema protegido: o encerramento é recusado."
                      : `Encerrar ${process.displayName || process.name}`
                  }
                  disabled={protectedProcess || closing}
                  onClick={() => onRequestClose(process)}
                >
                  {closing ? "…" : "✕"}
                </button>
              </li>
            );
          })}
        </ul>
      )}

      <button type="button" className="flyout-resource-performance" onClick={onOpenPerformance}>
        ABRIR DESEMPENHO ↗
      </button>
    </section>
  );
}
