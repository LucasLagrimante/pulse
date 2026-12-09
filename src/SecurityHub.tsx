import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  CircleHelp,
  Copy,
  Cpu,
  Lock,
  Monitor,
  Network,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { NavigationItem } from "./App";
import { quantia } from "./appShared";
import { StatePanel } from "./ui/StatePanel";
import "./SecurityHub.css";

/* ------------------------------------------------------------------ */
/* Tipos espelhados do Rust (serde camelCase / snake_case)             */
/* ------------------------------------------------------------------ */

export type AuditVerdict =
  | "active_remote_session"
  | "remote_surface_present"
  | "wslg_only"
  | "clean"
  | "partial";

export type CheckStatus = "ok" | "attention" | "alert" | "unavailable";

export type ProcessClassification =
  | "wslg_internal"
  | "rdp_service"
  | "rdp_client"
  | "remote_agent";

export type ConnectionDirection =
  | "inbound_rdp"
  | "listening_rdp"
  | "listening_remote_port"
  | "remote_agent_established"
  | "remote_agent_listening";

export type RdpConfiguration = {
  enabled: boolean | null;
  configuredPort: number | null;
  isCustomPort: boolean;
  nlaRequired: boolean | null;
  serviceStatus: string | null;
  servicePid: number | null;
  unavailableReason: string | null;
};

export type RemoteSessionEntry = {
  sessionName: string;
  username: string | null;
  sessionId: number;
  state: string;
  isRemote: boolean;
  isActiveRemote: boolean;
};

export type RemoteNetworkEntry = {
  protocol: string;
  direction: ConnectionDirection;
  localAddress: string;
  localPort: number;
  remoteAddress: string | null;
  remotePort: number | null;
  isLoopback: boolean;
  isPublicBind: boolean;
  pid: number;
  processName: string;
  executablePath: string | null;
  reason: string;
};

export type RemoteProcessEntry = {
  pid: number;
  name: string;
  executablePath: string | null;
  classification: ProcessClassification;
  label: string;
  explanation: string;
  externalConnections: number;
  listeningPorts: number[];
};

export type AuditCheckResult = {
  id: string;
  title: string;
  status: CheckStatus;
  summary: string;
  details: string[];
};

export type RemoteAccessAudit = {
  verdict: AuditVerdict;
  verdictTitle: string;
  verdictSummary: string;
  rdpConfig: RdpConfiguration;
  sessions: RemoteSessionEntry[];
  sessionsUnavailableReason: string | null;
  connections: RemoteNetworkEntry[];
  connectionsUnavailableReason: string | null;
  processes: RemoteProcessEntry[];
  processesUnavailableReason: string | null;
  checks: AuditCheckResult[];
  collectedAtUnixMs: number;
  elevated: boolean;
};

/* ------------------------------------------------------------------ */
/* Helpers                                                             */
/* ------------------------------------------------------------------ */

const CHECK_STATUS_LABEL: Record<CheckStatus, string> = {
  ok: "Em ordem",
  attention: "Atenção",
  alert: "Ativo agora",
  unavailable: "Não medido",
};

const PROCESS_CLASS_LABEL: Record<ProcessClassification, string> = {
  wslg_internal: "WSLg interno",
  rdp_service: "Serviço RDP",
  rdp_client: "Cliente de saída",
  remote_agent: "Agente remoto",
};

function formatTime(unixMs: number): string {
  if (!Number.isFinite(unixMs) || unixMs <= 0) return "";
  try {
    return new Date(unixMs).toLocaleTimeString("pt-BR");
  } catch {
    return "";
  }
}

function verdictTone(verdict: AuditVerdict): "ok" | "attention" | "alert" | "unavailable" {
  switch (verdict) {
    case "active_remote_session":
      return "alert";
    case "remote_surface_present":
      return "attention";
    case "partial":
      return "unavailable";
    default:
      return "ok";
  }
}

function renderVerdictIcon(verdict: AuditVerdict) {
  switch (verdict) {
    case "active_remote_session":
      return <ShieldAlert size={22} aria-hidden="true" />;
    case "remote_surface_present":
      return <AlertTriangle size={22} aria-hidden="true" />;
    case "partial":
      return <CircleHelp size={22} aria-hidden="true" />;
    default:
      return <ShieldCheck size={22} aria-hidden="true" />;
  }
}

