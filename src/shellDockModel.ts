// Lógica pura da Dock webview do Pulse Shell (Linux).
// Os dados vêm de `get_shell_dock_snapshot` (src-tauri/src/custom_dock/linux_dock.rs):
// o Rust já entrega os itens agrupados por app e ordenados (fixados, depois abertos).
// Aqui ficam o parse, o layout em pixels, a ampliação no hover e o ícone de reserva.
//
// As constantes DOCK_* espelham as de `linux_dock.rs` (altura da janela e área
// reservada): mude nos dois lados.

export const DOCK_PILL_PAD = 8;
export const DOCK_MARGIN_BOTTOM = 8;
export const DOCK_LABEL_HEIGHT = 28;
export const DOCK_MAGNIFY_HEADROOM = 0.6;
export const DOCK_GAP = 6;
export const DOCK_SIDE_PAD = 10;
export const DOCK_SEPARATOR_WIDTH = 1;
export const DOCK_MAX_SCALE = 1 + DOCK_MAGNIFY_HEADROOM;
/** Distância (em ícones) a partir da qual a ampliação some. */
export const DOCK_MAGNIFY_RADIUS = 2.4;
export const DEFAULT_DOCK_ICON_SIZE = 48;

export type ShellDockItem = {
  key: string;
  name: string;
  title: string;
  iconId: string | null;
  desktopPath: string | null;
  pinned: boolean;
  running: boolean;
  active: boolean;
  minimized: boolean;
  windowCount: number;
  windowIds: number[];
};

export type ShellDockTheme = "light" | "dark";

/** Widgets da Dock, na ordem fixa de exibição (igual a `ALL_DOCK_WIDGETS` no Rust). */
export const DOCK_WIDGET_IDS = ["media", "system", "clock", "downloads", "trash"] as const;
export type DockWidgetId = (typeof DOCK_WIDGET_IDS)[number];

/** Largura de cada widget em múltiplos do ícone (igual a `WidgetKind::width_factor`). */
export const DOCK_WIDGET_WIDTH: Record<DockWidgetId, number> = {
  media: 1,
  system: 1.45,
  clock: 1.55,
  downloads: 1,
  trash: 1,
};

/** Depois disso o pulo de abertura para mesmo sem janela nova. */
export const LAUNCH_BOUNCE_TIMEOUT_MS = 10_000;

export type ShellDockSnapshot = {
  supported: boolean;
  theme: ShellDockTheme;
  iconSize: number;
  magnification: boolean;
  autoHide: boolean;
  windowsUnavailable: boolean;
  items: ShellDockItem[];
  widgets: DockWidgetId[];
};

export type DockSlot =
  | { kind: "files" }
  | { kind: "sep" }
  | { kind: "item"; index: number }
  | { kind: "widget"; widget: DockWidgetId };

export type DockLayout = {
  /** Largura da janela (px CSS): a pílula mais a folga lateral da ampliação. */
  width: number;
  height: number;
  /** Altura reservada na base da tela (a pílula mais a margem). */
  reserve: number;
  pillWidth: number;
};

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" ? (value as Record<string, unknown>) : null;
}

function parseItem(value: unknown): ShellDockItem | null {
  const raw = asRecord(value);
  if (!raw || typeof raw.key !== "string" || raw.key === "") return null;
  const name = typeof raw.name === "string" ? raw.name : raw.key;
  const ids = Array.isArray(raw.windowIds)
    ? raw.windowIds.filter((id): id is number => typeof id === "number")
    : [];
  return {
    key: raw.key,
    name,
    title: typeof raw.title === "string" && raw.title !== "" ? raw.title : name,
    iconId: typeof raw.iconId === "string" && raw.iconId !== "" ? raw.iconId : null,
    desktopPath: typeof raw.desktopPath === "string" ? raw.desktopPath : null,
    pinned: raw.pinned === true,
    running: raw.running === true,
    active: raw.active === true,
    minimized: raw.minimized === true,
    windowCount: typeof raw.windowCount === "number" ? raw.windowCount : ids.length,
    windowIds: ids,
  };
}

/** Normaliza a resposta do backend; valores ausentes viram padrões seguros. */
export function parseShellDockSnapshot(value: unknown): ShellDockSnapshot {
  const raw = asRecord(value) ?? {};
  const iconSize = typeof raw.iconSize === "number" && Number.isFinite(raw.iconSize) ? raw.iconSize : DEFAULT_DOCK_ICON_SIZE;
  const seen = new Set<string>();
  const items: ShellDockItem[] = [];
  if (Array.isArray(raw.items)) {
    for (const entry of raw.items) {
      const item = parseItem(entry);
      if (!item || seen.has(item.key)) continue;
      seen.add(item.key);
      items.push(item);
    }
  }
  return {
    supported: raw.supported === true,
    theme: raw.theme === "dark" ? "dark" : "light",
    iconSize: Math.min(128, Math.max(16, Math.round(iconSize))),
    magnification: raw.magnification !== false,
    autoHide: raw.autoHide === true,
    windowsUnavailable: raw.windowsUnavailable === true,
    items,
    widgets: parseDockWidgets(raw.widgets),
  };
}

