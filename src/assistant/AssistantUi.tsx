import type { ReactNode } from "react";
import type { HotkeyConfig } from "./assistantApi";

/** Teclas aceitas pelo atalho global (códigos virtuais do Windows). */
export const HOTKEY_KEYS: { code: number; label: string }[] = [
  { code: 0x20, label: "Espaço" },
  ...Array.from({ length: 26 }, (_, i) => ({ code: 0x41 + i, label: String.fromCharCode(65 + i) })),
  ...Array.from({ length: 10 }, (_, i) => ({ code: 0x30 + i, label: String(i) })),
  ...Array.from({ length: 12 }, (_, i) => ({ code: 0x70 + i, label: `F${i + 1}` })),
];

/** Atalho válido: tecla de função sozinha ou pelo menos um modificador. */
export function hotkeyIsUsable(h: HotkeyConfig): boolean {
  const isFunctionKey = h.key >= 0x70 && h.key <= 0x87;
  return isFunctionKey || h.ctrl || h.alt || h.shift || h.win;
}

/** Teclas do atalho na ordem em que se aperta ("Ctrl", "Shift", "D"). */
export function hotkeyParts(h: HotkeyConfig, superKey = false): string[] {
  const parts: string[] = [];
  if (h.ctrl) parts.push("Ctrl");
  if (h.alt) parts.push("Alt");
  if (h.shift) parts.push("Shift");
  if (h.win) parts.push(superKey ? "Super" : "Win");
  parts.push(HOTKEY_KEYS.find(k => k.code === h.key)?.label ?? "?");
  return parts;
}

/** Atalho desenhado como teclas. */
export function Keycaps({ keys, muted = false }: { keys: string[]; muted?: boolean }) {
  return (
    <span className={`ah-keys${muted ? " is-muted" : ""}`} aria-label={keys.join(" + ")}>
      {keys.map((k, i) => (
        <span key={`${k}-${i}`} className="ah-keys-item" aria-hidden="true">
          {i > 0 && <span className="ah-keys-plus">+</span>}
          <kbd>{k}</kbd>
        </span>
      ))}
    </span>
  );
}

/** Interruptor liga/desliga com o estado escrito ao lado. */
export function Toggle({
  checked,
  onChange,
  label,
  disabled = false,
  onText = "Ligado",
  offText = "Desligado",
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  /** Nome acessível (o que o interruptor liga). */
  label: string;
  disabled?: boolean;
  onText?: string;
  offText?: string;
}) {
  return (
    <label className={`ah-toggle${checked ? " is-on" : ""}${disabled ? " is-disabled" : ""}`}>
      <input
        type="checkbox"
        aria-label={label}
        checked={checked}
        disabled={disabled}
        onChange={e => onChange(e.target.checked)}
      />
      <span className="ah-toggle-track" aria-hidden="true">
        <span className="ah-toggle-thumb" />
      </span>
      <span className="ah-toggle-text" aria-hidden="true">
        {checked ? onText : offText}
      </span>
    </label>
  );
}

/** Editor de atalho: modificadores como chips e a tecla num seletor. */
export function HotkeyEditor({
  value,
  onChange,
  disabled = false,
  superKey = false,
  keyLabel,
}: {
  value: HotkeyConfig;
  onChange: (patch: Partial<HotkeyConfig>) => void;
  disabled?: boolean;
  superKey?: boolean;
  keyLabel: string;
}) {
  return (
    <div className="ah-hotkey-editor">
      {(["ctrl", "alt", "shift", "win"] as const).map(mod => (
        <label key={mod} className={`ah-mod${value[mod] ? " is-on" : ""}`}>
          <input
            type="checkbox"
            checked={value[mod]}
            disabled={disabled}
            onChange={e => onChange({ [mod]: e.target.checked })}
          />
          <span>{mod === "win" ? (superKey ? "Super" : "Win") : mod[0].toUpperCase() + mod.slice(1)}</span>
        </label>
      ))}
      <span className="ah-keys-plus" aria-hidden="true">
        +
      </span>
      <select
        className="ah-select"
        aria-label={keyLabel}
        value={value.key}
        disabled={disabled}
        onChange={e => onChange({ key: Number(e.target.value) })}
      >
        {HOTKEY_KEYS.map(k => (
          <option key={k.code} value={k.code}>
            {k.label}
          </option>
        ))}
      </select>
    </div>
  );
}

/** Cartão de configuração: título, descrição curta e, opcionalmente, um interruptor no canto. */
export function SettingsCard({
  icon,
  title,
  description,
  action,
  children,
  label,
}: {
  icon?: ReactNode;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
  children?: ReactNode;
  label?: string;
}) {
  return (
    <section className="ah-card" aria-label={label ?? title}>
      <header className="ah-card-head">
        {icon && (
          <span className="ah-card-icon" aria-hidden="true">
            {icon}
          </span>
        )}
        <div className="ah-card-title">
          <h4>{title}</h4>
          {description && <p>{description}</p>}
        </div>
        {action && <div className="ah-card-action">{action}</div>}
      </header>
      {children && <div className="ah-card-body">{children}</div>}
    </section>
  );
}

/** Duas colunas: "usar" à esquerda, "configurar" à direita (empilha em telas estreitas). */
export function SplitLayout({ main, aside, asideLabel }: { main: ReactNode; aside: ReactNode; asideLabel: string }) {
  return (
    <div className="ah-split">
      <div className="ah-split-main">{main}</div>
      <aside className="ah-split-aside" aria-label={asideLabel}>
        <h3 className="ah-aside-title">Configuração</h3>
        {aside}
      </aside>
    </div>
  );
}

/**
 * Falha de leitura (IPC/permissão) de um painel: erro visível com nova tentativa.
 * Existe para que "não consegui ler" nunca seja exibido como "não há nada aqui".
 */
export function LoadError({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <p className="dm-error" role="alert">
      {message}{" "}
      <button type="button" className="dm-btn dm-btn-sm" onClick={onRetry}>
        Tentar de novo
      </button>
    </p>
  );
}

/** Cabeçalho de um ajuste recolhível: ícone, nome e o valor atual em uma linha. */
export function SettingsSummary({ icon, title, hint }: { icon: ReactNode; title: string; hint?: string }) {
  return (
    <summary className="ah-summary">
      <span className="ah-summary-icon" aria-hidden="true">
        {icon}
      </span>
      <span className="ah-summary-text">
        <strong>{title}</strong>
        {hint && <small>{hint}</small>}
      </span>
    </summary>
  );
}
