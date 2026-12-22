// Lógica pura da Barra Superior webview do Pulse Shell (Linux).
// A coleta vem de `get_shell_topbar_snapshot` (src-tauri/src/custom_dock/linux_topbar.rs);
// aqui ficam só filtros e formatação, sem inventar zero quando falta leitura.
import type { PlatformOs } from "./platform";
import type { TopBarWidgetId } from "./betaFeatures";

export type ShellQuotaChip = { label: string; tooltip: string; severity: number };

export type ShellPeripheralChip = {
  label: string;
  tooltip: string;
  lowBattery: boolean;
  kind: string;
};

export type ShellMediaSummary = {
  id: string;
  playerName: string;
  title: string;
  artist: string | null;
  artDataUrl: string | null;
  isPlaying: boolean;
};

export type ShellTopbarSnapshot = {
  supported: boolean;
  widgets: string[];
  cpuPercent: number | null;
  ramPercent: number | null;
  ramDetail: string | null;
  gpuPercent: number | null;
  netRxBps: number | null;
  netTxBps: number | null;
  volumePercent: number | null;
  volumeMuted: boolean | null;
  volumeUnavailableReason: string | null;
  battery: { percent: number; charging: boolean } | null;
  /** Interface da rota padrão: `wifi`, `ethernet`, `other` ou `offline`. */
  netKind: ShellNetKind | null;
  netInterface: string | null;
  /** Brilho da tela interna; `null` sem tela interna ligada. */
  brightnessPercent: number | null;
  peripheralEnabled: boolean;
  peripherals: ShellPeripheralChip[];
  quotas: ShellQuotaChip[];
  media: ShellMediaSummary | null;
  theme: string;
};

/** Popups do `tray-flyout` aceitos pelo backend (`custom_dock::popup_mode`). */
export type ShellPopupMode =
  | "audio"
  | "media"
  | "quotas"
  | "clock"
  | "peripherals"
  | "cpu"
  | "ram"
  | "gpu"
  | "network"
  | "brightness"
  | "transcripts"
  | "github";

export type ShellNetKind = "wifi" | "ethernet" | "other" | "offline";

const NET_KINDS: readonly ShellNetKind[] = ["wifi", "ethernet", "other", "offline"];

/** Rótulo da conexão principal no título do widget de rede. */
export function netKindLabel(kind: ShellNetKind | null, iface: string | null): string {
  switch (kind) {
    case "wifi":
      return `Wi-Fi (${iface ?? "?"})`;
    case "ethernet":
      return `Cabo (${iface ?? "?"})`;
    case "other":
      return `Conectado por ${iface ?? "outra interface"}`;
    case "offline":
      return "Sem conexão";
    default:
      return "Rede";
  }
}

/** Próximo brilho pela roda do mouse (passos de 5%, nunca abaixo de 1%). */
export function nextBrightnessLevel(current: number | null | undefined, deltaY: number): number | null {
  if (current == null || !Number.isFinite(current) || deltaY === 0) return null;
  const next = current + (deltaY < 0 ? 5 : -5);
  return Math.min(100, Math.max(1, Math.round(next)));
}

/**
 * Widgets que só existem no Windows. A bandeja (`tray`) existe nos dois: no Windows
 * espelha o Shell_NotifyIcon; no Linux o Pulse é host StatusNotifierItem
 * (`linux_tray.rs`) e lista os ícones dos apps ao lado da bandeja do Plasma.
 */
const WINDOWS_ONLY_WIDGETS: readonly TopBarWidgetId[] = [];

export type ShellTrayItem = {
  key: string;
  title: string;
  icon: string | null;
  needsAttention: boolean;
  isMenu: boolean;
};

