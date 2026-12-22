import {
  AlertTriangle,
  AppWindow,
  PanelBottom,
  PanelTop,
  RotateCcw,
  type LucideIcon,
} from "lucide-react";
import { useState, type KeyboardEvent } from "react";
import type {
  BetaFeaturesConfig,
  DockAppCandidate,
  DockStatus,
  DockWidgetId,
  TOP_BAR_WIDGET_CATALOG,
  TopBarWidgetId,
} from "./betaFeatures";
import type { QuotaProviderOption } from "./BetaHub";
import { quantia } from "./appShared";
import { ShellAppsPanel } from "./betaShell/ShellAppsPanel";
import { ShellDockPanel } from "./betaShell/ShellDockPanel";
import { ShellTopBarPanel } from "./betaShell/ShellTopBarPanel";
import "./BetaHubShell.css";

export type DockPatch = Partial<{
  dockAutoHide: boolean;
  dockHideNativeTaskbar: boolean;
  dockMagnification: boolean;
  dockSeparateWindows: boolean;
  dockIconSize: number;
  dockPinnedApps: string[];
  dockWidgets: DockWidgetId[];
  topBarWidgets: TopBarWidgetId[];
  topBarQuotaProviders: string[];
  topBarQuotaWindows: string[];
  topBarPeripheralDevices: string[];
}>;

export type BetaFeatureKey =
  | "peripheralBattery"
  | "customDock"
  | "pulseRunner"
  | "pulseRunnerWinKey"
  | "pulseAssistant"
  | "windowSwitcher";

/** Item do catálogo da Barra Superior, como o dock consome. */
export type DockWidget = (typeof TOP_BAR_WIDGET_CATALOG)[number];

export type BetaHubDockTabProps = {
  config: BetaFeaturesConfig;
  busyKey: string | null;
  candidates: DockAppCandidate[];
  /** Falha da varredura de candidatos; a lista vazia nesse caso não é "nada disponível". */
  candidatesError: string | null;
  displayedWidgets: DockWidget[];
  inactiveWidgets: DockWidget[];
  activeWidgetIds: TopBarWidgetId[];
  dockAvailable: boolean;
  dockSupported: boolean;
  dockStatus: DockStatus | null;
  isLinux: boolean;
  topBarOnly: boolean;
  loadingCandidates: boolean;
  loadCandidates: () => Promise<void>;
  peripheralOptions: { id: string; name: string }[];
  pinnedEntries: { exePath: string; name: string; isRunning: boolean }[];
  quotaOptions: QuotaProviderOption[];
  selectedPeripheralEntries: { id: string; name: string }[];
  selectedPeripheralIds: string[];
  selectedQuotaEntries: { key: string; label: string; detail: string | null }[];
  selectedQuotaKeys: string[];
  unpinnedCandidates: DockAppCandidate[];
  handleDockPatch: (key: string, patch: DockPatch) => Promise<void>;
  handleMoveDisplayedWidget: (fromId: TopBarWidgetId, toId: TopBarWidgetId | undefined) => Promise<void>;
  handleMovePinned: (fromIndex: number, toIndex: number) => Promise<void>;
  handleMoveTopBarPeripheral: (fromIndex: number, toIndex: number) => Promise<void>;
  handleMoveTopBarQuota: (fromIndex: number, toIndex: number) => Promise<void>;
  handleMoveWidget: (fromIndex: number, toIndex: number) => Promise<void>;
  handleRestoreTaskbar: () => Promise<void>;
  handleToggleFeature: (feature: BetaFeatureKey, enabled: boolean) => Promise<void>;
  handleTogglePin: (exePath: string, currentlyPinned: boolean) => Promise<void>;
  handleToggleTopBarPeripheral: (deviceId: string) => Promise<void>;
  handleToggleTopBarQuota: (key: string) => Promise<void>;
  handleToggleWidget: (id: TopBarWidgetId, enabled: boolean) => Promise<void>;
};

type ShellTab = "topbar" | "dock" | "apps";