/** Widgets ligados, sem repetição e sempre na ordem fixa. */
export function parseDockWidgets(value: unknown): DockWidgetId[] {
  if (!Array.isArray(value)) return [];
  const wanted = new Set(value.filter((id): id is string => typeof id === "string"));
  return DOCK_WIDGET_IDS.filter(id => wanted.has(id));
}

/** Evita re-renderizar a cada polling quando nada mudou. */
export function sameShellDockSnapshot(a: ShellDockSnapshot | null, b: ShellDockSnapshot | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Distância (px) que o ponteiro anda com o botão pressionado antes de virar arrasto. */
export const DOCK_DRAG_THRESHOLD = 6;

/**
 * Aplica uma ordem de chaves (arrasto ainda não refletido no snapshot) sem
 * misturar os grupos: fixados continuam antes dos abertos. Chaves desconhecidas
 * são ignoradas; itens fora de `order` mantêm a ordem relativa, no fim do grupo.
 */
export function applyDockOrder(items: readonly ShellDockItem[], order: readonly string[] | null): ShellDockItem[] {
  if (!order || order.length === 0) return [...items];
  const rank = (item: ShellDockItem) => {
    const index = order.indexOf(item.key);
    return index < 0 ? Number.MAX_SAFE_INTEGER : index;
  };
  return items
    .map((item, index) => ({ item, index }))
    .sort((a, b) => {
      if (a.item.pinned !== b.item.pinned) return a.item.pinned ? -1 : 1;
      return rank(a.item) - rank(b.item) || a.index - b.index;
    })
    .map(entry => entry.item);
}

/**
 * Posição de destino dentro do grupo do item arrastado: quantos dos outros
 * itens do grupo têm o centro à esquerda do ponteiro. Como o próprio item não
 * entra na conta, a prévia não oscila quando os vizinhos trocam de lugar.
 */
export function dockDropIndex(otherCenters: readonly number[], pointerX: number): number {
  return otherCenters.filter(center => center < pointerX).length;
}

/** Move `key` para `groupIndex` dentro do próprio grupo (fixados ou abertos). */
export function moveDockItem(items: readonly ShellDockItem[], key: string, groupIndex: number): ShellDockItem[] {
  const from = items.findIndex(item => item.key === key);
  if (from < 0) return [...items];
  const dragged = items[from];
  const rest = items.filter((_, index) => index !== from);
  const group = rest.filter(item => item.pinned === dragged.pinned);
  const target = Math.max(0, Math.min(Math.round(groupIndex), group.length));
  const groupStart = dragged.pinned ? 0 : rest.filter(item => item.pinned).length;
  rest.splice(groupStart + target, 0, dragged);
  return rest;
}

/** Mesma sequência de chaves (para saber se o snapshot já trouxe a ordem salva). */
export function sameDockOrder(items: readonly ShellDockItem[], order: readonly string[]): boolean {
  return items.length === order.length && items.every((item, index) => item.key === order[index]);
}

/**
 * Posições na pílula: botão Arquivos, separador, fixados, separador (só se
 * houver fixados e abertos não fixados) e abertos. Sem itens, só o botão.
 */
export function buildDockSlots(
  items: readonly ShellDockItem[],
  widgets: readonly DockWidgetId[] = [],
): DockSlot[] {
  const slots: DockSlot[] = [{ kind: "files" }];
  if (items.length > 0) {
    slots.push({ kind: "sep" });
    const firstRunning = items.findIndex(item => !item.pinned);
    items.forEach((_, index) => {
      if (index === firstRunning && index > 0) slots.push({ kind: "sep" });
      slots.push({ kind: "item", index });
    });
  }
  if (widgets.length > 0) {
    slots.push({ kind: "sep" });
    widgets.forEach(widget => slots.push({ kind: "widget", widget }));
  }
  return slots;
}

/** Largura de uma posição sem ampliação (widgets nunca ampliam). */
export function slotWidth(slot: DockSlot, iconSize: number): number {
  if (slot.kind === "sep") return DOCK_SEPARATOR_WIDTH;
  if (slot.kind === "widget") return Math.round(iconSize * DOCK_WIDGET_WIDTH[slot.widget]);
  return iconSize;
}

function slotsWidth(slots: readonly DockSlot[], iconSize: number): number {
  let width = 0;
  slots.forEach((slot, index) => {
    width += slotWidth(slot, iconSize);
    if (index > 0) width += DOCK_GAP;
  });
  return width;
}

/** Altura lógica da janela; igual a `linux_dock::window_height`. */
export function dockWindowHeight(iconSize: number, magnification: boolean): number {
  const headroom = magnification ? Math.round(iconSize * DOCK_MAGNIFY_HEADROOM) : 0;
  return dockReserveHeight(iconSize) + headroom + DOCK_LABEL_HEIGHT;
}

/** Área reservada na base; igual a `linux_dock::reserve_height`. */
export function dockReserveHeight(iconSize: number): number {
  return iconSize + 2 * DOCK_PILL_PAD + DOCK_MARGIN_BOTTOM;
}

export function computeDockLayout(
  slots: readonly DockSlot[],
  iconSize: number,
  magnification: boolean,
): DockLayout {
  const pillWidth = Math.ceil(slotsWidth(slots, iconSize) + 2 * DOCK_SIDE_PAD);
  // Na ampliação a pílula cresce para os dois lados; a janela já nasce com a folga.
  const side = magnification ? Math.ceil(iconSize * 1.5) + 12 : 12;
  return {
    width: pillWidth + 2 * side,
    height: dockWindowHeight(iconSize, magnification),
    reserve: dockReserveHeight(iconSize),
    pillWidth,
  };
}

/** Centro de cada posição, em px a partir do centro da pílula (sem ampliação). */
export function slotCenters(slots: readonly DockSlot[], iconSize: number): number[] {
  const total = slotsWidth(slots, iconSize);
  const centers: number[] = [];
  let cursor = -total / 2;
  slots.forEach((slot, index) => {
    if (index > 0) cursor += DOCK_GAP;
    const width = slotWidth(slot, iconSize);
    centers.push(cursor + width / 2);
    cursor += width;
  });
  return centers;
}

/** Escala de um ícone dado a distância do ponteiro: curva suave, 1 fora do raio. */
export function magnifyScale(distance: number, iconSize: number): number {
  const radius = iconSize * DOCK_MAGNIFY_RADIUS;
  const d = Math.abs(distance);
  if (!Number.isFinite(d) || radius <= 0 || d >= radius) return 1;
  const falloff = (1 + Math.cos((Math.PI * d) / radius)) / 2;
  return 1 + (DOCK_MAX_SCALE - 1) * falloff;
}

/** Tamanho em px de cada posição; sem ponteiro (ou sem ampliação) é o tamanho base. */
export function magnifiedSizes(
  slots: readonly DockSlot[],
  iconSize: number,
  pointerX: number | null,
  enabled: boolean,
): number[] {
  const centers = slotCenters(slots, iconSize);
  return slots.map((slot, index) => {
    if (slot.kind === "sep" || slot.kind === "widget") return slotWidth(slot, iconSize);
    if (!enabled || pointerX == null) return iconSize;
    return Math.round(iconSize * magnifyScale(pointerX - centers[index], iconSize));
  });
}

/**
 * Largura da pílula com a ampliação: soma das posições já ampliadas, como a Dock do
 * Windows (`dock_window::state`). A altura fica fixa e o ícone ampliado sobe acima da
 * moldura; a pílula só cresce para os lados. Sem ponteiro, igual a `computeDockLayout`.
 */
export function dockPillWidth(slots: readonly DockSlot[], sizes: readonly number[], iconSize: number): number {
  let width = 0;
  slots.forEach((slot, index) => {
    const size = sizes[index];
    width += Number.isFinite(size) && size > 0 ? size : slotWidth(slot, iconSize);
    if (index > 0) width += DOCK_GAP;
  });
  return Math.ceil(width + 2 * DOCK_SIDE_PAD);
}

/** Ícones que ainda não estão no cache, sem repetir e sem os já pedidos. */
export function missingIconIds(
  items: readonly ShellDockItem[],
  cache: Readonly<Record<string, string | null>>,
  requested: ReadonlySet<string>,
): string[] {
  const out: string[] = [];
  for (const item of items) {
    const id = item.iconId;
    if (!id || id in cache || requested.has(id) || out.includes(id)) continue;
    out.push(id);
  }
  return out;
}

/** Ícone de reserva: inicial do nome e um matiz estável. */
export function fallbackTile(name: string): { letter: string; hue: number } {
  const trimmed = name.trim();
  const letter = (Array.from(trimmed)[0] ?? "?").toUpperCase();
  let hash = 0;
  for (const ch of trimmed.toLowerCase()) hash = (hash * 31 + ch.charCodeAt(0)) % 360;
  return { letter, hue: hash };
}

/** Pontos de "em execução" sob o ícone: um por janela, no máximo três. */
export function runningDots(windowCount: number): number {
  return Math.max(0, Math.min(3, windowCount));
}

/** Leituras dos widgets (`get_shell_dock_widgets`); ausência é `null`, nunca zero. */
export type DockMediaSummary = {
  id: string;
  playerName: string;
  title: string;
  artist: string | null;
  artDataUrl: string | null;
  isPlaying: boolean;
};

export type DockWidgetsData = {
  cpuPercent: number | null;
  ramPercent: number | null;
  media: DockMediaSummary | null;
  trashItems: number | null;
  trashBytes: number | null;
};

export const EMPTY_DOCK_WIDGETS_DATA: DockWidgetsData = {
  cpuPercent: null,
  ramPercent: null,
  media: null,
  trashItems: null,
  trashBytes: null,
};

function finiteOrNull(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function parseMedia(value: unknown): DockMediaSummary | null {
  const raw = asRecord(value);
  if (!raw || typeof raw.id !== "string") return null;
  return {
    id: raw.id,
    playerName: typeof raw.playerName === "string" ? raw.playerName : "",
    title: typeof raw.title === "string" ? raw.title : "",
    artist: typeof raw.artist === "string" && raw.artist.trim() !== "" ? raw.artist : null,
    artDataUrl: typeof raw.artDataUrl === "string" && raw.artDataUrl.startsWith("data:image/") ? raw.artDataUrl : null,
    isPlaying: raw.isPlaying === true,
  };
}

export function parseDockWidgetsData(value: unknown): DockWidgetsData {
  const raw = asRecord(value) ?? {};
  return {
    cpuPercent: finiteOrNull(raw.cpuPercent),
    ramPercent: finiteOrNull(raw.ramPercent),
    media: parseMedia(raw.media),
    trashItems: finiteOrNull(raw.trashItems),
    trashBytes: finiteOrNull(raw.trashBytes),
  };
}

/** Widgets que aparecem agora: o tocador só existe com um player ativo. */
export function visibleDockWidgets(enabled: readonly DockWidgetId[], data: DockWidgetsData): DockWidgetId[] {
  return enabled.filter(id => id !== "media" || data.media != null);
}

/** `42%`; sem leitura, `—` (nunca um `0%` inventado). */
export function percentLabel(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || Number.isNaN(value) || !Number.isFinite(value)) return "—";
  return `${Math.round(Math.min(100, Math.max(0, value)))}%`;
}

const WEEKDAYS = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
const MONTHS = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];

