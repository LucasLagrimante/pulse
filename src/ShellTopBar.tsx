import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowDownUp,
  BatteryCharging,
  BatteryMedium,
  Bluetooth,
  Cpu,
  EthernetPort,
  Folder,
  Gamepad2,
  Gpu,
  Headphones,
  Keyboard,
  MemoryStick,
  Mouse,
  PenTool,
  Sparkles,
  Sun,
  Volume1,
  Volume2,
  VolumeX,
  Wifi,
  WifiOff,
  type LucideIcon,
} from "lucide-react";
import { type MouseEvent, type WheelEvent, useCallback, useEffect, useRef, useState } from "react";
import type { BetaFeaturesConfig, TopBarWidgetId } from "./betaFeatures";
import { PulseMark } from "./Identity";
import { usePlatform } from "./platform";
import {
  formatPercent,
  formatRateCompact,
  formatShellClock,
  netKindLabel,
  nextBrightnessLevel,
  nextVolumeLevel,
  opensPerformanceOnDoubleClick,
  parseShellTopbarSnapshot,
  parseShellTrayItems,
  popupModeForWidget,
  trayButtonName,
  visibleTopBarWidgets,
  type ShellTopbarSnapshot,
  type ShellTrayItem,
} from "./shellTopBarModel";
import "./ShellTopBar.css";

const POLL_MS = 2000;
/** Mesmo atraso da barra Win32: separa clique simples de duplo clique. */
const CLICK_DELAY_MS = 220;

const ignore = () => undefined;

function useClock(): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    let timer = 0;
    const tick = () => {
      setNow(new Date());
      timer = window.setTimeout(tick, 60_000 - (Date.now() % 60_000) + 50);
    };
    timer = window.setTimeout(tick, 60_000 - (Date.now() % 60_000) + 50);
    return () => window.clearTimeout(timer);
  }, []);
  return now;
}

function useTopbarSnapshot(): [ShellTopbarSnapshot | null, (opts?: { forceVolume?: boolean; forcePeripherals?: boolean }) => void] {
  const [snapshot, setSnapshot] = useState<ShellTopbarSnapshot | null>(null);
  const disposed = useRef(false);

  const refresh = useCallback((opts?: { forceVolume?: boolean; forcePeripherals?: boolean }) => {
    invoke<unknown>("get_shell_topbar_snapshot", {
      forceVolume: opts?.forceVolume ?? false,
      forcePeripherals: opts?.forcePeripherals ?? false,
    })
      .then(value => {
        if (!disposed.current) setSnapshot(parseShellTopbarSnapshot(value));
      })
      .catch(ignore);
  }, []);

  useEffect(() => {
    disposed.current = false;
    let timer = 0;
    const loop = () => {
      refresh();
      timer = window.setTimeout(loop, POLL_MS);
    };
    loop();
    let unlisten: (() => void) | undefined;
    listen<BetaFeaturesConfig>("pulse://beta-features-changed", () => {
      refresh({ forcePeripherals: true });
    })
      .then(cleanup => {
        if (disposed.current) cleanup();
        else unlisten = cleanup;
      })
      .catch(ignore);
    return () => {
      disposed.current = true;
      window.clearTimeout(timer);
      if (unlisten) unlisten();
    };
  }, [refresh]);

  return [snapshot, refresh];
}