function renderCheckIcon(status: CheckStatus) {
  switch (status) {
    case "ok":
      return <CheckCircle2 size={15} aria-hidden="true" />;
    case "attention":
      return <AlertTriangle size={15} aria-hidden="true" />;
    case "alert":
      return <ShieldAlert size={15} aria-hidden="true" />;
    default:
      return <CircleHelp size={15} aria-hidden="true" />;
  }
}

function formatAuditReportText(audit: RemoteAccessAudit): string {
  const lines: string[] = [
    "Pulse — Auditoria Determinística de Acesso Remoto",
    `Veredito: ${audit.verdictTitle}`,
    audit.verdictSummary,
    `Coletado em: ${formatTime(audit.collectedAtUnixMs)}`,
    "",
    "Verificações:",
  ];

  for (const check of audit.checks) {
    lines.push(`- [${CHECK_STATUS_LABEL[check.status]}] ${check.title}: ${check.summary}`);
    for (const detail of check.details) {
      lines.push(`    • ${detail}`);
    }
  }

  return lines.join("\n");
}

/* ------------------------------------------------------------------ */
/* Evidência unificada: processo + suas conexões                       */
/* ------------------------------------------------------------------ */

export type ProcessEvidenceRow = {
  pid: number;
  name: string;
  executablePath: string | null;
  classification: ProcessClassification | null;
  label: string | null;
  explanation: string | null;
  externalConnections: number;
  listeningPorts: number[];
  connections: RemoteNetworkEntry[];
};

/**
 * Funde `processes` e `connections` da auditoria numa linha por PID: o mesmo
 * processo aparecia duas vezes na tela (cartão de classificação e uma linha por
 * conexão). Conexão de PID fora da classificação vira linha própria sem selo —
 * o dado não pode sumir só porque o backend não classificou aquele processo.
 */
export function mergeProcessEvidence(
  audit: Pick<RemoteAccessAudit, "processes" | "connections">
): ProcessEvidenceRow[] {
  const rows: ProcessEvidenceRow[] = audit.processes.map(process => ({
    pid: process.pid,
    name: process.name,
    executablePath: process.executablePath,
    classification: process.classification,
    label: process.label,
    explanation: process.explanation,
    externalConnections: process.externalConnections,
    listeningPorts: process.listeningPorts,
    connections: [],
  }));
  const byPid = new Map(rows.map(row => [row.pid, row]));

  for (const connection of audit.connections) {
    let row = byPid.get(connection.pid);
    if (!row) {
      row = {
        pid: connection.pid,
        name: connection.processName,
        executablePath: connection.executablePath,
        classification: null,
        label: null,
        explanation: null,
        externalConnections: 0,
        listeningPorts: [],
        connections: [],
      };
      byPid.set(connection.pid, row);
      rows.push(row);
    }
    row.connections.push(connection);
  }

  return rows;
}

/* ------------------------------------------------------------------ */
/* Componente                                                          */
/* ------------------------------------------------------------------ */

