import { KeyRound } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";

import { DialogA11y } from "../ui/dialogA11y";
import type { NetworkAuthRequest } from "./types";

export type NetworkLoginInput = {
  username: string;
  domain: string;
  password: string;
  remember: boolean;
};

type Props = {
  request: NetworkAuthRequest;
  busy: boolean;
  error: string | null;
  onSubmit: (input: NetworkLoginInput) => void;
  onCancel: () => void;
};

/**
 * Login de um servidor/compartilhamento SMB. No Linux o Pulse pede usuário, domínio
 * e senha e guarda no cofre do sistema; no Windows (`mode: native`) só confirma e o
 * próprio Windows abre a janela de credenciais.
 */
export function ExplorerNetworkLogin({ request, busy, error, onSubmit, onCancel }: Props) {
  const [username, setUsername] = useState(request.username ?? "");
  const [domain, setDomain] = useState(request.domain ?? "");
  const [password, setPassword] = useState("");
  const [remember, setRemember] = useState(true);
  const userRef = useRef<HTMLInputElement | null>(null);
  const passwordRef = useRef<HTMLInputElement | null>(null);
  const cardRef = useRef<HTMLFormElement | null>(null);
  const native = request.mode === "native";
  const target = request.share ? `\\\\${request.host}\\${request.share}` : request.host;

  // Usuário já conhecido (senha recusada): o foco vai direto para a senha.
  // `Esc` e a devolução do foco ficam com o `DialogA11y`.
  const initialFocus = useMemo(() => {
    if (native) return null;
    return request.username ? passwordRef : userRef;
  }, [native, request.username]);

  const submit = (e?: FormEvent) => {
    e?.preventDefault();
    if (busy) return;
    if (!native && username.trim() === "") return;
    onSubmit({ username, domain, password, remember });
  };

  return (
    <div
      className="fe-modal-backdrop"
      onClick={() => {
        if (!busy) onCancel();
      }}
    >
      <form
        className="fe-modal-card fe-login-card"
        role="dialog"
        aria-modal="true"
        aria-labelledby="fe-login-title"
        onClick={e => e.stopPropagation()}
        onSubmit={submit}
        ref={cardRef}
      >
        <DialogA11y target={cardRef} onClose={onCancel} busy={busy} initialFocus={initialFocus} />
        <h3 id="fe-login-title" className="fe-login-title">
          <KeyRound size={16} aria-hidden="true" />
          <span>Entrar em {target}</span>
        </h3>
        <p className={request.savedRejected ? "fe-login-lead is-warn" : "fe-login-lead"}>
          {request.message}
        </p>

        {native ? (
          <p className="fe-login-hint">
            O Windows vai abrir a janela de credenciais. Marque "Lembrar minhas credenciais"
            para não precisar digitar de novo.
          </p>
        ) : (
          <div className="fe-login-fields">
            <label className="fe-login-field">
              <span>Usuário</span>
              <input
                ref={userRef}
                type="text"
                className="fe-modal-input"
                autoComplete="username"
                spellCheck={false}
                value={username}
                disabled={busy}
                onChange={e => setUsername(e.target.value)}
              />
            </label>
            <label className="fe-login-field">
              <span>Domínio</span>
              <input
                type="text"
                className="fe-modal-input"
                placeholder="opcional (ex.: EMPRESA)"
                spellCheck={false}
                value={domain}
                disabled={busy}
                onChange={e => setDomain(e.target.value)}
              />
            </label>
            <label className="fe-login-field">
              <span>Senha</span>
              <input
                ref={passwordRef}
                type="password"
                className="fe-modal-input"
                autoComplete="current-password"
                value={password}
                disabled={busy}
                onChange={e => setPassword(e.target.value)}
              />
            </label>
            <label className="fe-login-remember">
              <input
                type="checkbox"
                checked={remember}
                disabled={busy}
                onChange={e => setRemember(e.target.checked)}
              />
              <span>Lembrar senha no cofre do sistema</span>
            </label>
            <p className="fe-login-hint">
              A senha vai direto para o sistema e, se lembrada, fica no cofre de senhas da sua
              sessão, nunca em arquivo do Pulse.
            </p>
          </div>
        )}

        {error && (
          <p className="fe-banner is-error" role="alert">
            {error}
          </p>
        )}

        <div className="fe-modal-actions">
          <button type="button" className="fe-pill-btn" disabled={busy} onClick={onCancel}>
            Cancelar
          </button>
          <button
            type="submit"
            className="fe-pill-btn is-accent"
            disabled={busy || (!native && username.trim() === "")}
          >
            {busy ? "Entrando…" : native ? "Entrar…" : "Entrar"}
          </button>
        </div>
      </form>
    </div>
  );
}