/** Ícones da bandeja do sistema (StatusNotifierItem); só consulta com o widget ativo. */
function useTrayItems(enabled: boolean): ShellTrayItem[] {
  const [items, setItems] = useState<ShellTrayItem[]>([]);
  useEffect(() => {
    if (!enabled) {
      setItems([]);
      return undefined;
    }
    let disposed = false;
    let timer = 0;
    const loop = () => {
      invoke<unknown>("get_shell_tray_items")
        .then(value => {
          if (disposed) return;
          const next = parseShellTrayItems(value);
          setItems(prev => (JSON.stringify(prev) === JSON.stringify(next) ? prev : next));
        })
        .catch(ignore)
        .finally(() => {
          if (!disposed) timer = window.setTimeout(loop, POLL_MS);
        });
    };
    loop();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [enabled]);
  return items;
}

type Chip = {
  key: string;
  widget: TopBarWidgetId;
  Icon?: LucideIcon;
  text: string;
  title: string;
  severity?: number;
};

function peripheralIcon(kind: string): LucideIcon {
  switch (kind) {
    case "mouse":
      return Mouse;
    case "keyboard":
      return Keyboard;
    case "headset":
      return Headphones;
    case "controller":
      return Gamepad2;
    case "stylus":
      return PenTool;
    default:
      return Bluetooth;
  }
}

function chipsForWidget(id: TopBarWidgetId, snapshot: ShellTopbarSnapshot, clock: Date): Chip[] {
  switch (id) {
    case "cpu":
      return [{ key: id, widget: id, Icon: Cpu, text: formatPercent(snapshot.cpuPercent), title: "CPU — clique: apps que mais consomem; duplo clique: Desempenho" }];
    case "ram":
      return [{ key: id, widget: id, Icon: MemoryStick, text: formatPercent(snapshot.ramPercent), title: snapshot.ramDetail ?? "RAM indisponível" }];
    case "gpu":
      return [{
        key: id,
        widget: id,
        Icon: Gpu,
        text: formatPercent(snapshot.gpuPercent),
        title: snapshot.gpuPercent == null ? "GPU: o driver não expõe uso no Linux" : "GPU — duplo clique: Desempenho",
      }];
    case "network": {
      const Icon =
        snapshot.netKind === "wifi"
          ? Wifi
          : snapshot.netKind === "ethernet"
            ? EthernetPort
            : snapshot.netKind === "offline"
              ? WifiOff
              : ArrowDownUp;
      return [{
        key: id,
        widget: id,
        Icon,
        text: `↓${formatRateCompact(snapshot.netRxBps)} ↑${formatRateCompact(snapshot.netTxBps)}`,
        title: `${netKindLabel(snapshot.netKind, snapshot.netInterface)} — clique: conexões e Wi-Fi; duplo clique: Desempenho`,
      }];
    }
    case "peripherals":
      if (!snapshot.peripheralEnabled) return [];
      if (snapshot.peripherals.length === 0) {
        return [{
          key: `${id}-empty`,
          widget: id,
          Icon: Mouse,
          text: "Perif. —",
          title: "Nenhum periférico com bateria medida (clique para abrir)",
          severity: 0,
        }];
      }
      return snapshot.peripherals.map((dev, index) => ({
        key: `${id}-${index}`,
        widget: id,
        Icon: peripheralIcon(dev.kind),
        text: dev.label,
        title: dev.tooltip,
        severity: dev.lowBattery ? 1 : 0,
      }));
    case "quotas":
      return snapshot.quotas.map((quota, index) => ({
        key: `${id}-${index}`,
        widget: id,
        Icon: Sparkles,
        text: quota.label,
        title: quota.tooltip,
        severity: quota.severity,
      }));
    case "volume": {
      const muted = snapshot.volumeMuted === true;
      const level = snapshot.volumePercent;
      const Icon = muted ? VolumeX : level != null && level < 40 ? Volume1 : Volume2;
      return [{
        key: id,
        widget: id,
        Icon,
        text: muted ? "Mudo" : formatPercent(level),
        title:
          snapshot.volumeUnavailableReason ??
          "Volume — clique: mudo; roda: ajusta; botão direito: painel de áudio",
      }];
    }
    case "clock":
      return [{ key: id, widget: id, text: formatShellClock(clock), title: clock.toLocaleString("pt-BR") }];
    default:
      return [];
  }
}

/** Barra Superior do Pulse Shell renderizada em webview (Linux). */
export function ShellTopBar() {
  const platform = usePlatform();
  const clock = useClock();
  const [snapshot, refresh] = useTopbarSnapshot();
  const clickTimer = useRef(0);
  const trayEnabled = snapshot ? visibleTopBarWidgets(snapshot.widgets, platform.os).includes("tray") : false;
  const trayItems = useTrayItems(trayEnabled);

  useEffect(() => () => window.clearTimeout(clickTimer.current), []);

  const clickTray = (item: ShellTrayItem, event: MouseEvent<HTMLElement>) => {
    const button = trayButtonName(event.button);
    if (!button) return;
    event.preventDefault();
    const rect = event.currentTarget.getBoundingClientRect();
    void invoke("shell_tray_click", { key: item.key, button, anchorX: rect.left + rect.width / 2 }).catch(ignore);
  };

  const openPopup = (widget: TopBarWidgetId, target: HTMLElement) => {
    const mode = widget === "volume" ? "audio" : popupModeForWidget(widget);
    if (!mode) return;
    const rect = target.getBoundingClientRect();
    void invoke("shell_topbar_toggle_popup", { mode, anchorX: rect.left + rect.width / 2 }).catch(ignore);
  };

  const handleClick = (widget: TopBarWidgetId, event: MouseEvent<HTMLButtonElement>) => {
    const target = event.currentTarget;
    if (widget === "volume") {
      const muted = snapshot?.volumeMuted === true;
      void invoke("set_audio_mixer_master", { deviceId: null, volume: null, muted: !muted })
        .then(() => refresh({ forceVolume: true }))
        .catch(ignore);
      return;
    }
    window.clearTimeout(clickTimer.current);
    if (opensPerformanceOnDoubleClick(widget)) {
      clickTimer.current = window.setTimeout(() => openPopup(widget, target), CLICK_DELAY_MS);
    } else {
      openPopup(widget, target);
    }
  };

  const handleDoubleClick = (widget: TopBarWidgetId) => {
    if (!opensPerformanceOnDoubleClick(widget)) return;
    window.clearTimeout(clickTimer.current);
    void invoke("shell_topbar_hide_popup").catch(ignore);
    void invoke("show_main_module", { module: "Desempenho" }).catch(ignore);
  };

  const handleContextMenu = (widget: TopBarWidgetId, event: MouseEvent<HTMLButtonElement>) => {
    event.preventDefault();
    if (widget === "volume") openPopup("volume", event.currentTarget);
  };

  const handleWheel = (widget: TopBarWidgetId, event: WheelEvent<HTMLButtonElement>) => {
    if (widget !== "volume") return;
    const next = nextVolumeLevel(snapshot?.volumePercent, event.deltaY);
    if (next == null) return;
    void invoke("set_audio_mixer_master", { deviceId: null, volume: next, muted: null })
      .then(() => refresh({ forceVolume: true }))
      .catch(ignore);
  };

  const brightness = snapshot?.brightnessPercent ?? null;

  const openBrightness = (target: HTMLElement) => {
    const rect = target.getBoundingClientRect();
    void invoke("shell_topbar_toggle_popup", { mode: "brightness", anchorX: rect.left + rect.width / 2 }).catch(ignore);
  };

  const handleBrightnessWheel = (event: WheelEvent<HTMLButtonElement>) => {
    const next = nextBrightnessLevel(brightness, event.deltaY);
    if (next == null) return;
    void invoke("shell_set_brightness", { percent: next }).then(() => refresh()).catch(ignore);
  };

  // O GTK abre o menu no "soltar" do botão direito: aberto no "apertar"
  // (evento `contextmenu`), o próprio soltar o fechava na mesma hora.
  const openBrandMenu = (event: MouseEvent<HTMLButtonElement>) => {
    if (event.button !== 2) return;
    event.preventDefault();
    const rect = event.currentTarget.getBoundingClientRect();
    void invoke("shell_brand_menu", { anchorX: rect.left }).catch(ignore);
  };

  const widgets = snapshot ? visibleTopBarWidgets(snapshot.widgets, platform.os) : [];
  // A bandeja vem de outro comando: o marcador "tray" guarda a posição configurada.
  const chipsFor = (ids: readonly TopBarWidgetId[]) =>
    snapshot ? ids.flatMap(id => (id === "tray" ? [] : chipsForWidget(id, snapshot, clock))) : [];
  const trayIndex = widgets.indexOf("tray");
  const chipsBeforeTray = chipsFor(trayIndex < 0 ? widgets : widgets.slice(0, trayIndex));
  const chipsAfterTray = chipsFor(trayIndex < 0 ? [] : widgets.slice(trayIndex + 1));
  const battery = snapshot?.battery ?? null;

  const renderChip = (chip: Chip) => (
    <button
      key={chip.key}
      type="button"
      className={`shell-topbar-item shell-topbar-chip${
        chip.severity === 2 ? " is-critical" : chip.severity === 1 ? " is-warning" : ""
      }${chip.widget === "clock" ? " is-clock" : ""}`}
      title={chip.title}
      data-widget={chip.widget}
      onClick={event => handleClick(chip.widget, event)}
      onDoubleClick={() => handleDoubleClick(chip.widget)}
      onContextMenu={event => handleContextMenu(chip.widget, event)}
      onWheel={event => handleWheel(chip.widget, event)}
    >
      {chip.Icon && <chip.Icon size={14} aria-hidden="true" />}
      <span>{chip.text}</span>
    </button>
  );

  return (
    <header className="shell-topbar" role="toolbar" aria-label="Barra Superior do Pulse" onContextMenu={e => e.preventDefault()}>
      <div className="shell-topbar-left">
        <button
          type="button"
          className="shell-topbar-brand"
          title="Abrir o Pulse"
          aria-label="Abrir o Pulse"
          onClick={() => void invoke("show_main_window").catch(ignore)}
          onMouseUp={openBrandMenu}
          onContextMenu={event => event.preventDefault()}
        >
          <PulseMark />
          <strong>Pulse</strong>
        </button>
        <button
          type="button"
          className="shell-topbar-item"
          title="Abrir Pulse Arquivos"
          onClick={() => void invoke("show_files_window", { initialPath: null }).catch(ignore)}
        >
          <Folder size={14} aria-hidden="true" />
          <span>Arquivos</span>
        </button>
      </div>
      <div className="shell-topbar-right">
        {chipsBeforeTray.map(renderChip)}
        {trayIndex >= 0 &&
          trayItems.map(item => (
            <button
              key={item.key}
              type="button"
              className={`shell-topbar-item shell-topbar-tray-item${item.needsAttention ? " is-warning" : ""}`}
              title={item.title}
              data-widget="tray"
              onClick={event => clickTray(item, event)}
              onMouseUp={event => {
                if (event.button !== 0) clickTray(item, event);
              }}
              onContextMenu={event => event.preventDefault()}
            >
              {item.icon ? (
                <img src={item.icon} alt="" width={16} height={16} draggable={false} />
              ) : (
                <span className="shell-topbar-tray-fallback" aria-hidden="true">
                  {item.title.slice(0, 1).toUpperCase()}
                </span>
              )}
              <span className="shell-topbar-sr">{item.title}</span>
            </button>
          ))}
        {chipsAfterTray.map(renderChip)}
        {brightness != null && (
          <button
            type="button"
            className="shell-topbar-item shell-topbar-chip"
            title="Brilho da tela — clique: ajustar; roda: ±5%"
            data-widget="brightness"
            onClick={event => openBrightness(event.currentTarget)}
            onWheel={handleBrightnessWheel}
          >
            <Sun size={14} aria-hidden="true" />
            <span>{formatPercent(brightness)}</span>
          </button>
        )}
        {battery && (
          <span className="shell-topbar-item shell-topbar-chip" title={`Bateria: ${battery.percent}%${battery.charging ? " (carregando)" : ""}`}>
            {battery.charging ? <BatteryCharging size={14} aria-hidden="true" /> : <BatteryMedium size={14} aria-hidden="true" />}
            <span>{battery.percent}%</span>
          </span>
        )}
      </div>
    </header>
  );
}