export function SecurityHub({
  onNavigate,
}: {
  onNavigate?: (area: NavigationItem) => void;
}) {
  const [audit, setAudit] = useState<RemoteAccessAudit | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const runAudit = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const result = await invoke<RemoteAccessAudit>("run_remote_access_audit");
      setAudit(result);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void runAudit();
  }, [runAudit]);

  const handleCopyReport = useCallback(async () => {
    if (!audit) return;
    try {
      await navigator.clipboard.writeText(formatAuditReportText(audit));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard indisponível em alguns ambientes; falha silenciosa.
    }
  }, [audit]);

  const summary = useMemo(() => {
    if (!audit) return null;
    const activeRemoteSessions = audit.sessions.filter(s => s.isActiveRemote).length;
    const remoteAgents = audit.processes.filter(p => p.classification === "remote_agent").length;
    const wslgComponents = audit.processes.filter(p => p.classification === "wslg_internal").length;
    const externalConns = audit.connections.filter(
      c =>
        !c.isLoopback &&
        (c.direction === "inbound_rdp" || c.direction === "remote_agent_established")
    ).length;
    const listeningConns = audit.connections.filter(
      c =>
        c.direction === "listening_rdp" ||
        c.direction === "listening_remote_port" ||
        c.direction === "remote_agent_listening"
    ).length;

    return {
      activeRemoteSessions,
      remoteAgents,
      wslgComponents,
      externalConns,
      listeningConns,
    };
  }, [audit]);

  const evidence = useMemo(() => (audit ? mergeProcessEvidence(audit) : []), [audit]);

  const rdpLabel = useMemo(() => {
    if (!audit) return "—";
    if (audit.rdpConfig.unavailableReason != null || audit.rdpConfig.enabled == null) {
      return "Não medido";
    }
    return audit.rdpConfig.enabled ? "Habilitado" : "Desabilitado";
  }, [audit]);

  const rdpHint = useMemo(() => {
    if (!audit) return "verificando registro";
    if (audit.rdpConfig.unavailableReason != null) return "leitura bloqueada";
    const port = audit.rdpConfig.configuredPort;
    if (port != null) {
      return audit.rdpConfig.isCustomPort
        ? `porta customizada ${port}`
        : `porta padrão ${port}`;
    }
    return audit.rdpConfig.serviceStatus ?? "sem porta registrada";
  }, [audit]);

  return (
    <section className="module-dashboard sec-hub" aria-label="Segurança — Auditoria de acesso remoto">
      {error ? (
        <StatePanel
          kind="error"
          className="sec-banner sec-banner-alert"
          description={<>Falha ao executar auditoria: {error}</>}
          icon={<AlertTriangle size={16} aria-hidden="true" />}
        />
      ) : null}

      {/* ---------------- Veredito Determinístico ---------------- */}
      {audit ? (
        <article
          className={`sec-verdict sec-verdict-${verdictTone(audit.verdict)}`}
          aria-live="polite"
        >
          <div className="sec-verdict-main">
            <span className={`sec-verdict-icon sec-tone-${verdictTone(audit.verdict)}`}>
              {renderVerdictIcon(audit.verdict)}
            </span>
            <div className="sec-verdict-copy">
              <h3>{audit.verdictTitle}</h3>
              <p>{audit.verdictSummary}</p>
            </div>
          </div>
          <div className="sec-verdict-actions">
            <button
              type="button"
              className="sec-btn sec-btn-primary"
              onClick={() => void runAudit()}
              disabled={loading}
            >
              <RefreshCw size={14} aria-hidden="true" className={loading ? "sec-spin" : ""} />
              {loading ? "Verificando…" : "Verificar agora"}
            </button>
            <button
              type="button"
              className="sec-btn"
              onClick={() => void handleCopyReport()}
            >
              {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
              {copied ? "Copiado" : "Copiar diagnóstico"}
            </button>
            <span className="sec-stamp">
              {formatTime(audit.collectedAtUnixMs)
                ? `atualizado ${formatTime(audit.collectedAtUnixMs)}`
                : ""}
            </span>
          </div>
        </article>
      ) : (
        <div className="sec-loading-card" role="status">
          <RefreshCw size={16} aria-hidden="true" className="sec-spin" />
          <span>Executando verificação determinística de RDP, sessões, conexões e processos…</span>
        </div>
      )}

      {/* ---------------- KPIs ---------------- */}
      <div className="sec-summary">
        <article className="sec-metric">
          <span className="sec-metric-label">
            <Lock size={13} aria-hidden="true" /> RDP de entrada
          </span>
          <strong className="sec-metric-value">{rdpLabel}</strong>
          <span className="sec-metric-hint">{rdpHint}</span>
        </article>
        <article className="sec-metric">
          <span className="sec-metric-label">
            <Monitor size={13} aria-hidden="true" /> Sessões remotas ativas
          </span>
          <strong className="sec-metric-value">
            {audit?.sessionsUnavailableReason != null
              ? "—"
              : (summary?.activeRemoteSessions ?? "—")}
          </strong>
          <span className="sec-metric-hint">
            {audit?.sessionsUnavailableReason != null
              ? "não medido"
              : audit
                ? `de ${quantia(audit.sessions.length, "sessão listada", "sessões listadas")}`
                : "coletando"}
          </span>
        </article>
        <article className="sec-metric">
          <span className="sec-metric-label">
            <Network size={13} aria-hidden="true" /> Conexões remotas
          </span>
          <strong className="sec-metric-value">
            {audit?.connectionsUnavailableReason != null
              ? "—"
              : (summary?.externalConns ?? "—")}
          </strong>
          <span className="sec-metric-hint">
            {audit?.connectionsUnavailableReason != null
              ? "tabela indisponível"
              : summary
                ? quantia(
                    summary.listeningConns,
                    "porta remota em escuta",
                    "portas remotas em escuta",
                    "nenhuma porta remota em escuta",
                  )
                : "coletando"}
          </span>
        </article>
        <article className="sec-metric">
          <span className="sec-metric-label">
            <Cpu size={13} aria-hidden="true" /> Agentes remotos
          </span>
          <strong className="sec-metric-value">
            {audit?.processesUnavailableReason != null
              ? "—"
              : (summary?.remoteAgents ?? "—")}
          </strong>
          <span className="sec-metric-hint">
            {audit?.processesUnavailableReason != null
              ? "não medido"
              : summary
                ? summary.wslgComponents > 0
                  ? quantia(summary.wslgComponents, "componente WSLg", "componentes WSLg")
                  : "nenhum agente ativo"
                : "coletando"}
          </span>
        </article>
      </div>

      {/* ---------------- 4 Verificações Determinísticas ---------------- */}
      <header className="sec-section-head">
        <h3>
          <ShieldCheck size={14} aria-hidden="true" /> Verificações determinísticas
        </h3>
        {audit && !audit.elevated ? (
          <span className="sec-elevation-note">
            <ShieldAlert size={12} aria-hidden="true" /> sem elevação — caminhos de processos protegidos podem ficar ocultos
          </span>
        ) : null}
      </header>

      <div className="sec-checks">
        {audit?.checks.map(check => (
          <article
            key={check.id}
            className={`sec-check sec-check-${check.status}`}
            aria-label={check.title}
          >
            <div className="sec-check-head">
              <span className="sec-check-title">
                {renderCheckIcon(check.status)}
                {check.title}
              </span>
              <span className={`sec-badge sec-badge-${check.status}`}>
                {CHECK_STATUS_LABEL[check.status]}
              </span>
            </div>
            <p className="sec-check-summary">{check.summary}</p>
            {check.details.length > 0 ? (
              <ul className="sec-check-details">
                {check.details.map((item, idx) => (
                  <li key={`${check.id}-${idx}`}>{item}</li>
                ))}
              </ul>
            ) : null}
          </article>
        ))}
      </div>

      {/* ---------------- Processos e conexões ---------------- */}
      <header className="sec-section-head">
        <h3>
          <Terminal size={14} aria-hidden="true" /> Processos e conexões
        </h3>
      </header>

      {audit?.processesUnavailableReason ? (
        <p className="sec-empty">{audit.processesUnavailableReason}</p>
      ) : null}

      {audit?.connectionsUnavailableReason ? (
        <p className="sec-empty">{audit.connectionsUnavailableReason}</p>
      ) : null}

      {audit && evidence.length > 0 ? (
        <div className="sec-list" aria-label="Processos e conexões de acesso remoto">
          {evidence.map(row => {
            const endpointPorts = new Set(row.connections.map(conn => conn.localPort));
            const uncoveredListening = row.listeningPorts.filter(port => !endpointPorts.has(port));
            return (
              <article key={row.pid} className="sec-item">
                <div className="sec-item-top">
                  <div className="sec-item-id">
                    <strong>{row.name}</strong>
                    <span className="sec-mono">PID {row.pid}</span>
                  </div>
                  {row.classification ? (
                    <span className={`sec-class-pill sec-class-${row.classification}`}>
                      {PROCESS_CLASS_LABEL[row.classification]}
                    </span>
                  ) : null}
                </div>
                {row.label ? <p className="sec-item-label">{row.label}</p> : null}
                {row.explanation ? <p className="sec-item-desc">{row.explanation}</p> : null}
                <div className="sec-item-meta">
                  <span className="sec-mono sec-path">
                    {row.executablePath ?? "Caminho protegido pelo sistema"}
                  </span>
                  {row.externalConnections > 0 || uncoveredListening.length > 0 ? (
                    <span className="sec-mono">
                      {row.externalConnections > 0
                        ? quantia(row.externalConnections, "conexão externa", "conexões externas")
                        : ""}
                      {uncoveredListening.length > 0
                        ? `${row.externalConnections > 0 ? " · " : ""}escuta: ${uncoveredListening.join(", ")}`
                        : ""}
                    </span>
                  ) : null}
                </div>
                {row.connections.length > 0 ? (
                  <ul className="sec-endpoints">
                    {row.connections.map((conn, idx) => {
                      const established = conn.remoteAddress != null;
                      const endpoint =
                        `${conn.localAddress}:${conn.localPort}` +
                        (established && conn.remotePort != null
                          ? ` \u2194 ${conn.remoteAddress}:${conn.remotePort}`
                          : "");
                      return (
                        <li
                          key={`${conn.pid}-${conn.localAddress}-${conn.localPort}-${idx}`}
                          className="sec-endpoint"
                          title={conn.reason}
                          aria-label={`${established ? "ESTABELECIDA" : "EM ESCUTA"} \u2014 ${endpoint}. ${conn.reason}`}
                        >
                          <span
                            className={`sec-badge ${
                              conn.direction === "inbound_rdp" && !conn.isLoopback
                                ? "sec-badge-alert"
                                : "sec-badge-attention"
                            }`}
                          >
                            {established ? "ESTABELECIDA" : "EM ESCUTA"}
                          </span>
                          <span className="sec-mono">{endpoint}</span>
                          {conn.isPublicBind ? (
                            <span className="sec-mono">alcançável pela rede local</span>
                          ) : conn.isLoopback ? (
                            <span className="sec-mono">somente loopback local</span>
                          ) : null}
                        </li>
                      );
                    })}
                  </ul>
                ) : null}
              </article>
            );
          })}
        </div>
      ) : audit && !audit.processesUnavailableReason && !audit.connectionsUnavailableReason ? (
        <p className="sec-empty">
          Nenhum agente de acesso remoto, cliente RDP ou componente WSLg em execução neste momento.
        </p>
      ) : null}

      {/* ---------------- Sessões ---------------- */}
      <header className="sec-section-head">
        <h3>
          <Monitor size={14} aria-hidden="true" /> Sessões do sistema
        </h3>
      </header>

      {audit?.sessionsUnavailableReason ? (
        <p className="sec-empty">{audit.sessionsUnavailableReason}</p>
      ) : audit && audit.sessions.length > 0 ? (
        <div className="sec-sessions-grid" aria-label="Sessões do sistema">
          {audit.sessions.map(session => (
            <article
              key={`${session.sessionName}-${session.sessionId}`}
              className={`sec-session-card ${session.isActiveRemote ? "sec-session-alert" : ""}`}
            >
              <div className="sec-item-top">
                <strong>{session.sessionName}</strong>
                <span
                  className={`sec-badge ${
                    session.isActiveRemote
                      ? "sec-badge-alert"
                      : session.isRemote
                        ? "sec-badge-attention"
                        : "sec-badge-ok"
                  }`}
                >
                  {session.isRemote ? "Remota" : "Local"} · {session.state}
                </span>
              </div>
              <div className="sec-item-meta">
                <span>Usuário: {session.username ?? "—"}</span>
                <span className="sec-mono">ID {session.sessionId}</span>
              </div>
            </article>
          ))}
        </div>
      ) : audit ? (
        <p className="sec-empty">Nenhuma sessão retornada pelo sistema.</p>
      ) : null}

      {/* ---------------- Auditoria complementar + transparência ---------------- */}
      {onNavigate ? (
        <div className="sec-complement">
          <span className="sec-complement-label">Auditoria complementar no Pulse:</span>
          <div className="sec-complement-actions">
            <button
              type="button"
              className="sec-chip-link"
              onClick={() => onNavigate("Serviços e atualizações")}
            >
              Revisar serviços
            </button>
            <button
              type="button"
              className="sec-chip-link"
              onClick={() => onNavigate("Inicialização e segurança")}
            >
              Programas na inicialização
            </button>
            <button
              type="button"
              className="sec-chip-link"
              onClick={() => onNavigate("Rede e segurança")}
            >
              Todas as conexões de rede
            </button>
            <button
              type="button"
              className="sec-chip-link"
              onClick={() => onNavigate("Desinstalar programas")}
            >
              Aplicativos instalados
            </button>
          </div>
        </div>
      ) : null}

      <p className="sec-disclaimer">
        Verificação 100% local e determinística (Registro/porta real do RDP, serviço TermService,
        tabela TCP do kernel, processos em execução e sessões do sistema). Mostra fatos verificáveis
        sem rotular executáveis como malware e não substitui um antivírus.
      </p>
    </section>
  );
}
