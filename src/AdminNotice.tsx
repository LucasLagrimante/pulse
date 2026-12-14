import { invoke } from "@tauri-apps/api/core";
import { ShieldAlert } from "lucide-react";
import { useRef, useState } from "react";

import type { PrivilegeLimitation } from "./PrivilegeIndicator";
import { DialogA11y } from "./ui/dialogA11y";
import "./AdminNotice.css";

type AdminNoticeProps = {
  /** Módulo aberto pelo usuário, ex.: "Desinstalar programas". */
  module: string;
  /** Só as limitações da área deste módulo, vindas de `get_privilege_status`. */
  limitations: PrivilegeLimitation[];
  /** `false` fora do Windows: não há como reiniciar elevado. */
  canRelaunch: boolean;
  onClose: () => void;
};

/**
 * Aviso de modo padrão exibido ao abrir um módulo que depende de administrador.
 *
 * A ação perigosa (reiniciar elevado) fica à **direita**, depois do "AGORA NÃO":
 * o botão comum é o primeiro alvo do olho e do hábito, então o UAC nunca abre
 * por clique reflexo no lado esquerdo.
 */
export function AdminNotice({ module, limitations, canRelaunch, onClose }: AdminNoticeProps) {
  const [relaunching, setRelaunching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLElement | null>(null);
  const closeRef = useRef<HTMLButtonElement | null>(null);

  const activate = async () => {
    setRelaunching(true);
    setError(null);
    try {
      // Se o UAC for aceito, este processo termina e a cópia elevada abre.
      await invoke("relaunch_as_admin");
    } catch (reason) {
      setError(String(reason));
      setRelaunching(false);
    }
  };

  return (
    <div className="admin-notice-backdrop">
      <section
        className="admin-notice"
        role="dialog"
        aria-modal="true"
        aria-labelledby="admin-notice-title"
        ref={dialogRef}
      >
        <DialogA11y
          target={dialogRef}
          onClose={onClose}
          busy={relaunching}
          initialFocus={closeRef}
        />
        <header className="admin-notice-header">
          <span className="admin-notice-icon" aria-hidden="true">
            <ShieldAlert size={18} />
          </span>
          <div>
            <span className="eyebrow">MODO PADRÃO</span>
            <h3 id="admin-notice-title">Administrador necessário em {module}</h3>
          </div>
        </header>

        <p className="admin-notice-lead">
          O Pulse está aberto sem privilégio administrativo. Neste módulo, estas ações não
          funcionam até ativar o modo administrador:
        </p>
        <ul className="admin-notice-list">
          {limitations.map(item => (
            <li key={`${item.area}-${item.feature}`}>
              <strong>{item.feature}</strong>
              <small>{item.detail}</small>
            </li>
          ))}
        </ul>

        {!canRelaunch && (
          <p className="admin-notice-hint">
            Neste sistema o Pulse não reinicia elevado: cada ação pede a senha no momento em que
            é executada.
          </p>
        )}
        {error && (
          <p className="admin-notice-error" role="alert">
            {error}
          </p>
        )}

        <footer className="admin-notice-actions">
          <button
            type="button"
            className="admin-notice-later"
            onClick={onClose}
            ref={closeRef}
            disabled={relaunching}
          >
            AGORA NÃO
          </button>
          {canRelaunch && (
            <button
              type="button"
              className="admin-notice-activate"
              onClick={() => void activate()}
              disabled={relaunching}
            >
              {relaunching ? "AGUARDANDO O WINDOWS…" : "ATIVAR MODO ADMINISTRADOR"}
            </button>
          )}
        </footer>
        {canRelaunch && (
          <p className="admin-notice-note">
            O Windows pede confirmação (UAC). O Pulse fecha e reabre com permissão elevada.
          </p>
        )}
      </section>
    </div>
  );
}
