import { GripVertical, X } from "lucide-react";
import type { ReactNode } from "react";
import { quantia } from "../appShared";
import type { BetaHubDockTabProps } from "../BetaHubDockTab";
import {
  quotaCreditsKey,
  quotaProviderAutoKey,
  quotaWindowKey,
  quotaWindowOptionLabel,
  quotaWindowOptionValue,
} from "../quotaSelection";
import { formatUsd, planLabel } from "../subscriptionHelpers";
import { OrderActions, useDragReorder } from "./sortable";

type Props = Pick<
  BetaHubDockTabProps,
  | "config"
  | "busyKey"
  | "displayedWidgets"
  | "inactiveWidgets"
  | "activeWidgetIds"
  | "peripheralOptions"
  | "quotaOptions"
  | "selectedPeripheralEntries"
  | "selectedPeripheralIds"
  | "selectedQuotaEntries"
  | "selectedQuotaKeys"
  | "handleMoveDisplayedWidget"
  | "handleMoveTopBarPeripheral"
  | "handleMoveTopBarQuota"
  | "handleMoveWidget"
  | "handleToggleTopBarPeripheral"
  | "handleToggleTopBarQuota"
  | "handleToggleWidget"
>;

/** Seção recolhível: o resumo mostra a escolha atual sem abrir a lista inteira. */
function Picker({
  title,
  summary,
  groupLabel,
  children,
}: {
  title: string;
  summary: string;
  groupLabel: string;
  children: ReactNode;
}) {
  return (
    <details className="beta-shell-picker">
      <summary>
        <strong>{title}</strong>
        <span>{summary}</span>
      </summary>
      <div className="beta-shell-picker-body" role="group" aria-label={groupLabel}>
        {children}
      </div>
    </details>
  );
}