export function BetaHubDockTab(props: BetaHubDockTabProps) {
  const {
    config,
    busyKey,
    displayedWidgets,
    pinnedEntries,
    dockAvailable,
    dockSupported,
    dockStatus,
    isLinux,
    topBarOnly,
    handleDockPatch,
    handleRestoreTaskbar,
    handleToggleFeature,
  } = props;
  const [selectedTab, setSelectedTab] = useState<ShellTab>("topbar");

  const tabs: { id: ShellTab; label: string; caption: string; Icon: LucideIcon }[] = [
    {
      id: "topbar",
      label: "Barra Superior",
      caption: quantia(displayedWidgets.length, "widget", "widgets"),
      Icon: PanelTop,
    },
    ...(dockAvailable
      ? [
          { id: "dock" as const, label: "Dock", caption: "Comportamento e widgets", Icon: PanelBottom },
          {
            id: "apps" as const,
            label: "Aplicativos",
            caption: quantia(pinnedEntries.length, "fixado", "fixados"),
            Icon: AppWindow,
          },
        ]
      : []),
  ];
  const activeTab = tabs.some(tab => tab.id === selectedTab) ? selectedTab : "topbar";

  const handleTabKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const current = tabs.findIndex(tab => tab.id === activeTab);
    let next: number | null = null;
    if (event.key === "ArrowRight") next = (current + 1) % tabs.length;
    else if (event.key === "ArrowLeft") next = (current - 1 + tabs.length) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    if (next == null) return;
    event.preventDefault();
    setSelectedTab(tabs[next].id);
    document.getElementById(`beta-shell-tab-${tabs[next].id}`)?.focus();
  };

  return (
    <div role="tabpanel" id="beta-panel-dock" aria-labelledby="beta-tab-dock" className="beta-panel">
      <article className="beta-card" aria-labelledby="beta-dock-title">
        <header className="beta-card-header">
          <div className="beta-card-identity">
            <span className="beta-card-icon">
              <PanelBottom size={18} aria-hidden="true" />
            </span>
            <div>
              <div className="beta-title-row">
                <h3 id="beta-dock-title">
                  {topBarOnly
                    ? "Pulse Shell: Barra Superior estilo macOS"
                    : "Pulse Shell: Barra Superior + Dock estilo macOS"}
                </h3>
                <span className="beta-badge">{isLinux ? "BETA · LINUX" : "BETA · WINDOWS"}</span>
              </div>
              <p>
                {isLinux
                  ? "Barra Superior e Dock no monitor principal. No X11 reservam a área da tela; no KDE Plasma o painel nativo é ocultado e restaurado ao desligar."
                  : topBarOnly
                    ? "Barra Superior com a marca do Pulse e widgets fixados no topo do monitor principal."
                    : "Substitui a barra de tarefas do Windows por uma Barra Superior e uma Dock, com restauração automática por watchdog."}
              </p>
            </div>
          </div>
          <label className="beta-switch">
            <input
              type="checkbox"
              aria-label={
                isLinux
                  ? "Ativar Pulse Shell (Barra Superior + Dock)"
                  : topBarOnly
                    ? "Ativar Barra Superior do Pulse Shell"
                    : "Ativar Dock estilo macOS"
              }
              checked={config.customDock}
              disabled={!dockSupported || busyKey === "customDock"}
              onChange={e => void handleToggleFeature("customDock", e.target.checked)}
            />
            <span>{config.customDock ? "ATIVADA" : "DESATIVADA"}</span>
          </label>
        </header>

        <div className="beta-card-body">
          {!dockSupported ? (
            <p className="beta-unavailable" role="status">
              {dockStatus?.unavailableReason ??
                "A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11."}
            </p>
          ) : (
            <>
              <div className="beta-shell-status">
                <div className="beta-dock-telemetry">
                  <span className={`beta-status-chip ${dockStatus?.running ? "is-on" : ""}`}>
                    {dockStatus?.running ? (dockAvailable ? "DOCK ATIVA" : "BARRA ATIVA") : "INATIVA"}
                  </span>
                  <span className="beta-status-chip">MOTOR: {dockStatus?.engine ?? "Win32 + Direct2D"}</span>
                  {dockStatus?.running && dockAvailable && (
                    <span className="beta-status-chip">
                      {dockStatus.itemCount} {dockStatus.itemCount === 1 ? "ITEM" : "ITENS"}
                    </span>
                  )}
                  {dockStatus?.watchdogActive && (
                    <span className="beta-status-chip is-on">WATCHDOG ATIVO</span>
                  )}
                  {dockStatus?.nativeTaskbarHidden && (
                    <span className="beta-status-chip is-warn">
                      {isLinux ? "PAINEL DO PLASMA OCULTO" : "TASKBAR NATIVA OCULTA"}
                    </span>
                  )}
                </div>
                {dockAvailable && (
                  <button
                    type="button"
                    className="beta-btn-emergency"
                    title={
                      isLinux
                        ? "O painel original também volta ao sair do Pulse ou em caso de queda."
                        : "A barra do Windows também volta ao desligar o Shell ou em caso de queda."
                    }
                    disabled={busyKey === "restore"}
                    onClick={() => void handleRestoreTaskbar()}
                  >
                    <RotateCcw size={14} aria-hidden="true" />
                    {isLinux ? "Restaurar painel do Plasma agora" : "Restaurar barra do Windows agora"}
                  </button>
                )}
              </div>

              {dockStatus?.lastError && (
                <p className="beta-alert beta-alert-error" role="alert">
                  <AlertTriangle size={14} aria-hidden="true" />
                  <span>{dockStatus.lastError}</span>
                </p>
              )}

              {dockStatus?.platformNote && (
                <p className="beta-dock-hint" role="note">
                  {dockStatus.platformNote}
                </p>
              )}

              {isLinux && dockAvailable && (
                <label className="beta-option-row">
                  <div>
                    <strong>Ocultar os painéis do KDE Plasma</strong>
                    <span>
                      Encolhe os painéis para ~10 px enquanto o Shell está ativo. Desmarque para
                      mantê-los; ao sair do Pulse ou em caso de queda eles voltam sozinhos.
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    aria-label="Ocultar o painel do KDE Plasma"
                    checked={config.dockHideNativeTaskbar}
                    disabled={!config.customDock || busyKey != null}
                    onChange={e =>
                      void handleDockPatch("dockHideNativeTaskbar", {
                        dockHideNativeTaskbar: e.target.checked,
                      })
                    }
                  />
                </label>
              )}

              {tabs.length > 1 && (
                <div
                  className="beta-shell-tabs"
                  role="tablist"
                  aria-label="Seções do Pulse Shell"
                  onKeyDown={handleTabKeyDown}
                >
                  {tabs.map(({ id, label, caption, Icon }) => (
                    <button
                      key={id}
                      type="button"
                      role="tab"
                      id={`beta-shell-tab-${id}`}
                      aria-selected={activeTab === id}
                      aria-controls={`beta-shell-panel-${id}`}
                      tabIndex={activeTab === id ? 0 : -1}
                      className={`beta-shell-tab${activeTab === id ? " is-active" : ""}`}
                      onClick={() => setSelectedTab(id)}
                    >
                      <span className="beta-shell-tab-icon" aria-hidden="true">
                        <Icon size={16} />
                      </span>
                      <span className="beta-shell-tab-text">
                        <strong>{label}</strong>
                        <small>{caption}</small>
                      </span>
                    </button>
                  ))}
                </div>
              )}

              <div
                className="beta-shell-panel"
                role={tabs.length > 1 ? "tabpanel" : undefined}
                id={`beta-shell-panel-${activeTab}`}
                aria-labelledby={tabs.length > 1 ? `beta-shell-tab-${activeTab}` : undefined}
              >
                {activeTab === "topbar" && <ShellTopBarPanel {...props} />}
                {activeTab === "dock" && <ShellDockPanel {...props} />}
                {activeTab === "apps" && <ShellAppsPanel {...props} />}
              </div>
            </>
          )}
        </div>
      </article>
    </div>
  );
}
