import { DEFAULT_DOCK_WIDGETS, DOCK_WIDGET_CATALOG, insertDockWidget } from "../betaFeatures";
import type { BetaHubDockTabProps } from "../BetaHubDockTab";

type Props = Pick<BetaHubDockTabProps, "config" | "busyKey" | "handleDockPatch">;

const BEHAVIOR_OPTIONS = [
  {
    key: "dockAutoHide",
    title: "Auto-ocultar Dock",
    label: "Auto-ocultar Dock",
    description: "Recolhe quando fora de uso; reaparece ao encostar na borda inferior.",
  },
  {
    key: "dockMagnification",
    title: "Ampliação de ícones (efeito macOS)",
    label: "Ampliação de ícones na Dock",
    description: "Aumenta suavemente os ícones próximos ao cursor.",
  },
  {
    key: "dockSeparateWindows",
    title: "Separar janelas em ícones próprios",
    label: "Separar janelas em ícones próprios na Dock",
    description: "Um ícone por janela, em vez de um ícone com contador.",
  },
] as const;

/** Aba "Dock": comportamento, tamanho e widgets da Dock. */
export function ShellDockPanel({ config, busyKey, handleDockPatch }: Props) {
  const dockWidgets = config.dockWidgets ?? DEFAULT_DOCK_WIDGETS;
  const locked = !config.customDock || busyKey != null;

  return (
    <div className="beta-shell-columns">
      <fieldset className="beta-shell-group">
        <legend>
          <strong>Comportamento</strong>
        </legend>
        {BEHAVIOR_OPTIONS.map(option => (
          <label key={option.key} className="beta-option-row">
            <div>
              <strong>{option.title}</strong>
              <span>{option.description}</span>
            </div>
            <input
              type="checkbox"
              aria-label={option.label}
              checked={config[option.key] ?? false}
              disabled={locked}
              onChange={e => void handleDockPatch(option.key, { [option.key]: e.target.checked })}
            />
          </label>
        ))}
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
            disabled={locked}
            onChange={e =>
              void handleDockPatch("dockIconSize", { dockIconSize: Number(e.target.value) })
            }
          />
        </div>
      </fieldset>

      <fieldset className="beta-shell-group" aria-label="Widgets da Dock">
        <legend>
          <strong>Widgets da Dock</strong>
          <span>Ficam à direita dos apps. Arraste na própria Dock para mudar a ordem.</span>
        </legend>
        {DOCK_WIDGET_CATALOG.map(widget => (
          <label key={widget.id} className="beta-option-row">
            <div>
              <strong>{widget.label}</strong>
              <span>{widget.description}</span>
            </div>
            <input
              type="checkbox"
              aria-label={`Widget ${widget.label} na Dock`}
              checked={dockWidgets.includes(widget.id)}
              disabled={locked}
              onChange={e =>
                void handleDockPatch(`dockWidget:${widget.id}`, {
                  dockWidgets: e.target.checked
                    ? insertDockWidget(
                        dockWidgets,
                        widget.id,
                        DOCK_WIDGET_CATALOG.map(w => w.id),
                      )
                    : dockWidgets.filter(id => id !== widget.id),
                })
              }
            />
          </label>
        ))}
      </fieldset>
    </div>
  );
}