/** `09:05` e `seg, 15 dez` (igual a `format_dock_clock` no Rust). */
export function formatDockClock(date: Date): { time: string; date: string } {
  const pad = (n: number) => String(n).padStart(2, "0");
  return {
    time: `${pad(date.getHours())}:${pad(date.getMinutes())}`,
    date: `${WEEKDAYS[date.getDay()]}, ${date.getDate()} ${MONTHS[date.getMonth()]}`,
  };
}

/** `1,5 MB` (pt-BR). */
export function formatTrashBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${bytes} B` : `${value.toFixed(1).replace(".", ",")} ${units[unit]}`;
}

export function trashLabel(items: number | null, bytes: number | null): string {
  if (items == null) return "Lixeira";
  if (items === 0) return "Lixeira vazia";
  const size = bytes != null ? ` (${formatTrashBytes(bytes)})` : "";
  return `Lixeira · ${items} ${items === 1 ? "item" : "itens"}${size}`;
}

/** App abrindo: chave do item, instante do clique e janelas que ele tinha. */
export type LaunchBounce = { startedAt: number; windowsAtStart: number };

/**
 * Pulos que continuam: para quando o app ganha janela nova, some da Dock ou
 * estoura o tempo limite.
 */
export function settleLaunchBounces(
  launching: Readonly<Record<string, LaunchBounce>>,
  items: readonly ShellDockItem[],
  now: number,
): Record<string, LaunchBounce> {
  const next: Record<string, LaunchBounce> = {};
  for (const [key, bounce] of Object.entries(launching)) {
    if (now - bounce.startedAt >= LAUNCH_BOUNCE_TIMEOUT_MS) continue;
    const item = items.find(entry => entry.key === key);
    if (!item || item.windowCount > bounce.windowsAtStart) continue;
    next[key] = bounce;
  }
  return next;
}