/** Valida a resposta de `get_shell_tray_items`; itens malformados são descartados. */
export function parseShellTrayItems(value: unknown): ShellTrayItem[] {
  const raw = value as { supported?: unknown; items?: unknown } | null;
  if (raw == null || typeof raw !== "object" || raw.supported !== true || !Array.isArray(raw.items)) return [];
  const out: ShellTrayItem[] = [];
  for (const entry of raw.items as Record<string, unknown>[]) {
    if (entry == null || typeof entry !== "object" || typeof entry.key !== "string" || entry.key === "") continue;
    out.push({
      key: entry.key,
      title: typeof entry.title === "string" && entry.title !== "" ? entry.title : entry.key,
      icon: typeof entry.icon === "string" && entry.icon.startsWith("data:image/") ? entry.icon : null,
      needsAttention: entry.needsAttention === true,
      isMenu: entry.isMenu === true,
    });
  }
  return out;
}

/** Botão do mouse (`MouseEvent.button`) para o clique do StatusNotifierItem. */
export function trayButtonName(button: number): "primary" | "secondary" | "middle" | null {
  if (button === 0) return "primary";
  if (button === 2) return "secondary";
  if (button === 1) return "middle";
  return null;
}

/** Widgets que a barra Win32 não desenha (notebook no Linux: brilho e bateria). */
const NON_WINDOWS_WIDGETS: readonly TopBarWidgetId[] = ["brightness", "battery"];

export function isTopBarWidgetAvailable(id: TopBarWidgetId, os: PlatformOs): boolean {
  if (os === "windows") return !NON_WINDOWS_WIDGETS.includes(id);
  return !WINDOWS_ONLY_WIDGETS.includes(id);
}

