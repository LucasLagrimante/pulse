export type TopBarWidgetId =
  | "media"
  | "cpu"
  | "ram"
  | "gpu"
  | "network"
  | "peripherals"
  | "quotas"
  | "tray"
  | "volume"
  | "brightness"
  | "battery"
  | "clock";

/** Widgets da Dock, na ordem de fábrica (igual a `ALL_DOCK_WIDGETS` no Rust). */
export type DockWidgetId = "media" | "system" | "quotas" | "github" | "clock" | "downloads" | "trash";

export const DOCK_WIDGET_CATALOG: { id: DockWidgetId; label: string; description: string }[] = [
  {
    id: "media",
    label: "Tocador de mídia",
    description: "Capa e controles da faixa atual (aparece com um player ativo; clique abre o player completo).",
  },
  {
    id: "system",
    label: "CPU e RAM",
    description: "Uso de processador e memória ao vivo. Clique abre Desempenho.",
  },
  {
    id: "quotas",
    label: "Cotas de IA",
    description:
      "As duas cotas mais apertadas, ou as fixadas na Barra Superior. Mostra a última leitura; o clique abre todas e atualiza.",
  },
  {
    id: "github",
    label: "GitHub",
    description:
      "Suas PRs abertas e revisões pedidas, com alerta de CI. Usa o login do GitHub CLI (gh) e consulta o GitHub a cada 5 minutos.",
  },
  { id: "clock", label: "Relógio e data", description: "Hora grande e data. Clique abre o calendário." },
  { id: "downloads", label: "Downloads", description: "Abre a pasta Downloads." },
  {
    id: "trash",
    label: "Lixeira",
    description: "Mostra se há itens; o menu esvazia a Lixeira só depois de confirmar.",
  },
];

/** Ligados de fábrica; cotas e GitHub dependem de contas e são opt-in (igual ao Rust). */
export const DEFAULT_DOCK_WIDGETS: DockWidgetId[] = ["media", "system", "clock", "downloads", "trash"];

/** Liga um widget antes do primeiro que o segue na ordem de fábrica, sem mexer na ordem dos outros. */
export function insertDockWidget(
  widgets: readonly DockWidgetId[],
  id: DockWidgetId,
  factoryOrder: readonly DockWidgetId[],
): DockWidgetId[] {
  if (widgets.includes(id)) return [...widgets];
  const at = widgets.findIndex(w => factoryOrder.indexOf(w) > factoryOrder.indexOf(id));
  const next = [...widgets];
  next.splice(at < 0 ? next.length : at, 0, id);
  return next;
}

export const TOP_BAR_WIDGET_CATALOG: {
  id: TopBarWidgetId;
  label: string;
  description: string;
  locked?: boolean;
}[] = [
  {
    id: "media",
    label: "Tocador de mídia",
    description:
      "Faixa em reprodução com controles rápidos (só aparece enquanto algum player estiver tocando; clique abre o player completo).",
  },
  {
    id: "cpu",
    label: "CPU",
    description: "Uso total de processador em tempo real. Clique abre os apps que mais consomem CPU; duplo clique abre Desempenho.",
  },
  {
    id: "ram",
    label: "RAM",
    description: "Percentual de memória RAM em uso. Clique abre os apps que mais consomem memória; duplo clique abre Desempenho.",
  },
  {
    id: "gpu",
    label: "GPU",
    description: "Uso de GPU e temperatura quando suportado pelo driver. Clique abre os apps que mais consomem GPU; duplo clique abre Desempenho.",
  },
  {
    id: "network",
    label: "Rede",
    description: "Taxa de download/upload, conexões ativas, Wi-Fi, rede cabeada e opções avançadas do adaptador. Duplo clique abre Desempenho.",
  },
  {
    id: "peripherals",
    label: "Periféricos",
    description: "Menor bateria entre mouses, fones e controles conectados.",
  },
  {
    id: "quotas",
    label: "Cotas de IA",
    description:
      "Janelas de cota escolhidas por provedor (duração e percentual restante; clique abre o popup dedicado).",
  },
  {
    id: "tray",
    label: "Ícones de outros apps",
    description: "Ícones da bandeja do sistema (sempre ativo; arraste para posicionar widgets antes ou depois).",
    locked: true,
  },
  {
    id: "volume",
    label: "Volume",
    description: "Clique abre o Painel de Áudio; botão direito alterna mudo; roda ajusta.",
  },
  {
    id: "brightness",
    label: "Brilho",
    description: "Brilho da tela interna (só aparece em notebook); clique abre o ajuste, roda muda ±5%.",
  },
  {
    id: "battery",
    label: "Bateria",
    description: "Carga da bateria do notebook e se está carregando (só aparece quando há bateria).",
  },
  {
    id: "clock",
    label: "Relógio",
    description: "Data e hora em pt-BR; clique abre calendário e configurações de data/hora.",
  },
];

