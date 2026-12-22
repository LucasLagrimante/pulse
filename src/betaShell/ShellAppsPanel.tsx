import { GripVertical, Pin, PinOff, RefreshCw } from "lucide-react";
import type { BetaHubDockTabProps } from "../BetaHubDockTab";
import { OrderActions, useDragReorder } from "./sortable";

type Props = Pick<
  BetaHubDockTabProps,
  | "config"
  | "busyKey"
  | "candidates"
  | "candidatesError"
  | "isLinux"
  | "loadingCandidates"
  | "loadCandidates"
  | "pinnedEntries"
  | "unpinnedCandidates"
  | "handleMovePinned"
  | "handleTogglePin"
>;

/** Aba "Aplicativos": fixados na Dock (ordenáveis) e candidatos a fixar. */
export function ShellAppsPanel({
  config,
  busyKey,
  candidates,
  candidatesError,
  isLinux,
  loadingCandidates,
  loadCandidates,
  pinnedEntries,
  unpinnedCandidates,
  handleMovePinned,
  handleTogglePin,
}: Props) {
  const busy = busyKey != null;
  const rowProps = useDragReorder(
    pinnedEntries.map(app => app.exePath),
    !busy,
    handleMovePinned,
  );

  if (!config.customDock && pinnedEntries.length === 0) {
    return <p className="beta-unavailable">Ative o Pulse Shell para fixar aplicativos na Dock.</p>;
  }

  return (
    <div className="beta-shell-columns">
      <section className="beta-shell-group">
        <header>
          <strong>Fixados na Dock</strong>
          <span>Na ordem de exibição.</span>
        </header>
        {pinnedEntries.length === 0 ? (
          <p className="beta-unavailable">
            Nenhum aplicativo fixado ainda. Fixe um app da lista ao lado ou pelo menu de contexto na
            Dock.
          </p>
        ) : (
          <ul className="beta-order-list" aria-label="Aplicativos fixados na Dock">
            {pinnedEntries.map((app, index) => (
              <li key={app.exePath} {...rowProps(app.exePath)}>
                <div className="beta-order-main">
                  <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                  <div className="beta-candidate-info">
                    <strong>{app.name}</strong>
                    <span title={app.exePath}>
                      {app.isRunning ? "Em execução" : "Fixado"} · {app.exePath}
                    </span>
                  </div>
                </div>
                <OrderActions
                  name={`aplicativo ${app.name}`}
                  index={index}
                  count={pinnedEntries.length}
                  busy={busy}
                  onUp={() => void handleMovePinned(index, index - 1)}
                  onDown={() => void handleMovePinned(index, index + 1)}
                >
                  <button
                    type="button"
                    className="beta-pin-btn is-pinned"
                    disabled={busy}
                    onClick={() => void handleTogglePin(app.exePath, true)}
                  >
                    <PinOff size={13} aria-hidden="true" />
                    Desafixar
                  </button>
                </OrderActions>
              </li>
            ))}
          </ul>
        )}
      </section>

      {config.customDock && (
        <section className="beta-shell-group">
          <header className="beta-shell-group-action">
            <strong>{isLinux ? "Disponíveis para fixar" : "Janelas abertas"}</strong>
            <button
              type="button"
              className="beta-btn-small"
              disabled={loadingCandidates}
              onClick={() => void loadCandidates()}
            >
              <RefreshCw size={12} aria-hidden="true" />
              Atualizar lista
            </button>
          </header>
          {candidatesError ? (
            <p className="beta-unavailable" role="alert">
              {candidatesError}
            </p>
          ) : unpinnedCandidates.length === 0 ? (
            <p className="beta-unavailable">
              {candidates.length === 0
                ? "Nenhuma janela elegível encontrada agora. Abra um aplicativo ou clique em Atualizar lista."
                : "Todos os aplicativos abertos no momento já estão fixados na Dock."}
            </p>
          ) : (
            <ul className="beta-candidate-list">
              {unpinnedCandidates.map(app => (
                <li key={app.exePath} className="beta-candidate-row">
                  <div className="beta-candidate-info">
                    <strong>{app.name}</strong>
                    <span title={app.exePath}>
                      {app.isRunning ? "Em execução" : "Disponível"} · {app.exePath}
                    </span>
                  </div>
                  <button
                    type="button"
                    className="beta-pin-btn"
                    disabled={busy}
                    onClick={() => void handleTogglePin(app.exePath, false)}
                  >
                    <Pin size={13} aria-hidden="true" />
                    Fixar
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  );
}
