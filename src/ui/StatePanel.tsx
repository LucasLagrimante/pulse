import { AlertTriangle, Slash } from "lucide-react";
import type { CSSProperties, ReactNode } from "react";

/**
 * Estados de UI do Pulse (P1-4): uma superfície única para carregando, vazio,
 * erro, indisponível (com motivo) e permissão negada.
 *
 * A regra que o componente carrega é semântica, não visual: quem está na tela
 * precisa saber *o que* falhou e *por quê*. Por isso `kind` decide o `role`
 * (`status` para transitório/vazio, `alert` para erro e negação), `loading`
 * liga `aria-busy` e `detail` existe separado de `description` para receber o
 * motivo técnico devolvido pelo backend sem poluir a mensagem principal.
 *
 * O layout continua sendo do chamador: `className` mantém a classe do módulo
 * (`.dt-empty`, `.fe-empty-state`, `.ns-empty`…) e as regras de `.state-panel`
 * vivem em `:where()`, com especificidade zero, então nenhum chamador perde a
 * cascata que já tinha. Sem reset visual escondido nesta fatia.
 */

export type StateKind = "loading" | "empty" | "error" | "unavailable" | "denied";

const ROLE: Record<StateKind, "status" | "alert"> = {
  loading: "status",
  empty: "status",
  unavailable: "status",
  error: "alert",
  denied: "alert",
};

const ICONE_PADRAO: Record<StateKind, ReactNode> = {
  loading: null,
  empty: null,
  unavailable: <Slash size={20} />,
  error: <AlertTriangle size={22} />,
  denied: <AlertTriangle size={22} />,
};

function juntarClasses(...partes: Array<string | undefined | null | false>): string {
  return partes.filter((parte): parte is string => typeof parte === "string" && parte.length > 0).join(" ");
}

export type StatePanelProps = {
  kind: StateKind;
  title?: ReactNode;
  description?: ReactNode;
  /** Motivo técnico (mensagem do backend, código de erro). */
  detail?: ReactNode;
  icon?: ReactNode;
  actions?: ReactNode;
  /** Classe de layout do módulo que hospeda o painel. */
  className?: string;
  live?: "polite" | "assertive" | "off";
  /**
   * Exceção: preserva o contrato de anúncio de um chamador que já expunha o
   * estado como `status` (ex.: falha de leitura de histórico tratada como aviso
   * dentro do card, não como alerta global). Sem isso o `kind` decide.
   */
  role?: "status" | "alert";
};

export function StatePanel(props: StatePanelProps) {
  const { kind, title, description, detail, icon, actions, className, live, role: roleProp } = props;
  const glyph = icon === undefined ? ICONE_PADRAO[kind] : icon;

  return (
    <div
      className={juntarClasses("state-panel", className)}
      data-state={kind}
      role={roleProp ?? ROLE[kind]}
      aria-busy={kind === "loading" ? true : undefined}
      aria-live={live}
    >
      {glyph != null && (
        <span className="state-panel-icon" aria-hidden="true">
          {glyph}
        </span>
      )}
      {title != null && <span className="state-panel-title">{title}</span>}
      {description != null && <span className="state-panel-text">{description}</span>}
      {detail != null && <span className="state-panel-detail">{detail}</span>}
      {actions != null && <div className="state-panel-actions">{actions}</div>}
    </div>
  );
}

export type SkeletonTextProps = {
  width?: CSSProperties["width"];
  height?: CSSProperties["height"];
  className?: string;
};

/** Bloco de shimmer para estado de carregamento (não anuncia nada ao leitor). */
export function SkeletonText({ width = "100%", height = 12, className }: SkeletonTextProps) {
  return (
    <span
      className={juntarClasses("state-skeleton", className)}
      style={{ width, height }}
      aria-hidden="true"
    />
  );
}

export type SkeletonRowsProps = {
  rows?: number;
  label?: string;
  className?: string;
};

/** Fileira de shimmer anunciada uma única vez como `status` ocupado. */
export function SkeletonRows({ rows = 3, label, className }: SkeletonRowsProps) {
  return (
    <div
      className={juntarClasses("state-skeleton-rows", className)}
      role="status"
      aria-busy="true"
      aria-label={label}
    >
      {Array.from({ length: rows }, (_, index) => (
        <SkeletonText
          key={index}
          width={index % 2 === 0 ? "100%" : "72%"}
          height={12}
        />
      ))}
    </div>
  );
}
