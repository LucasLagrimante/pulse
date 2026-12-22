import { invoke } from "@tauri-apps/api/core";
import { Download, Music, Pause, Play, Trash2 } from "lucide-react";
import { type MouseEvent, type PointerEvent, useCallback, useEffect, useRef, useState } from "react";
import {
  countLabel,
  EMPTY_DOCK_WIDGETS_DATA,
  formatDockClock,
  parseDockWidgetsData,
  percentLabel,
  trashLabel,
  type DockWidgetId,
  type DockWidgetsData,
} from "./shellDockModel";

const WIDGETS_POLL_MS = 2000;
const CLOCK_TICK_MS = 15_000;

/** Leituras dos widgets ligados; sem widgets, não consulta nada. */
export function useDockWidgetsData(enabled: readonly DockWidgetId[]): [DockWidgetsData, (next: unknown) => void] {
  const [data, setData] = useState<DockWidgetsData>(EMPTY_DOCK_WIDGETS_DATA);
  const active = enabled.length > 0;
  const accept = useCallback((value: unknown) => setData(parseDockWidgetsData(value)), []);

  useEffect(() => {
    if (!active) {
      setData(EMPTY_DOCK_WIDGETS_DATA);
      return undefined;
    }
    let disposed = false;
    let timer = 0;
    const loop = () => {
      invoke<unknown>("get_shell_dock_widgets")
        .then(value => {
          if (!disposed) accept(value);
        })
        .catch(() => undefined)
        .finally(() => {
          if (!disposed) timer = window.setTimeout(loop, WIDGETS_POLL_MS);
        });
    };
    loop();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [active, accept]);

  return [data, accept];
}

function useClock(enabled: boolean): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    if (!enabled) return undefined;
    const timer = window.setInterval(() => setNow(new Date()), CLOCK_TICK_MS);
    return () => window.clearInterval(timer);
  }, [enabled]);
  return now;
}

/** Texto da dica de cada widget (mesmo conteúdo da Dock do Windows). */
export function widgetLabel(widget: DockWidgetId, data: DockWidgetsData, now: Date): string {
  switch (widget) {
    case "media": {
      const media = data.media;
      if (!media) return "Tocador de mídia";
      const title = media.title.trim() || media.playerName || "Mídia";
      const state = media.isPlaying ? "" : " (pausado)";
      return media.artist ? `${title} — ${media.artist}${state}` : `${title}${state}`;
    }
    case "system":
      return `CPU ${percentLabel(data.cpuPercent)} · RAM ${percentLabel(data.ramPercent)}`;
    case "quotas":
      return data.quotas?.tooltip || "Cotas de IA";
    case "github":
      return data.github?.tooltip || "GitHub";
    case "clock":
      return formatDockClock(now).date;
    case "downloads":
      return "Downloads";
    case "trash":
      return trashLabel(data.trashItems, data.trashBytes);
  }
}

type MeterProps = { label: string; value: number | null; text?: string; alert?: boolean };

function Meter({ label, value, text, alert }: MeterProps) {
  const width = value == null ? 0 : Math.min(100, Math.max(0, value));
  return (
    <span className="shell-dock-meter">
      <span className="shell-dock-meter-row">
        <b>{label}</b>
        <span>{text ?? percentLabel(value)}</span>
      </span>
      <span className="shell-dock-meter-track">
        {/* Sem leitura, o trilho fica vazio: nada de barra em 0% fingida. */}
        {value != null && <i className={alert ? "is-alert" : undefined} style={{ width: `${width}%` }} />}
      </span>
    </span>
  );
}

type DockWidgetProps = {
  widget: DockWidgetId;
  data: DockWidgetsData;
  width: number;
  height: number;
  onActivate: (widget: DockWidgetId, element: HTMLElement) => void;
  onMenu: (widget: DockWidgetId, event: MouseEvent<HTMLElement>) => void;
  dragging: boolean;
  onDragStart: (widget: DockWidgetId, event: PointerEvent<HTMLElement>) => void;
};

