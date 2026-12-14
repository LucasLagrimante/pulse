import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { usePlatformCopy } from "./platform";
import { DialogA11y } from "./ui/dialogA11y";

export type PrivilegeLimitation = { area: string; feature: string; detail: string };

export type PrivilegeStatus = { elevated: boolean; limitations: PrivilegeLimitation[] };

type PrivilegeState =
  | { kind: "loading" }
  | { kind: "ready"; status: PrivilegeStatus }
  | { kind: "unavailable"; reason: string };

function isPrivilegeStatus(value: unknown): value is PrivilegeStatus {
  const candidate = value as PrivilegeStatus | null;
  return candidate != null && typeof candidate.elevated === "boolean" && Array.isArray(candidate.limitations);
}

// A elevação não muda enquanto o processo vive: uma consulta serve o app inteiro.
let cached: Promise<PrivilegeState> | null = null;

function loadPrivilegeStatus(): Promise<PrivilegeState> {
  cached ??= invoke<unknown>("get_privilege_status")
    .then((value): PrivilegeState =>
      isPrivilegeStatus(value)
        ? { kind: "ready", status: value }
        : { kind: "unavailable", reason: "Resposta inválida do backend" })
    .catch((error: unknown): PrivilegeState => ({ kind: "unavailable", reason: String(error) }));
  return cached;
}

/** Só para testes: descarta o resultado em cache. */
export function resetPrivilegeCache(): void {
  cached = null;
}

export function usePrivilegeStatus(): PrivilegeState {
  const [state, setState] = useState<PrivilegeState>({ kind: "loading" });
  useEffect(() => {
    let alive = true;
    void loadPrivilegeStatus().then(next => {
      if (alive) setState(next);
    });
    return () => {
      alive = false;
    };
  }, []);
  return state;
}

/** `true` só quando foi provado que o Pulse NÃO está elevado. */
export function useIsStandardUser(): boolean {
  const state = usePrivilegeStatus();
  return state.kind === "ready" && !state.status.elevated;
}

export function PrivilegeIndicator() {
  const state = usePrivilegeStatus();
  const pc = usePlatformCopy();
  const [open, setOpen] = useState(false);
  const [relaunching, setRelaunching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const panelRef = useRef<HTMLElement | null>(null);
  const panelId = useId();
  const closePanel = useCallback(() => setOpen(false), []);

  useEffect(() => {
    if (!open) return;
    const onPointer = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) closePanel();
    };
    document.addEventListener("pointerdown", onPointer);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
    };
  }, [open, closePanel]);

  const relaunch = async () => {
    setRelaunching(true);
    setError(null);
    try {
      // Se o UAC for aceito, este processo é encerrado e a cópia elevada abre.
      await invoke("relaunch_as_admin");
    } catch (reason) {
      setError(String(reason));
      setRelaunching(false);
    }
  };

  const label =
    state.kind === "loading"
      ? "VERIFICANDO"
      : state.kind === "unavailable"
        ? "INDISPONÍVEL"
        : state.status.elevated
          ? "ADMINISTRADOR"
          : pc.standardPermission;
  const tone = state.kind === "ready" ? (state.status.elevated ? "state-good" : "state-pending") : "";

  return (
    <div className="privilege-indicator" ref={rootRef}>
      <button
        type="button"
        className="privilege-trigger"
        aria-expanded={open}
        aria-controls={panelId}
        aria-label={`Permissão do Pulse: ${label.toLowerCase()}. Ver detalhes`}
        onClick={() => setOpen(value => !value)}
        ref={triggerRef}
      >
        <span>PERMISSÃO</span>
        <b className={tone}>{label}</b>
      </button>
      {open && (
        <section
          className="privilege-panel"
          id={panelId}
          role="dialog"
          aria-label="Permissão do Pulse"
          ref={panelRef}
        >
          <DialogA11y
            target={panelRef}
            onClose={closePanel}
            initialFocus={triggerRef}
            trapFocus={false}
          />
          {state.kind === "loading" && <p>Verificando o nível de permissão…</p>}
          {state.kind === "unavailable" && (
            <p>Não foi possível verificar a permissão: {state.reason}</p>
          )}
          {state.kind === "ready" && state.status.elevated && (
            <>
              <strong>Pulse em modo administrador</strong>
              <p>{pc.privilegeElevatedDetail}</p>
            </>
          )}
          {state.kind === "ready" && !state.status.elevated && !pc.canRelaunchElevated && (
            <>
              <strong>Pulse em modo usuário</strong>
              <p>O monitoramento e a maior parte das ações funcionam normalmente. Quando uma ação exigir privilégio, o sistema pede a senha de administrador na hora; o Pulse não precisa ser reiniciado.</p>
              {state.status.limitations.length > 0 && (
                <ul className="privilege-list">
                  {state.status.limitations.map(item => (
                    <li key={`${item.area}-${item.feature}`}>
                      <span className="privilege-area">{item.area.toUpperCase()}</span>
                      <b>{item.feature}</b>
                      <small>{item.detail}</small>
                    </li>
                  ))}
                </ul>
              )}
              <button type="button" className="privilege-dismiss" onClick={closePanel}>
                FECHAR
              </button>
            </>
          )}
          {state.kind === "ready" && !state.status.elevated && pc.canRelaunchElevated && (
            <>
              <strong>Pulse em modo padrão</strong>
              <p>O monitoramento e a maior parte das ações funcionam normalmente. Estas dependem de administrador:</p>
              <ul className="privilege-list">
                {state.status.limitations.map(item => (
                  <li key={`${item.area}-${item.feature}`}>
                    <span className="privilege-area">{item.area.toUpperCase()}</span>
                    <b>{item.feature}</b>
                    <small>{item.detail}</small>
                  </li>
                ))}
              </ul>
              <div className="privilege-actions">
                <button
                  type="button"
                  className="privilege-dismiss"
                  onClick={closePanel}
                  disabled={relaunching}
                >
                  AGORA NÃO
                </button>
                <button
                  type="button"
                  className="privilege-relaunch"
                  onClick={() => void relaunch()}
                  disabled={relaunching}
                >
                  {relaunching ? "AGUARDANDO O WINDOWS…" : "ATIVAR MODO ADMINISTRADOR"}
                </button>
              </div>
              <small className="privilege-note">O Windows pede confirmação (UAC). O Pulse fecha e reabre com permissão elevada.</small>
              {error && <p className="cleanup-message error" role="alert">{error}</p>}
            </>
          )}
        </section>
      )}
    </div>
  );
}