/** Mantém a ordem configurada e descarta o que a plataforma não desenha. */
export function visibleTopBarWidgets(widgets: readonly string[], os: PlatformOs): TopBarWidgetId[] {
  const known: readonly TopBarWidgetId[] = [
    "media",
    "cpu",
    "ram",
    "gpu",
    "network",
    "peripherals",
    "quotas",
    "tray",
    "volume",
    "brightness",
    "battery",
    "clock",
  ];
  const seen = new Set<TopBarWidgetId>();
  const out: TopBarWidgetId[] = [];
  for (const raw of widgets) {
    const id = known.find(item => item === raw);
    if (!id || seen.has(id) || !isTopBarWidgetAvailable(id, os)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}

/** Popup aberto pelo clique simples em cada widget (volume usa clique direito). */
export function popupModeForWidget(id: TopBarWidgetId): ShellPopupMode | null {
  switch (id) {
    case "media":
    case "cpu":
    case "ram":
    case "gpu":
    case "network":
    case "quotas":
    case "peripherals":
    case "clock":
    case "brightness":
      return id;
    default:
      return null;
  }
}

/** Widgets cujo duplo clique abre o módulo Desempenho. */
export function opensPerformanceOnDoubleClick(id: TopBarWidgetId): boolean {
  return id === "cpu" || id === "ram" || id === "gpu" || id === "network";
}

const finite = (value: number | null | undefined): value is number =>
  typeof value === "number" && Number.isFinite(value);

export function formatPercent(value: number | null | undefined): string {
  return finite(value) ? `${Math.round(Math.min(100, Math.max(0, value)))}%` : "—";
}

/** Mesmo formato compacto da barra Win32 (`format_rate_compact`). */
export function formatRateCompact(bytesPerSec: number | null | undefined): string {
  if (!finite(bytesPerSec) || bytesPerSec < 0) return "—";
  if (bytesPerSec >= 1_048_576) return `${(bytesPerSec / 1_048_576).toFixed(1)}M`;
  if (bytesPerSec >= 1024) return `${Math.round(bytesPerSec / 1024)}K`;
  return `${Math.round(bytesPerSec)}B`;
}

/** Novo volume (0..1) ao girar a roda: 2% por passo, sempre dentro da faixa. */
export function nextVolumeLevel(currentPercent: number | null | undefined, deltaY: number): number | null {
  if (!finite(currentPercent) || deltaY === 0) return null;
  const step = deltaY < 0 ? 2 : -2;
  return Math.min(100, Math.max(0, Math.round(currentPercent) + step)) / 100;
}

const WEEKDAYS = ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"];
const MONTHS = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];

/** "Seg 30 nov 14:05", no estilo da barra do macOS. */
export function formatShellClock(date: Date): string {
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  return `${WEEKDAYS[date.getDay()]} ${date.getDate()} ${MONTHS[date.getMonth()]} ${hh}:${mm}`;
}

/** Reordena `widgets` movendo `fromId` para a posição de `toId`; retorna `null` se não houver mudança. */
export function reorderTopBarWidgets(
  widgets: readonly TopBarWidgetId[],
  fromId: TopBarWidgetId,
  toId: TopBarWidgetId,
): TopBarWidgetId[] | null {
  if (fromId === toId) return null;
  const fromIndex = widgets.indexOf(fromId);
  const toIndex = widgets.indexOf(toId);
  if (fromIndex < 0 || toIndex < 0) return null;
  const next = [...widgets];
  const [moved] = next.splice(fromIndex, 1);
  next.splice(toIndex, 0, moved);
  return next;
}

/** Valida a resposta do backend; formatos inesperados viram `null`. */
export function parseShellTopbarSnapshot(value: unknown): ShellTopbarSnapshot | null {
  const raw = value as Record<string, unknown> | null;
  if (raw == null || typeof raw !== "object" || raw.supported !== true) return null;
  const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : null);
  const text = (v: unknown) => (typeof v === "string" && v.trim() !== "" ? v : null);
  const list = (v: unknown) => (Array.isArray(v) ? v : []);
  const battery = raw.battery as Record<string, unknown> | null | undefined;
  return {
    supported: true,
    widgets: list(raw.widgets).filter((w): w is string => typeof w === "string"),
    cpuPercent: num(raw.cpuPercent),
    ramPercent: num(raw.ramPercent),
    ramDetail: text(raw.ramDetail),
    gpuPercent: num(raw.gpuPercent),
    netRxBps: num(raw.netRxBps),
    netTxBps: num(raw.netTxBps),
    volumePercent: num(raw.volumePercent),
    volumeMuted: typeof raw.volumeMuted === "boolean" ? raw.volumeMuted : null,
    volumeUnavailableReason: text(raw.volumeUnavailableReason),
    battery:
      battery && typeof battery === "object" && num(battery.percent) != null
        ? { percent: num(battery.percent) as number, charging: battery.charging === true }
        : null,
    netKind: NET_KINDS.find(kind => kind === raw.netKind) ?? null,
    netInterface: text(raw.netInterface),
    brightnessPercent: num(raw.brightnessPercent),
    peripheralEnabled: raw.peripheralEnabled === true,
    peripherals: list(raw.peripherals)
      .filter((p): p is Record<string, unknown> => p != null && typeof p === "object")
      .filter(p => typeof p.label === "string")
      .map(p => ({
        label: p.label as string,
        tooltip: typeof p.tooltip === "string" ? p.tooltip : "",
        lowBattery: p.lowBattery === true,
        kind: typeof p.kind === "string" ? p.kind : "other",
      })),
    quotas: list(raw.quotas)
      .filter((q): q is Record<string, unknown> => q != null && typeof q === "object")
      .filter(q => typeof q.label === "string")
      .map(q => ({
        label: q.label as string,
        tooltip: typeof q.tooltip === "string" ? q.tooltip : "",
        severity: num(q.severity) ?? 0,
      })),
    media: (() => {
      const m = raw.media as Record<string, unknown> | null | undefined;
      if (m == null || typeof m !== "object" || m.isPlaying !== true) return null;
      const id = text(m.id);
      const title = text(m.title);
      if (!id || !title) return null;
      const art = text(m.artDataUrl);
      return {
        id,
        playerName: text(m.playerName) ?? "Player",
        title,
        artist: text(m.artist),
        artDataUrl: art && art.startsWith("data:image/") ? art : null,
        isPlaying: true,
      };
    })(),
    theme: raw.theme === "dark" ? "dark" : "light",
  };
}