/** Lista numerada, ordenável e removível das cotas ou periféricos fixados. */
function SelectedOrder({
  entries,
  kind,
  listLabel,
  busy,
  onMove,
  onRemove,
}: {
  entries: { id: string; label: string; detail?: string | null }[];
  kind: "cota" | "periférico";
  listLabel: string;
  busy: boolean;
  onMove: (from: number, to: number) => Promise<void>;
  onRemove: (id: string) => Promise<void>;
}) {
  const rowProps = useDragReorder(
    entries.map(entry => entry.id),
    !busy,
    onMove,
  );
  if (entries.length === 0) return null;

  return (
    <div className="beta-suborder">
      <div className="beta-suborder-head">
        <span>Ordem na Barra Superior</span>
        <span className="beta-section-meta">Arraste ou use ↑ / ↓</span>
      </div>
      <ul className="beta-order-list beta-suborder-list" aria-label={listLabel}>
        {entries.map((entry, index) => (
          <li key={entry.id} {...rowProps(entry.id, "beta-order-row beta-suborder-row")}>
            <div className="beta-order-main">
              <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
              <span className="beta-suborder-index">{index + 1}</span>
              <div className="beta-suborder-label">
                <strong>{entry.label}</strong>
                {entry.detail && <span>{entry.detail}</span>}
              </div>
            </div>
            <OrderActions
              name={`${kind} ${entry.label}`}
              index={index}
              count={entries.length}
              busy={busy}
              onUp={() => void onMove(index, index - 1)}
              onDown={() => void onMove(index, index + 1)}
            >
              <button
                type="button"
                className="beta-move-btn is-remove"
                aria-label={`Remover ${kind} ${entry.label} da Barra Superior`}
                disabled={busy}
                onClick={() => void onRemove(entry.id)}
              >
                <X size={13} aria-hidden="true" />
              </button>
            </OrderActions>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Aba "Barra Superior": widgets exibidos, ordem e o que cotas/periféricos mostram. */
export function ShellTopBarPanel({
  config,
  busyKey,
  displayedWidgets,
  inactiveWidgets,
  activeWidgetIds,
  peripheralOptions,
  quotaOptions,
  selectedPeripheralEntries,
  selectedPeripheralIds,
  selectedQuotaEntries,
  selectedQuotaKeys,
  handleMoveDisplayedWidget,
  handleMoveTopBarPeripheral,
  handleMoveTopBarQuota,
  handleMoveWidget,
  handleToggleTopBarPeripheral,
  handleToggleTopBarQuota,
  handleToggleWidget,
}: Props) {
  const busy = busyKey != null;
  const rowProps = useDragReorder(activeWidgetIds, !busy, handleMoveWidget);
  const showQuotas =
    activeWidgetIds.includes("quotas") &&
    (quotaOptions.length > 0 || selectedQuotaEntries.length > 0);
  const showPeripherals =
    config.peripheralBattery &&
    activeWidgetIds.includes("peripherals") &&
    (peripheralOptions.length > 0 || selectedPeripheralEntries.length > 0);

  const chip = (key: string, text: ReactNode, label: string, title?: string) => {
    const active = selectedQuotaKeys.includes(key);
    return (
      <button
        key={key}
        type="button"
        className={`beta-chip-toggle${active ? " is-active" : ""}`}
        aria-pressed={active}
        aria-label={label}
        title={title}
        disabled={busy}
        onClick={() => void handleToggleTopBarQuota(key)}
      >
        {text}
      </button>
    );
  };

  return (
    <>
      <div className="beta-shell-columns">
        <section className="beta-shell-group">
          <header>
            <strong>Na barra</strong>
            <span>Arraste ou use ↑ / ↓ para ordenar.</span>
          </header>
          {displayedWidgets.length === 0 ? (
            <p className="beta-unavailable">
              Nenhum widget fixado na Barra Superior. Marque um item disponível para fixar.
            </p>
          ) : (
            <ul className="beta-order-list" aria-label="Widgets ativos na Barra Superior">
              {displayedWidgets.map((widget, index) => (
                <li key={widget.id} {...rowProps(widget.id)}>
                  <div className="beta-order-main" title={widget.description}>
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
                        disabled={busy}
                        onChange={e => void handleToggleWidget(widget.id, e.target.checked)}
                      />
                    )}
                    <div className="beta-candidate-info">
                      <strong>{widget.label}</strong>
                    </div>
                  </div>
                  <OrderActions
                    name={`widget ${widget.label}`}
                    index={index}
                    count={displayedWidgets.length}
                    busy={busy}
                    onUp={() =>
                      void handleMoveDisplayedWidget(widget.id, displayedWidgets[index - 1]?.id)
                    }
                    onDown={() =>
                      void handleMoveDisplayedWidget(widget.id, displayedWidgets[index + 1]?.id)
                    }
                  />
                </li>
              ))}
            </ul>
          )}
        </section>

        <section className="beta-shell-group">
          <header>
            <strong>Disponíveis</strong>
            <span>Marque para adicionar à barra.</span>
          </header>
          {inactiveWidgets.length === 0 ? (
            <p className="beta-unavailable">Todos os widgets já estão na barra.</p>
          ) : (
            <ul
              className="beta-order-list beta-order-list-inactive"
              aria-label="Widgets disponíveis para a Barra Superior"
            >
              {inactiveWidgets.map(widget => (
                <li key={widget.id} className="beta-order-row is-inactive">
                  <label className="beta-order-main">
                    <input
                      type="checkbox"
                      className="beta-row-check"
                      aria-label={`Exibir widget ${widget.label} na Barra Superior`}
                      checked={false}
                      disabled={busy}
                      onChange={e => void handleToggleWidget(widget.id, e.target.checked)}
                    />
                    <span className="beta-candidate-info">
                      <strong>{widget.label}</strong>
                      <span>{widget.description}</span>
                    </span>
                  </label>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>

      {showQuotas && (
        <Picker
          title="Cotas de IA"
          summary={
            selectedQuotaKeys.length === 0
              ? "Automático (menor cota restante)"
              : quantia(selectedQuotaKeys.length, "cota fixada", "cotas fixadas")
          }
          groupLabel="Cotas de IA exibidas na Barra Superior"
        >
          <p className="beta-subpicker-hint">
            Cada janela marcada vira um chip com provedor, duração e percentual restante.
          </p>
          <SelectedOrder
            entries={selectedQuotaEntries.map(e => ({ id: e.key, label: e.label, detail: e.detail }))}
            kind="cota"
            listLabel="Ordem das cotas de IA na Barra Superior"
            busy={busy}
            onMove={handleMoveTopBarQuota}
            onRemove={handleToggleTopBarQuota}
          />
          {quotaOptions.map(provider => {
            const plan = planLabel(provider.plan);
            return (
              <div className="beta-quota-group" key={provider.id}>
                <div className="beta-quota-group-head">
                  <strong>{provider.provider}</strong>
                  {plan && <span>{plan}</span>}
                </div>
                <div className="beta-chip-list">
                  {provider.windows.length > 0 &&
                    chip(
                      quotaProviderAutoKey(provider.id),
                      "Menor cota do provedor",
                      `Fixar a menor cota de ${provider.provider} na Barra Superior`,
                      "Mostra a janela com a menor cota restante deste provedor.",
                    )}
                  {provider.windows.map(window => {
                    const value = quotaWindowOptionValue(window);
                    return chip(
                      quotaWindowKey(provider.id, window),
                      `${quotaWindowOptionLabel(window)} · ${value}`,
                      `Fixar ${provider.provider} · ${window.label} na Barra Superior`,
                      `${provider.provider} · ${window.label} — ${value}${
                        window.unavailableReason ? `\n${window.unavailableReason}` : ""
                      }`,
                    );
                  })}
                  {provider.creditsRemaining != null &&
                    chip(
                      quotaCreditsKey(provider.id),
                      `Saldo em dólares · ${formatUsd(provider.creditsRemaining)}`,
                      `Fixar saldo de ${provider.provider} na Barra Superior`,
                    )}
                </div>
              </div>
            );
          })}
        </Picker>
      )}

      {showPeripherals && (
        <Picker
          title="Baterias de periféricos"
          summary={
            selectedPeripheralIds.length === 0
              ? "Automático (menor bateria)"
              : quantia(selectedPeripheralIds.length, "selecionado", "selecionados")
          }
          groupLabel="Periféricos exibidos na Barra Superior"
        >
          <SelectedOrder
            entries={selectedPeripheralEntries.map(d => ({ id: d.id, label: d.name }))}
            kind="periférico"
            listLabel="Ordem dos periféricos na Barra Superior"
            busy={busy}
            onMove={handleMoveTopBarPeripheral}
            onRemove={handleToggleTopBarPeripheral}
          />
          <div className="beta-chip-list">
            {peripheralOptions.map(dev => {
              const active = selectedPeripheralIds.includes(dev.id);
              return (
                <button
                  key={dev.id}
                  type="button"
                  className={`beta-chip-toggle${active ? " is-active" : ""}`}
                  aria-pressed={active}
                  disabled={busy}
                  onClick={() => void handleToggleTopBarPeripheral(dev.id)}
                >
                  {dev.name}
                </button>
              );
            })}
          </div>
        </Picker>
      )}
    </>
  );
}