/** Um widget da Dock: botão com dica, clique e menu de contexto próprios. */
export function DockWidget({
  widget,
  data,
  width,
  height,
  onActivate,
  onMenu,
  dragging,
  onDragStart,
}: DockWidgetProps) {
  const now = useClock(widget === "clock");
  const ref = useRef<HTMLButtonElement>(null);
  const label = widgetLabel(widget, data, now);
  const iconPx = Math.round(height * 0.5);

  let body;
  switch (widget) {
    case "media": {
      const media = data.media;
      body = (
        <span className="shell-dock-widget-tile shell-dock-widget-media">
          {media?.artDataUrl ? (
            <img src={media.artDataUrl} alt="" draggable={false} />
          ) : (
            <Music size={iconPx} aria-hidden="true" />
          )}
          <span className={`shell-dock-media-badge${media?.isPlaying ? " is-playing" : ""}`} aria-hidden="true">
            {media?.isPlaying ? <Pause size={10} /> : <Play size={10} />}
          </span>
        </span>
      );
      break;
    }
    case "system":
      body = (
        <span className="shell-dock-widget-tile shell-dock-widget-system">
          <Meter label="CPU" value={data.cpuPercent} />
          <Meter label="RAM" value={data.ramPercent} />
        </span>
      );
      break;
    case "quotas": {
      const rows = data.quotas?.rows ?? [];
      body = (
        <span className="shell-dock-widget-tile shell-dock-widget-system">
          {rows.length === 0 ? (
            <Meter label="Cotas IA" value={null} />
          ) : (
            rows.map((row, index) => (
              <Meter
                key={`${index}-${row.name}`}
                label={row.name}
                value={row.remainingPercent}
                text={row.value}
                alert={row.severity > 0}
              />
            ))
          )}
        </span>
      );
      break;
    }
    case "github": {
      const severity = data.github?.severity ?? 0;
      body = (
        <>
          <span className="shell-dock-widget-tile shell-dock-widget-github">
            <span className="shell-dock-meter-row">
              <b>PRs</b>
              <span>{countLabel(data.github?.openPrs ?? null)}</span>
            </span>
            <span className="shell-dock-meter-row">
              <b>Revisar</b>
              <span>{countLabel(data.github?.reviewRequests ?? null)}</span>
            </span>
          </span>
          {severity > 0 && (
            <i className={`shell-dock-github-dot${severity > 1 ? " is-alert" : ""}`} aria-hidden="true" />
          )}
        </>
      );
      break;
    }
    case "clock": {
      const clock = formatDockClock(now);
      body = (
        <span className="shell-dock-widget-tile shell-dock-widget-clock">
          <strong>{clock.time}</strong>
          <small>{clock.date}</small>
        </span>
      );
      break;
    }
    case "downloads":
      body = (
        <span className="shell-dock-widget-tile shell-dock-widget-folder">
          <Download size={iconPx} aria-hidden="true" />
        </span>
      );
      break;
    case "trash":
      body = (
        <span className={`shell-dock-widget-tile shell-dock-widget-folder${(data.trashItems ?? 0) > 0 ? " is-full" : ""}`}>
          <Trash2 size={iconPx} aria-hidden="true" />
        </span>
      );
      break;
  }

  return (
    <button
      ref={ref}
      type="button"
      className={`shell-dock-item shell-dock-widget${dragging ? " is-dragging" : ""}`}
      onPointerDown={event => onDragStart(widget, event)}
      data-widget={widget}
      style={{ width, height }}
      aria-label={label}
      onClick={() => {
        if (ref.current) onActivate(widget, ref.current);
      }}
      onContextMenu={event => {
        event.preventDefault();
        onMenu(widget, event);
      }}
    >
      <span className="shell-dock-label">{label}</span>
      {body}
    </button>
  );
}
