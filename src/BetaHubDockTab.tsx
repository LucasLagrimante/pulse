import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  GripVertical,
  PanelBottom,
  Pin,
  PinOff,
  RefreshCw,
  RotateCcw,
  X,
} from "lucide-react";
import { useState } from "react";
import {
  DEFAULT_DOCK_WIDGETS,
  DOCK_WIDGET_CATALOG,
  TOP_BAR_WIDGET_CATALOG,
  type BetaFeaturesConfig,
  type DockAppCandidate,
  type DockStatus,
  type DockWidgetId,
  type TopBarWidgetId,
} from "./betaFeatures";
import {
  quotaCreditsKey,
  quotaProviderAutoKey,
  quotaWindowKey,
  quotaWindowOptionLabel,
  quotaWindowOptionValue,
} from "./quotaSelection";
import { formatUsd, planLabel } from "./subscriptionHelpers";
import { quantia } from "./appShared";
import type { QuotaProviderOption } from "./BetaHub";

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

export function BetaHubDockTab({
  config,
  busyKey,
  candidates,
  candidatesError,
  displayedWidgets,
  inactiveWidgets,
  activeWidgetIds,
  dockAvailable,
  dockSupported,
  dockStatus,
  isLinux,
  topBarOnly,
  loadingCandidates,
  loadCandidates,
  peripheralOptions,
  pinnedEntries,
  quotaOptions,
  selectedPeripheralEntries,
  selectedPeripheralIds,
  selectedQuotaEntries,
  selectedQuotaKeys,
  unpinnedCandidates,
  handleDockPatch,
  handleMoveDisplayedWidget,
  handleMovePinned,
  handleMoveTopBarPeripheral,
  handleMoveTopBarQuota,
  handleMoveWidget,
  handleRestoreTaskbar,
  handleToggleFeature,
  handleTogglePin,
  handleToggleTopBarPeripheral,
  handleToggleTopBarQuota,
  handleToggleWidget,
}: BetaHubDockTabProps) {
  const dockWidgets = config.dockWidgets ?? DEFAULT_DOCK_WIDGETS;
  const [dragWidget, setDragWidget] = useState<TopBarWidgetId | null>(null);
  const [dragOverWidget, setDragOverWidget] = useState<TopBarWidgetId | null>(null);
  const [dragPinned, setDragPinned] = useState<string | null>(null);
  const [dragOverPinned, setDragOverPinned] = useState<string | null>(null);
  const [dragQuota, setDragQuota] = useState<string | null>(null);
  const [dragOverQuota, setDragOverQuota] = useState<string | null>(null);
  const [dragPeripheral, setDragPeripheral] = useState<string | null>(null);
  const [dragOverPeripheral, setDragOverPeripheral] = useState<string | null>(null);

  return (
        <div
          role="tabpanel"
          id="beta-panel-dock"
          aria-labelledby="beta-tab-dock"
          className="beta-panel"
        >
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
                  {isLinux ? (
                    <p>
                      Adiciona uma Barra Superior com a marca do Pulse e widgets fixados (CPU, RAM,
                      GPU, rede, periféricos, cotas de IA, volume e relógio) e uma Dock inferior com
                      apps fixados e janelas abertas, no monitor principal. No X11 as duas reservam a
                      área da tela; no KDE Plasma o painel nativo é ocultado e restaurado ao desligar.
                    </p>
                  ) : topBarOnly ? (
                    <p>
                      Adiciona uma Barra Superior com a marca do Pulse e widgets fixados no topo do
                      monitor principal.
                    </p>
                  ) : (
                    <p>
                      Substitui a barra de tarefas do Windows automaticamente por uma Barra Superior com
                      bandeja e widgets fixados + Dock flutuante em Rust + Direct2D, reservando a área
                      útil da tela e mantendo watchdog reversível de restauração.
                    </p>
                  )}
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

                  {/* Opções da Dock e da barra nativa: só no Windows. */}
                  {dockAvailable && (<>
                  <div className="beta-dock-controls">
                    <label className="beta-option-row">
                      <div>
                        <strong>Auto-ocultar Dock</strong>
                        <span>
                          Recolhe a Dock quando não estiver em uso e libera a área inferior da tela;
                          revela ao encostar na borda inferior.
                        </span>
                      </div>
                      <input
                        type="checkbox"
                        aria-label="Auto-ocultar Dock"
                        checked={config.dockAutoHide}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockAutoHide", { dockAutoHide: e.target.checked })
                        }
                      />
                    </label>

                    {isLinux && (
                      <label className="beta-option-row">
                        <div>
                          <strong>Ocultar os painéis do KDE Plasma</strong>
                          <span>
                            Ligado por padrão com o Shell. Encolhe todos os painéis do Plasma para a
                            espessura mínima (~10 px) enquanto o Shell está ativo, liberando a área da tela.
                            Se algo não funcionar no seu ambiente, desmarque esta opção, use &quot;Restaurar
                            painel do Plasma agora&quot; ou feche o Pulse (o painel volta sozinho, inclusive
                            após uma queda).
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

                    <label className="beta-option-row">
                      <div>
                        <strong>Ampliação de ícones (efeito macOS)</strong>
                        <span>Aumenta suavemente os ícones próximos ao cursor.</span>
                      </div>
                      <input
                        type="checkbox"
                        aria-label="Ampliação de ícones na Dock"
                        checked={config.dockMagnification}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockMagnification", {
                            dockMagnification: e.target.checked,
                          })
                        }
                      />
                    </label>

                    <label className="beta-option-row">
                      <div>
                        <strong>Separar janelas em ícones próprios</strong>
                        <span>
                          Apps com mais de uma janela (VS Code, Discord, navegador) ganham um
                          ícone por janela na Dock, em vez de um ícone com contador.
                        </span>
                      </div>
                      <input
                        type="checkbox"
                        aria-label="Separar janelas em ícones próprios na Dock"
                        checked={config.dockSeparateWindows ?? false}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockSeparateWindows", {
                            dockSeparateWindows: e.target.checked,
                          })
                        }
                      />
                    </label>

                    <div className="beta-slider-row">
                      <div className="beta-slider-label">
                        <strong>Tamanho base dos ícones</strong>
                        <span>{config.dockIconSize} px</span>
                      </div>
                      <input
                        type="range"
                        min={32}
                        max={64}
                        step={2}
                        aria-label="Tamanho base dos ícones da Dock"
                        value={config.dockIconSize}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockIconSize", {
                            dockIconSize: Number(e.target.value),
                          })
                        }
                      />
                    </div>

                    <fieldset className="beta-dock-widgets" aria-label="Widgets da Dock">
                      <legend>
                        <strong>Widgets da Dock</strong>
                        <span>Ficam à direita dos apps, na ordem abaixo.</span>
                      </legend>
                      {DOCK_WIDGET_CATALOG.map(widget => {
                        const enabled = dockWidgets.includes(widget.id);
                        return (
                          <label key={widget.id} className="beta-option-row">
                            <div>
                              <strong>{widget.label}</strong>
                              <span>{widget.description}</span>
                            </div>
                            <input
                              type="checkbox"
                              aria-label={`Widget ${widget.label} na Dock`}
                              checked={enabled}
                              disabled={!config.customDock || busyKey != null}
                              onChange={e =>
                                void handleDockPatch(`dockWidget:${widget.id}`, {
                                  dockWidgets: e.target.checked
                                    ? DOCK_WIDGET_CATALOG.map(w => w.id).filter(
                                        id => id === widget.id || dockWidgets.includes(id),
                                      )
                                    : dockWidgets.filter(id => id !== widget.id),
                                })
                              }
                            />
                          </label>
                        );
                      })}
                    </fieldset>
                  </div>

                  <div className="beta-dock-actions">
                    <button
                      type="button"
                      className="beta-btn-emergency"
                      disabled={busyKey === "restore"}
                      onClick={() => void handleRestoreTaskbar()}
                    >
                      <RotateCcw size={14} aria-hidden="true" />
                      {isLinux ? "Restaurar painel do Plasma agora" : "Restaurar barra do Windows agora"}
                    </button>
                    <span className="beta-dock-hint">
                      {isLinux
                        ? "Ativar o Pulse Shell oculta os painéis do KDE Plasma (desmarque a opção acima para mantê-los); ao desmarcá-la, ao sair do Pulse ou em caso de queda o painel original é restaurado."
                        : "Ativar o Pulse Shell oculta a barra do Windows automaticamente; ao desligar ou em caso de queda, o watchdog restaura a barra e a área útil."}
                    </span>
                  </div>
                  </>)}

                  {/* ---------------- Widgets fixados da Barra Superior ---------------- */}
                  <div className="beta-pinned-section">
                    <div className="beta-pinned-head">
                      <h4>Barra Superior — Widgets Fixados</h4>
                      <span className="beta-section-meta">Arraste ou use ↑ / ↓ para ordenar</span>
                    </div>

                    {displayedWidgets.length === 0 ? (
                      <p className="beta-unavailable">
                        Nenhum widget fixado na Barra Superior. Marque qualquer item abaixo para fixar.
                      </p>
                    ) : (
                      <ul className="beta-order-list" aria-label="Widgets ativos na Barra Superior">
                        {displayedWidgets.map((widget, index) => (
                          <li
                            key={widget.id}
                            draggable={busyKey == null}
                            onDragStart={() => setDragWidget(widget.id)}
                            onDragOver={e => {
                              e.preventDefault();
                              if (dragWidget && dragWidget !== widget.id) {
                                setDragOverWidget(widget.id);
                              }
                            }}
                            onDragLeave={() => {
                              if (dragOverWidget === widget.id) setDragOverWidget(null);
                            }}
                            onDrop={e => {
                              e.preventDefault();
                              const fromIdx = dragWidget ? activeWidgetIds.indexOf(dragWidget) : -1;
                              const toIdx = activeWidgetIds.indexOf(widget.id);
                              setDragWidget(null);
                              setDragOverWidget(null);
                              if (fromIdx >= 0 && fromIdx !== toIdx) {
                                void handleMoveWidget(fromIdx, toIdx);
                              }
                            }}
                            onDragEnd={() => {
                              setDragWidget(null);
                              setDragOverWidget(null);
                            }}
                            className={`beta-order-row ${
                              dragWidget === widget.id ? "is-dragging" : ""
                            } ${dragOverWidget === widget.id ? "is-drag-over" : ""}`}
                          >
                            <div className="beta-order-main">
                              <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                              {widget.locked ? (
                                <span
                                  className="beta-status-chip"
                                  title="Sempre presente na Barra Superior; arraste ou use ↑ / ↓ para posicionar."
                                >
                                  FIXO
                                </span>
                              ) : (
                                <input
                                  type="checkbox"
                                  className="beta-row-check"
                                  aria-label={`Exibir widget ${widget.label} na Barra Superior`}
                                  checked
                                  disabled={busyKey != null}
                                  onChange={e => void handleToggleWidget(widget.id, e.target.checked)}
                                />
                              )}
                              <div className="beta-candidate-info">
                                <strong>{widget.label}</strong>
                                <span>{widget.description}</span>
                              </div>
                            </div>
                            <div className="beta-order-actions">
                              <button
                                type="button"
                                className="beta-move-btn"
                                aria-label={`Mover widget ${widget.label} para cima`}
                                disabled={index === 0 || busyKey != null}
                                onClick={() =>
                                  void handleMoveDisplayedWidget(widget.id, displayedWidgets[index - 1]?.id)
                                }
                              >
                                <ArrowUp size={13} aria-hidden="true" />
                              </button>
                              <button
                                type="button"
                                className="beta-move-btn"
                                aria-label={`Mover widget ${widget.label} para baixo`}
                                disabled={index === displayedWidgets.length - 1 || busyKey != null}
                                onClick={() =>
                                  void handleMoveDisplayedWidget(widget.id, displayedWidgets[index + 1]?.id)
                                }
                              >
                                <ArrowDown size={13} aria-hidden="true" />
                              </button>
                            </div>
                          </li>
                        ))}
                      </ul>
                    )}

                    {inactiveWidgets.length > 0 && (
                      <ul className="beta-order-list beta-order-list-inactive" aria-label="Widgets disponíveis para a Barra Superior">
                        {inactiveWidgets.map(widget => (
                          <li key={widget.id} className="beta-order-row is-inactive">
                            <div className="beta-order-main">
                              <input
                                type="checkbox"
                                className="beta-row-check"
                                aria-label={`Exibir widget ${widget.label} na Barra Superior`}
                                checked={false}
                                disabled={busyKey != null}
                                onChange={e => void handleToggleWidget(widget.id, e.target.checked)}
                              />
                              <div className="beta-candidate-info">
                                <strong>{widget.label}</strong>
                                <span>{widget.description}</span>
                              </div>
                            </div>
                          </li>
                        ))}
                      </ul>
                    )}

                    {activeWidgetIds.includes("quotas") &&
                      (quotaOptions.length > 0 || selectedQuotaEntries.length > 0) && (
                      <div className="beta-subpicker" role="group" aria-label="Cotas de IA exibidas na Barra Superior">
                        <div className="beta-subpicker-head">
                          <strong>Cotas de IA fixas na Barra Superior</strong>
                          <span>
                            {selectedQuotaKeys.length === 0
                              ? "Automático (menor cota restante)"
                              : quantia(selectedQuotaKeys.length, "cota fixada", "cotas fixadas")}
                          </span>
                        </div>
                        <p className="beta-subpicker-hint">
                          Marque uma ou mais janelas. Cada seleção vira um chip com provedor,
                          duração da janela e percentual restante.
                        </p>
                        {selectedQuotaEntries.length > 0 && (
                          <div className="beta-suborder">
                            <div className="beta-suborder-head">
                              <span>Ordem na Barra Superior</span>
                              <span className="beta-section-meta">Arraste ou use ↑ / ↓ para ordenar</span>
                            </div>
                            <ul
                              className="beta-order-list beta-suborder-list"
                              aria-label="Ordem das cotas de IA na Barra Superior"
                            >
                              {selectedQuotaEntries.map((entry, index) => (
                                <li
                                  key={entry.key}
                                  draggable={busyKey == null}
                                  onDragStart={() => setDragQuota(entry.key)}
                                  onDragOver={e => {
                                    e.preventDefault();
                                    if (dragQuota && dragQuota !== entry.key) {
                                      setDragOverQuota(entry.key);
                                    }
                                  }}
                                  onDragLeave={() => {
                                    if (dragOverQuota === entry.key) setDragOverQuota(null);
                                  }}
                                  onDrop={e => {
                                    e.preventDefault();
                                    const fromIdx = dragQuota ? selectedQuotaKeys.indexOf(dragQuota) : -1;
                                    const toIdx = index;
                                    setDragQuota(null);
                                    setDragOverQuota(null);
                                    if (fromIdx >= 0 && fromIdx !== toIdx) {
                                      void handleMoveTopBarQuota(fromIdx, toIdx);
                                    }
                                  }}
                                  onDragEnd={() => {
                                    setDragQuota(null);
                                    setDragOverQuota(null);
                                  }}
                                  className={`beta-order-row beta-suborder-row ${
                                    dragQuota === entry.key ? "is-dragging" : ""
                                  } ${dragOverQuota === entry.key ? "is-drag-over" : ""}`}
                                >
                                  <div className="beta-order-main">
                                    <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                                    <span className="beta-suborder-index">{index + 1}</span>
                                    <div className="beta-suborder-label">
                                      <strong>{entry.label}</strong>
                                      {entry.detail && <span>{entry.detail}</span>}
                                    </div>
                                  </div>
                                  <div className="beta-order-actions">
                                    <button
                                      type="button"
                                      className="beta-move-btn"
                                      aria-label={`Mover cota ${entry.label} para cima`}
                                      disabled={index === 0 || busyKey != null}
                                      onClick={() => void handleMoveTopBarQuota(index, index - 1)}
                                    >
                                      <ArrowUp size={13} aria-hidden="true" />
                                    </button>
                                    <button
                                      type="button"
                                      className="beta-move-btn"
                                      aria-label={`Mover cota ${entry.label} para baixo`}
                                      disabled={index === selectedQuotaEntries.length - 1 || busyKey != null}
                                      onClick={() => void handleMoveTopBarQuota(index, index + 1)}
                                    >
                                      <ArrowDown size={13} aria-hidden="true" />
                                    </button>
                                    <button
                                      type="button"
                                      className="beta-move-btn is-remove"
                                      aria-label={`Remover cota ${entry.label} da Barra Superior`}
                                      disabled={busyKey != null}
                                      onClick={() => void handleToggleTopBarQuota(entry.key)}
                                    >
                                      <X size={13} aria-hidden="true" />
                                    </button>
                                  </div>
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                        {quotaOptions.map(provider => {
                          const plan = planLabel(provider.plan);
                          const autoKey = quotaProviderAutoKey(provider.id);
                          const autoActive = selectedQuotaKeys.includes(autoKey);
                          return (
                            <div className="beta-quota-group" key={provider.id}>
                              <div className="beta-quota-group-head">
                                <strong>{provider.provider}</strong>
                                {plan && <span>{plan}</span>}
                              </div>
                              <div className="beta-chip-list">
                                {provider.windows.length > 0 && (
                                  <button
                                    type="button"
                                    className={`beta-chip-toggle${autoActive ? " is-active" : ""}`}
                                    aria-pressed={autoActive}
                                    aria-label={`Fixar a menor cota de ${provider.provider} na Barra Superior`}
                                    title="Mostra a janela com a menor cota restante deste provedor."
                                    disabled={busyKey != null}
                                    onClick={() => void handleToggleTopBarQuota(autoKey)}
                                  >
                                    Menor cota do provedor
                                  </button>
                                )}
                                {provider.windows.map(window => {
                                  const key = quotaWindowKey(provider.id, window);
                                  const active = selectedQuotaKeys.includes(key);
                                  const value = quotaWindowOptionValue(window);
                                  return (
                                    <button
                                      key={key}
                                      type="button"
                                      className={`beta-chip-toggle${active ? " is-active" : ""}`}
                                      aria-pressed={active}
                                      aria-label={`Fixar ${provider.provider} · ${window.label} na Barra Superior`}
                                      title={`${provider.provider} · ${window.label} — ${value}${
                                        window.unavailableReason ? `\n${window.unavailableReason}` : ""
                                      }`}
                                      disabled={busyKey != null}
                                      onClick={() => void handleToggleTopBarQuota(key)}
                                    >
                                      {quotaWindowOptionLabel(window)} · {value}
                                    </button>
                                  );
                                })}
                                {provider.creditsRemaining != null && (
                                  <button
                                    type="button"
                                    className={`beta-chip-toggle${
                                      selectedQuotaKeys.includes(quotaCreditsKey(provider.id))
                                        ? " is-active"
                                        : ""
                                    }`}
                                    aria-pressed={selectedQuotaKeys.includes(quotaCreditsKey(provider.id))}
                                    aria-label={`Fixar saldo de ${provider.provider} na Barra Superior`}
                                    disabled={busyKey != null}
                                    onClick={() => void handleToggleTopBarQuota(quotaCreditsKey(provider.id))}
                                  >
                                    Saldo em dólares · {formatUsd(provider.creditsRemaining)}
                                  </button>
                                )}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}

                    {config.peripheralBattery &&
                      activeWidgetIds.includes("peripherals") &&
                      (peripheralOptions.length > 0 || selectedPeripheralEntries.length > 0) && (
                        <div className="beta-subpicker" role="group" aria-label="Periféricos exibidos na Barra Superior">
                          <div className="beta-subpicker-head">
                            <strong>Baterias de periféricos fixas na Barra Superior</strong>
                            <span>
                              {selectedPeripheralIds.length === 0
                                ? "Automático (menor bateria)"
                                : quantia(selectedPeripheralIds.length, "selecionado", "selecionados")}
                            </span>
                          </div>
                          {selectedPeripheralEntries.length > 0 && (
                            <div className="beta-suborder">
                              <div className="beta-suborder-head">
                                <span>Ordem na Barra Superior</span>
                                <span className="beta-section-meta">Arraste ou use ↑ / ↓ para ordenar</span>
                              </div>
                              <ul
                                className="beta-order-list beta-suborder-list"
                                aria-label="Ordem dos periféricos na Barra Superior"
                              >
                                {selectedPeripheralEntries.map((dev, index) => (
                                  <li
                                    key={dev.id}
                                    draggable={busyKey == null}
                                    onDragStart={() => setDragPeripheral(dev.id)}
                                    onDragOver={e => {
                                      e.preventDefault();
                                      if (dragPeripheral && dragPeripheral !== dev.id) {
                                        setDragOverPeripheral(dev.id);
                                      }
                                    }}
                                    onDragLeave={() => {
                                      if (dragOverPeripheral === dev.id) setDragOverPeripheral(null);
                                    }}
                                    onDrop={e => {
                                      e.preventDefault();
                                      const fromIdx = dragPeripheral
                                        ? selectedPeripheralIds.indexOf(dragPeripheral)
                                        : -1;
                                      const toIdx = index;
                                      setDragPeripheral(null);
                                      setDragOverPeripheral(null);
                                      if (fromIdx >= 0 && fromIdx !== toIdx) {
                                        void handleMoveTopBarPeripheral(fromIdx, toIdx);
                                      }
                                    }}
                                    onDragEnd={() => {
                                      setDragPeripheral(null);
                                      setDragOverPeripheral(null);
                                    }}
                                    className={`beta-order-row beta-suborder-row ${
                                      dragPeripheral === dev.id ? "is-dragging" : ""
                                    } ${dragOverPeripheral === dev.id ? "is-drag-over" : ""}`}
                                  >
                                    <div className="beta-order-main">
                                      <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                                      <span className="beta-suborder-index">{index + 1}</span>
                                      <div className="beta-suborder-label">
                                        <strong>{dev.name}</strong>
                                      </div>
                                    </div>
                                    <div className="beta-order-actions">
                                      <button
                                        type="button"
                                        className="beta-move-btn"
                                        aria-label={`Mover periférico ${dev.name} para cima`}
                                        disabled={index === 0 || busyKey != null}
                                        onClick={() => void handleMoveTopBarPeripheral(index, index - 1)}
                                      >
                                        <ArrowUp size={13} aria-hidden="true" />
                                      </button>
                                      <button
                                        type="button"
                                        className="beta-move-btn"
                                        aria-label={`Mover periférico ${dev.name} para baixo`}
                                        disabled={index === selectedPeripheralEntries.length - 1 || busyKey != null}
                                        onClick={() => void handleMoveTopBarPeripheral(index, index + 1)}
                                      >
                                        <ArrowDown size={13} aria-hidden="true" />
                                      </button>
                                      <button
                                        type="button"
                                        className="beta-move-btn is-remove"
                                        aria-label={`Remover periférico ${dev.name} da Barra Superior`}
                                        disabled={busyKey != null}
                                        onClick={() => void handleToggleTopBarPeripheral(dev.id)}
                                      >
                                        <X size={13} aria-hidden="true" />
                                      </button>
                                    </div>
                                  </li>
                                ))}
                              </ul>
                            </div>
                          )}
                          {peripheralOptions.length > 0 && (
                            <div className="beta-chip-list">
                              {peripheralOptions.map(dev => {
                                const active = selectedPeripheralIds.includes(dev.id);
                                return (
                                  <button
                                    key={dev.id}
                                    type="button"
                                    className={`beta-chip-toggle${active ? " is-active" : ""}`}
                                    aria-pressed={active}
                                    disabled={busyKey != null}
                                    onClick={() => void handleToggleTopBarPeripheral(dev.id)}
                                  >
                                    {dev.name}
                                  </button>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      )}
                  </div>

                  {/* ---------------- Aplicativos fixados (ordenáveis) + Janelas abertas ---------------- */}
                  {dockAvailable && (config.customDock || pinnedEntries.length > 0) && (
                    <div className="beta-pinned-section">
                      <div className="beta-pinned-head">
                        <h4>Aplicativos fixados na Dock (ordem de exibição)</h4>
                        {config.customDock && (
                          <button
                            type="button"
                            className="beta-btn-small"
                            disabled={loadingCandidates}
                            onClick={() => void loadCandidates()}
                          >
                            <RefreshCw size={12} aria-hidden="true" />
                            Atualizar lista
                          </button>
                        )}
                      </div>

                      {pinnedEntries.length === 0 ? (
                        <p className="beta-unavailable">
                          Nenhum aplicativo fixado ainda. Fixe um app abaixo ou pelo menu de contexto
                          na Dock.
                        </p>
                      ) : (
                        <ul className="beta-order-list" aria-label="Aplicativos fixados na Dock">
                          {pinnedEntries.map((app, index) => (
                            <li
                              key={app.exePath}
                              draggable={busyKey == null}
                              onDragStart={() => setDragPinned(app.exePath)}
                              onDragOver={e => {
                                e.preventDefault();
                                if (dragPinned && dragPinned !== app.exePath) {
                                  setDragOverPinned(app.exePath);
                                }
                              }}
                              onDragLeave={() => {
                                if (dragOverPinned === app.exePath) setDragOverPinned(null);
                              }}
                              onDrop={e => {
                                e.preventDefault();
                                const fromIdx = dragPinned
                                  ? pinnedEntries.findIndex(item => item.exePath === dragPinned)
                                  : -1;
                                const toIdx = index;
                                setDragPinned(null);
                                setDragOverPinned(null);
                                if (fromIdx >= 0 && fromIdx !== toIdx) {
                                  void handleMovePinned(fromIdx, toIdx);
                                }
                              }}
                              onDragEnd={() => {
                                setDragPinned(null);
                                setDragOverPinned(null);
                              }}
                              className={`beta-order-row ${
                                dragPinned === app.exePath ? "is-dragging" : ""
                              } ${dragOverPinned === app.exePath ? "is-drag-over" : ""}`}
                            >
                              <div className="beta-order-main">
                                <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                                <div className="beta-candidate-info">
                                  <strong>{app.name}</strong>
                                  <span title={app.exePath}>
                                    {app.isRunning ? "Em execução" : "Fixado"} · {app.exePath}
                                  </span>
                                </div>
                              </div>
                              <div className="beta-order-actions">
                                <button
                                  type="button"
                                  className="beta-move-btn"
                                  aria-label={`Mover aplicativo ${app.name} para cima`}
                                  disabled={index === 0 || busyKey != null}
                                  onClick={() => void handleMovePinned(index, index - 1)}
                                >
                                  <ArrowUp size={13} aria-hidden="true" />
                                </button>
                                <button
                                  type="button"
                                  className="beta-move-btn"
                                  aria-label={`Mover aplicativo ${app.name} para baixo`}
                                  disabled={index === pinnedEntries.length - 1 || busyKey != null}
                                  onClick={() => void handleMovePinned(index, index + 1)}
                                >
                                  <ArrowDown size={13} aria-hidden="true" />
                                </button>
                                <button
                                  type="button"
                                  className="beta-pin-btn is-pinned"
                                  disabled={busyKey != null}
                                  onClick={() => void handleTogglePin(app.exePath, true)}
                                >
                                  <PinOff size={13} aria-hidden="true" />
                                  Desafixar
                                </button>
                              </div>
                            </li>
                          ))}
                        </ul>
                      )}

                      {config.customDock && (
                        <>
                          <div className="beta-pinned-head beta-subhead">
                            <h4>
                              {isLinux ? "Aplicativos disponíveis para fixar" : "Janelas abertas disponíveis para fixar"}
                            </h4>
                          </div>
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
                                    disabled={busyKey != null}
                                    onClick={() => void handleTogglePin(app.exePath, false)}
                                  >
                                    <Pin size={13} aria-hidden="true" />
                                    Fixar
                                  </button>
                                </li>
                              ))}
                            </ul>
                          )}
                        </>
                      )}
                    </div>
                  )}
                </>
              )}
            </div>
          </article>
        </div>
  );
}