export type BetaFeaturesConfig = {
  peripheralBattery: boolean;
  customDock: boolean;
  pulseRunner: boolean;
  pulseRunnerWinKey: boolean;
  pulseAssistant: boolean;
  /** Pulse Alt+Tab (Linux X11). Ausente em backends antigos: desligado. */
  windowSwitcher?: boolean;
  dockAutoHide: boolean;
  dockHideNativeTaskbar: boolean;
  dockMagnification: boolean;
  /** Cada janela de um app com várias janelas ganha um ícone próprio na Dock. */
  dockSeparateWindows?: boolean;
  dockIconSize: number;
  dockTheme: string;
  dockPinnedApps: string[];
  dockUnpinnedOrder?: string[];
  /** Widgets ligados na Dock, na ordem de exibição (ausente em backends antigos: todos). */
  dockWidgets?: DockWidgetId[];
  topBarWidgets: TopBarWidgetId[];
  /** Seleção antiga por provedor inteiro (mantida para retrocompatibilidade). */
  topBarQuotaProviders?: string[];
  /**
   * Janelas específicas fixadas na Barra Superior. Formato:
   * `provedor::window::<rótulo>`, `provedor::auto` (menor cota do provedor)
   * ou `provedor::credits` (saldo em dólares).
   */
  topBarQuotaWindows?: string[];
  topBarPeripheralDevices?: string[];
};

export type DockStatus = {
  supported: boolean;
  running: boolean;
  nativeTaskbarHidden: boolean;
  watchdogActive: boolean;
  itemCount: number;
  engine: string;
  unavailableReason: string | null;
  lastError: string | null;
  /** `false` onde só a Barra Superior existe (Linux). Ausente em backends antigos. */
  dockAvailable?: boolean;
  /** Escopo/limitações da plataforma (ex.: Wayland sem reserva de área). */
  platformNote?: string | null;
};

export type DockAppCandidate = {
  name: string;
  exePath: string;
  isPinned: boolean;
  isRunning: boolean;
};

export const DEFAULT_BETA_FEATURES: BetaFeaturesConfig = {
  peripheralBattery: false,
  customDock: false,
  pulseRunner: false,
  pulseRunnerWinKey: true,
  pulseAssistant: false,
  windowSwitcher: false,
  dockAutoHide: false,
  dockHideNativeTaskbar: false,
  dockMagnification: true,
  dockSeparateWindows: false,
  dockIconSize: 44,
  dockTheme: "light",
  dockPinnedApps: [],
  dockWidgets: DEFAULT_DOCK_WIDGETS,
  // O tocador de mídia mora na Dock; continua disponível na Barra se o usuário ligar.
  topBarWidgets: ["cpu", "ram", "gpu", "peripherals", "quotas", "tray", "volume", "clock", "brightness", "battery"],
  topBarQuotaProviders: [],
  topBarQuotaWindows: [],
  topBarPeripheralDevices: [],
};

/** Estado do processo da tecla Windows com privilégio de administrador (`win_key_admin_status`). */
export type WinKeyAdminState = "unsupported" | "off" | "ready" | "outdated";

export interface WinKeyAdminStatus {
  state: WinKeyAdminState;
}
