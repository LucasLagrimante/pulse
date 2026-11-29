import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Component, type ErrorInfo, type KeyboardEvent as ReactKeyboardEvent, lazy, type ReactNode, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Moon, Search, SlidersHorizontal, Sun } from "lucide-react";
import "./App.css";
import "./identity.css";
import "./DataTable.css";
import { ActivityProcessTable } from "./ActivityProcessTable";
import { PulseMemoryTicker } from "./PulseMemoryTicker";
import { PulseMark, ModuleIcon, PulseLoading, FileIcon, ProcessFallbackIcon } from "./Identity";
import {
  ResourceProcessPanel,
  type ResourceKind,
  type ResourceProcess,
} from "./ResourceProcessPanel";
import {
  MiniCapacityBar,
  MiniUsageBar,
  SparklineChart,
} from "./Charts";
import { PerformanceModule } from "./PerformanceModule";
import {
  DEFAULT_TELEMETRY_PREFERENCES,
  DEFAULT_TRAY_METRICS,
  MAX_TRAY_METRICS,
  buildUnifiedMetrics,
  formatTelemetryNumber,
  isDefaultTraySelection,
  sanitizeTelemetryPreferences,
  telemetryMetricColor,
  type HardwareTelemetrySnapshot,
  type PerformanceGroup,
  type TelemetryPreferences,
} from "./telemetry";
import { computeQuotaPace, formatCompactDuration } from "./quotaPace";
// Módulos pesados em chunks lazy: o flyout do tray e a primeira pintura nunca
// os baixam/executam — só carregam ao abrir a aba correspondente. Sem perda
// funcional: o fallback reutiliza o loading padrão do app.
const DiskAnalyzer = lazy(() => import("./DiskAnalyzer").then(module => ({ default: module.DiskAnalyzer })));
const DiskCleanup = lazy(() => import("./DiskCleanup").then(module => ({ default: module.DiskCleanup })));
const FileExplorer = lazy(() => import("./FileExplorer").then(module => ({ default: module.FileExplorer })));
const SubscriptionUsage = lazy(() => import("./SubscriptionUsage").then(module => ({ default: module.SubscriptionUsage })));
const ServicesHub = lazy(() => import("./ServicesHub").then(module => ({ default: module.ServicesHub })));
const UninstallHub = lazy(() => import("./UninstallHub").then(module => ({ default: module.UninstallHub })));
const NetworkSecurity = lazy(() => import("./NetworkSecurity").then(module => ({ default: module.NetworkSecurity })));
const SecurityHub = lazy(() => import("./SecurityHub").then(module => ({ default: module.SecurityHub })));
const BetaHub = lazy(() => import("./BetaHub").then(module => ({ default: module.BetaHub })));
const LauncherWindow = lazy(() => import("./LauncherWindow").then(module => ({ default: module.LauncherWindow })));
const PeripheralBattery = lazy(() => import("./PeripheralBattery").then(module => ({ default: module.PeripheralBattery })));
const AssistantHub = lazy(() => import("./assistant/AssistantHub").then(module => ({ default: module.AssistantHub })));
const AssistantFab = lazy(() => import("./assistant/AssistantFab").then(module => ({ default: module.AssistantFab })));
const AssistantOverlay = lazy(() => import("./assistant/AssistantOverlay").then(module => ({ default: module.AssistantOverlay })));
const ShellClockPopup = lazy(() => import("./ShellClockPopup").then(module => ({ default: module.ShellClockPopup })));
import type { PeripheralBatterySnapshot, PeripheralKind } from "./PeripheralBattery";
import { DEFAULT_BETA_FEATURES, type BetaFeaturesConfig } from "./betaFeatures";
import { formatCountdown, formatUsd, hasMeasuredQuota, safePercent, selectFlyoutQuotaWindows, shortQuotaWindowLabel, type ProviderUsage } from "./subscriptionHelpers";
import { ProviderIcon } from "./ProviderIcon";
import { PrivilegeIndicator } from "./PrivilegeIndicator";
import { currentPlatformCopy, type PlatformCopy, usePlatformCopy } from "./platform";

/** Colunas ordenáveis da Inicialização; clicar de novo volta à ordem recomendada. */
const STARTUP_SORT_COLUMNS: { id: "name" | "slowest" | "status"; label: string; hint: string; start?: boolean }[] = [
  { id: "name", label: "Programa", hint: "Ordenar por nome (A-Z)", start: true },
  { id: "slowest", label: "Impacto", hint: "Mais lentos primeiro" },
  { id: "status", label: "Estado", hint: "Ativados primeiro" },
];

export const ALL_NAVIGATION_ITEMS = [
  "Visão geral",
  "Atividade",
  "Desempenho",
  "Armazenamento",
  "Arquivos",
  "Desinstalar programas",
  "Inicialização e segurança",
  "Serviços e atualizações",
  "Segurança",
  "Rede e segurança",
  "Cotas de IA",
  "Assistente",
  "Debug",
] as const;

export type NavigationItem = (typeof ALL_NAVIGATION_ITEMS)[number];
export const navigationItems = ALL_NAVIGATION_ITEMS;
const INITIAL_BOOT_MINIMUM_MS = 1200;
const INITIAL_CHART_SKELETON_MS = INITIAL_BOOT_MINIMUM_MS + 850;
const INITIAL_CHART_SAMPLE_DELAY_MS = 3600;
const MIN_CHART_HISTORY_SAMPLES = 2;
const TELEMETRY_POLL_INTERVAL_MS = 5000;
// Térmica fora do caminho crítico de abertura: o flyout pinta CPU/RAM/disco
// primeiro e as temperaturas entram em streaming ~1,2 s depois, a cada 15 s.
// Cada leitura gera subprocessos (nvidia-smi + 1 PowerShell), por isso nunca
// no mesmo instante do overview.
const THERMAL_INITIAL_DELAY_MS = 1200;
const THERMAL_POLL_INTERVAL_MS = 15000;
// Mixer recolhido por padrão; quando aberto, atualiza a lista de apps a
// cada 5 s (leitura COM rápida, sem subprocessos) e pausa durante ajustes.
const MIXER_POLL_INTERVAL_MS = 5000;
const MIXER_VOLUME_DEBOUNCE_MS = 250;
const TOP_PROCESS_LIMIT = 25;

function useWindowForeground(): boolean | null {
  const [isForeground, setIsForeground] = useState<boolean | null>(null);

  useEffect(() => {
    let disposed = false;
    let receivedNativeEvent = false;
    let unlisten: (() => void) | undefined;

    listen<boolean>("pulse://foreground-changed", event => {
      receivedNativeEvent = true;
      setIsForeground(event.payload === true);
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);

    invoke<boolean>("is_current_window_foreground")
      .then(active => {
        if (!disposed && !receivedNativeEvent) {
          // O fallback mantém os testes/web preview funcionais; no Tauri o comando sempre retorna boolean.
          setIsForeground(typeof active === "boolean" ? active : true);
        }
      })
      .catch(() => {
        if (!disposed && !receivedNativeEvent) setIsForeground(true);
      });

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  return isForeground;
}

export function useNeumorphicTheme(): ["light" | "dark", () => void] {
  const [theme, setTheme] = useState<"light" | "dark">(() => {
    try {
      const saved = localStorage.getItem("pulse-theme");
      if (saved === "dark" || saved === "light") return saved;
    } catch {}
    return "light";
  });
  const themeSwitchToken = useRef(0);

  // Aplicado antes da pintura para o tema nunca aparecer atrasado em relação ao
  // botão. A classe .theme-switching desliga as transições só neste recálculo,
  // evitando o cross-fade lento das cores e sombras do shell.
  useLayoutEffect(() => {
    const root = document.documentElement;
    const ticket = ++themeSwitchToken.current;
    // Mantém as transições desligadas até o novo tema ser efetivamente pintado;
    // religá-las antes disso faria o navegador animar o cross-fade. Dois frames
    // garantem que o tema novo já foi pintado sem transição.
    root.classList.add("theme-switching");
    root.setAttribute("data-theme", theme);
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => {
        if (themeSwitchToken.current === ticket) root.classList.remove("theme-switching");
      });
    });

    try {
      localStorage.setItem("pulse-theme", theme);
    } catch {}

    // O ícone nativo vive fora do WebView e precisa acompanhar a escolha feita
    // no shell. Falhas aqui não podem impedir a interface de trocar de tema.
    void Promise.resolve(invoke("set_tray_icon_theme", { theme })).catch(() => undefined);
  }, [theme]);

  useEffect(() => {
    const handleStorage = (event: StorageEvent) => {
      if (event.key !== "pulse-theme" || (event.newValue !== "light" && event.newValue !== "dark")) return;
      setTheme(event.newValue);
    };
    window.addEventListener("storage", handleStorage);
    return () => window.removeEventListener("storage", handleStorage);
  }, []);

  const toggleTheme = () => {
    setTheme(prev => (prev === "light" ? "dark" : "light"));
  };

  return [theme, toggleTheme];
}

export type TopProcess = {
  name: string;
  id: number;
  memoryMb: number;
  processIds?: number[];
  processCount?: number;
  displayName?: string | null;
  publisher?: string | null;
  cpuPercent?: number | null;
  gpuPercent?: number | null;
  icon?: string | null;
  path?: string | null;
  /** Pseudo-processo do Windows sem executável legível (kernel, VM, Defender). */
  systemKind?: SystemProcessKind | null;
};

export type SystemProcessKind = "kernel" | "memory" | "virtualization" | "security";

export type ProcessSortColumn = "memory" | "cpu" | "gpu";
export type ProcessSortDirection = "asc" | "desc";

export const processSortColumnLabel: Record<ProcessSortColumn, string> = {
  memory: "memória",
  cpu: "CPU",
  gpu: "GPU",
};

function processSortValue(process: TopProcess, column: ProcessSortColumn): number | null {
  const value =
    column === "memory"
      ? process.memoryMb
      : column === "cpu"
        ? process.cpuPercent
        : process.gpuPercent;
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/**
 * Ordena os grupos pela coluna escolhida. Valores indisponíveis vão para o fim
 * e empates preservam a ordem por memória, que é o ranking padrão da coleta.
 */
export function sortProcesses(
  processes: TopProcess[],
  column: ProcessSortColumn,
  direction: ProcessSortDirection,
): TopProcess[] {
  const sign = direction === "asc" ? 1 : -1;
  return [...processes].sort((first, second) => {
    const firstValue = processSortValue(first, column);
    const secondValue = processSortValue(second, column);
    if (firstValue == null && secondValue == null) return second.memoryMb - first.memoryMb;
    if (firstValue == null) return 1;
    if (secondValue == null) return -1;
    if (firstValue === secondValue) return second.memoryMb - first.memoryMb;
    return sign * (firstValue - secondValue);
  });
}

function isWslHostProcess(process: TopProcess) {
  return process.name.replace(/\.exe$/i, "").toLowerCase() === "vmmemwsl";
}

function resourceProcessToTopProcess(process: ResourceProcess): TopProcess {
  return {
    name: process.name,
    id: process.id,
    memoryMb: process.memoryMb ?? 0,
    processIds: process.processIds,
    processCount: process.processCount,
    displayName: process.displayName ?? null,
    publisher: process.publisher ?? null,
    cpuPercent: process.cpuPercent ?? null,
    gpuPercent: process.gpuPercent ?? null,
    icon: process.icon ?? null,
    path: process.path ?? null,
    systemKind: process.systemKind ?? null,
  };
}
export type SystemOverview = {
  cpuPercent: number | null;
  gpuPercent: number | null;
  memoryUsedGb: number | null;
  memoryTotalGb: number | null;
  diskUsedGb: number | null;
  diskTotalGb: number | null;
  startupItemCount: number;
  topProcesses: TopProcess[];
  sampledAtUnixMs: number;
  source: string;
};
export type AudioDevice = {
  id: string;
  name: string;
  isDefault: boolean;
};
export type AudioDeviceInventory = {
  input: AudioDevice[];
  output: AudioDevice[];
  inputDefaultId?: string | null;
  outputDefaultId?: string | null;
  unavailableReason?: string | null;
};
export type AudioMixerApp = {
  appName: string;
  displayName: string;
  processIds: number[];
  sessionCount: number;
  /** Nível 0..1 vindo do Core Audio (ISimpleAudioVolume). */
  volume: number;
  muted: boolean;
  isSystemSounds: boolean;
  /** Data URI PNG do ícone do executável, quando o shell fornece. */
  icon?: string | null;
};
export type AudioMixerInventory = {
  deviceId?: string | null;
  deviceName?: string | null;
  masterVolume?: number | null;
  masterMuted?: boolean | null;
  apps: AudioMixerApp[];
  unavailableReason?: string | null;
};
export type DevPortEntry = {
  id: string;
  port: number;
  bindAddress: string;
  url: string;
  pid: number;
  processName: string;
  runtime: string;
  projectName: string;
  projectPath?: string | null;
  commandLine?: string | null;
  environment: "windows" | "wsl" | string;
  wslDistro?: string | null;
  icon?: string | null;
};
export type DevPortsInventory = {
  ports: DevPortEntry[];
  sampledAtUnixMs: number;
  unavailableReason?: string | null;
};
export type RecentFile = {
  path: string;
  name: string;
  category: string;
  sizeBytes: number;
  modifiedAtUnixMs: number;
};
export type Capability<T> = { value?: T | null; unavailableReason?: string | null };
export type ThermalSensor = {
  id: string;
  label: string;
  celsius: number;
  source: string;
};
export type Performance = {
  gpu?: Capability<string>;
  vramBytes?: Capability<number>;
  temperatureCelsius?: Capability<number>;
  thermalSensors?: ThermalSensor[];
};
export type NetworkAdapter = {
  name: string;
  description: string;
  status: string;
  hardwareInterface?: boolean;
  linkSpeedBps?: Capability<number>;
  receivedBps?: Capability<number>;
  sentBps?: Capability<number>;
};
export type PhysicalDisk = {
  index: number;
  model: string;
  mediaType: string;
  busType: string;
  sizeBytes?: Capability<number>;
  health?: Capability<string>;
  temperatureCelsius?: Capability<number>;
  wearPercent?: number | null;
  powerOnHours?: number | null;
};
export type VolumeInfo = {
  path: string;
  label: string;
  totalBytes?: number | null;
  freeBytes?: number | null;
};
export type PerformanceDevices = {
  adapters?: Capability<NetworkAdapter[]>;
  disks?: Capability<PhysicalDisk[]>;
  volumes?: VolumeInfo[];
};
export type StartupItem = {
  name: string;
  origin: string;
  command: string;
  enabled: boolean;
  canChange: boolean;
  unavailableReason?: string;
  impact?: string;
  startupTimeMs?: number | null;
  icon?: string | null;
};
export type DebugEntry = {
  sequence?: number;
  timestampUnixMs: number;
  operation: string;
  category?: string;
  source?: string;
  durationMs: number;
  outcome: string;
  severity?: string;
  message: string;
  /** Etapa interna que falhou (ex.: `spawn`, `exit_status`, `parse`). */
  stage?: string | null;
  /** Erro técnico original, já sanitizado pelo backend. */
  detail?: string | null;
  /** Trecho dos dados ao redor do ponto de falha. */
  context?: string | null;
};
export type DebugAuditInfo = {
  enabled: boolean;
  sessionStartedUnixMs: number;
  entryCount: number;
  retentionLimit: number;
  applicationVersion: string;
  platform: string;
  persistence: string;
  dataResidency: string;
  logDirectory?: string;
};
export type StartupRegistration = { enabled: boolean };
export type SelfUpdateStatus = {
  enabled: boolean;
  currentVersion: string;
  phase: string;
  availableVersion: string | null;
  releaseSizeFormatted: string | null;
  lastCheckedAtUnixMs: number | null;
  lastUpdatedToVersion: string | null;
  lastUpdatedFromVersion: string | null;
  lastUpdatedAtUnixMs: number | null;
  message: string | null;
  error: string | null;
};

type ModuleCopy = { eyebrow: string; title: string; intro: string };

const copy: Record<string, ModuleCopy> = {
  "Visão geral": {
    eyebrow: "VISÃO GERAL",
    title: "Estado da máquina.",
    intro: "Telemetria local para acompanhar recursos, processos, arquivos e inicialização.",
  },
  Atividade: {
    eyebrow: "ATIVIDADE",
    title: "Atividade — processos em execução",
    intro: "Leitura local dos grupos de aplicativos com memória, CPU e GPU agregadas neste momento.",
  },
  Desempenho: {
    eyebrow: "DESEMPENHO",
    title: "Desempenho — recursos em uso",
    intro: "CPU, memória e capacidades de hardware sem dados estimados.",
  },
  Armazenamento: {
    eyebrow: "ARMAZENAMENTO",
    title: "Armazenamento — capacidade local",
    intro: "Analise a ocupação, revise arquivos recentes e recupere espaço com uma limpeza local e controlada.",
  },
  Arquivos: {
    eyebrow: "ARQUIVOS",
    title: "Explorador de arquivos local",
    intro: "Navegação nativa em Rust com abas, pré-visualização, busca rápida e exclusão segura para a Lixeira.",
  },
  "Desinstalar programas": {
    eyebrow: "DESINSTALAR PROGRAMAS",
    title: "Remoção com rastreamento de resíduos",
    intro: "Desinstalador padrão do fabricante, com varredura conservadora do registro e das pastas que sobraram.",
  },
  "Inicialização e segurança": {
    eyebrow: "INICIALIZAÇÃO E SEGURANÇA",
    title: "Inicialização — controle local",
    intro: "Inventário do boot do Windows e alterações somente onde suportadas.",
  },
  "Serviços e atualizações": {
    eyebrow: "SERVIÇOS E ATUALIZAÇÕES",
    title: "Serviços ativos e aplicativos desatualizados",
    intro: "Serviços do Windows lidos direto do gerenciador do sistema e atualizações pendentes pela fonte oficial do Windows.",
  },
  "Segurança": {
    eyebrow: "SEGURANÇA",
    title: "Auditoria determinística de acesso remoto",
    intro: "Verifica configuração e porta real do RDP, sessões do sistema, conexões TCP e agentes em execução — diferenciando WSLg de acesso externo.",
  },
  "Rede e segurança": {
    eyebrow: "REDE E SEGURANÇA",
    title: "O que sai desta máquina e como ela está postada",
    intro: "Conexões por processo, portas em escuta e os sinais verificáveis de segurança — sem rotular programas como malware.",
  },
  "Cotas de IA": {
    eyebrow: "COTAS DE IA",
    title: "Assinatura — limites disponíveis",
    intro: "Cotas registradas localmente pelas ferramentas de IA, sem expor credenciais.",
  },
  Assistente: {
    eyebrow: "PULSE ASSISTENTE",
    title: "Assistente de voz sem roubar o foco",
    intro: "Voz e índice do vault rodam localmente; o raciocínio usa o OpenRouter com a sua chave, o seu modelo e as suas regras de privacidade.",
  },
  Debug: {
    eyebrow: "DEBUG / AUDITORIA",
    title: "Rastro técnico do Pulse.",
    intro: "Operações, duração, origem e falhas expostas em uma trilha local e verificável.",
  },
  "Recursos Beta": {
    eyebrow: "RECURSOS BETA",
    title: "Laboratório de módulos experimentais.",
    intro: "Ative ou desative recursos em evolução — todos desligados por padrão e sem custo enquanto inativos.",
  },
  Informações: {
    eyebrow: "INFORMAÇÕES",
    title: "Sobre o Pulse.",
    intro: "Identidade, autoria e canais oficiais deste aplicativo local para Windows.",
  },
};

/** Ajusta as introduções que citam o SO; no Windows devolve o texto original. */
function moduleCopyFor(area: string, pc: PlatformCopy): ModuleCopy {
  const base = copy[area] || copy["Visão geral"];
  if (area === "Inicialização e segurança") return { ...base, intro: pc.startupIntro };
  if (area === "Serviços e atualizações") return { ...base, intro: pc.servicesIntro };
  if (area === "Informações") return { ...base, intro: pc.aboutIntro };
  return base;
}

export const metric = (v: number | undefined | null, suffix = ""): string => {
  if (v === undefined || v === null || typeof v !== "number" || Number.isNaN(v)) {
    return "—";
  }
  return `${v.toLocaleString("pt-BR", { maximumFractionDigits: 1 })}${suffix}`;
};

/** Sensor de CPU, preferindo o pacote (ex.: "CPU Package" do LHM/OHM). */
const selectCpuSensor = (sensors: ThermalSensor[]): ThermalSensor | undefined => {
  const cpu = sensors.filter(sensor => /cpu/i.test(sensor.label));
  return cpu.find(sensor => /package/i.test(sensor.label)) ?? cpu[0];
};

/** Sensor da GPU: nvidia-smi ou rótulos de GPU dos monitores de hardware. */
const selectGpuSensor = (sensors: ThermalSensor[]): ThermalSensor | undefined =>
  sensors.find(
    sensor =>
      sensor.id.startsWith("gpu-") ||
      (/gpu|geforce|radeon|arc/i.test(sensor.label) && /hardwaremonitor/i.test(sensor.source)),
  );

/** Taxa de transferência legível para o card de rede (B/s, KB/s, MB/s, GB/s). */
export function formatByteRate(value: number | null | undefined): string {
  if (value == null || typeof value !== "number" || !Number.isFinite(value)) {
    return "—";
  }
  if (value >= 1024 ** 3) {
    return `${(value / 1024 ** 3).toLocaleString("pt-BR", { maximumFractionDigits: 2 })} GB/s`;
  }
  if (value >= 1024 ** 2) {
    return `${(value / 1024 ** 2).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} MB/s`;
  }
  if (value >= 1024) {
    return `${(value / 1024).toLocaleString("pt-BR", { maximumFractionDigits: 0 })} KB/s`;
  }
  return `${Math.round(value).toLocaleString("pt-BR")} B/s`;
}

/** Capacidade em TB/GB sem exibir zero fictício para valores ausentes. */
export function formatCapacity(bytes: number | null | undefined): string {
  if (bytes == null || typeof bytes !== "number" || !Number.isFinite(bytes) || bytes <= 0) {
    return "—";
  }
  const terabytes = bytes / 1024 ** 4;
  if (terabytes >= 1) {
    return `${terabytes.toLocaleString("pt-BR", { maximumFractionDigits: 1 })} TB`;
  }
  return `${(bytes / 1024 ** 3).toLocaleString("pt-BR", { maximumFractionDigits: 0 })} GB`;
}

function diskHealthTagClass(label: string | null | undefined): string {
  if (label === "Saudável") return "healthy";
  if (label === "Atenção") return "warning";
  if (label === "Falha reportada") return "critical";
  return "unknown";
}

const debugCategoryLabel = (category?: string) => ({
  telemetry: "Telemetria",
  storage: "Armazenamento",
  interface: "Interface",
  system_action: "Ação no sistema",
  assistant: "Assistente",
  application: "Aplicativo",
}[category ?? "application"] ?? category ?? "Aplicativo");

const debugOperationLabel = (operation: string) => ({
  system_overview: "Coleta da visão geral",
  performance_details: "Leitura de desempenho",
  performance_devices: "Leitura de rede e discos",
  recent_files: "Consulta de arquivos recentes",
  refresh_recent_files: "Atualização de arquivos recentes",
  startup_inventory: "Inventário de inicialização",
  startup_item_changed: "Alteração na inicialização",
  terminate_process: "Encerramento de processo",
  interface_render: "Renderização da interface",
  debug_mode_changed: "Estado da auditoria",
  subscription_usage: "Consulta de cotas de IA",
  subscription_usage_claude: "Cota do Claude Code",
  subscription_usage_codex: "Cota do Codex",
  subscription_usage_antigravity: "Cota do Antigravity",
  subscription_usage_openrouter: "Saldo do OpenRouter",
  self_update_check: "Verificação de atualização do Pulse",
  self_update_download: "Download de atualização do Pulse",
  self_update_verify: "Validação SHA-256 da atualização",
  self_update_install: "Instalação silenciosa de atualização",
  self_update_applied: "Atualização automática concluída",
  self_update_preference: "Preferência de atualização ao iniciar",
  subscription_usage_opencode_go: "Cota do OpenCode Go",
}[operation] ?? operation.replace(/_/g, " "));

export type DebugEventGroup = {
  key: string;
  operation: string;
  category?: string;
  source?: string;
  outcome: string;
  entries: DebugEntry[];
};

export function groupConsecutiveDebugEntries(entries: DebugEntry[]): DebugEventGroup[] {
  return entries.reduce<DebugEventGroup[]>((groups, entry) => {
    const key = JSON.stringify([
      entry.operation,
      entry.category ?? "application",
      entry.source ?? "unknown",
      entry.outcome,
    ]);
    const previous = groups[groups.length - 1];
    if (previous?.key === key) {
      previous.entries.push(entry);
    } else {
      groups.push({
        key,
        operation: entry.operation,
        category: entry.category,
        source: entry.source,
        outcome: entry.outcome,
        entries: [entry],
      });
    }
    return groups;
  }, []);
}

export type DiskCapacityHealth = "normal" | "warning" | "critical" | "unknown";

export function getDiskCapacityHealth(percent: number | undefined | null): DiskCapacityHealth {
  if (typeof percent !== "number" || !Number.isFinite(percent)) return "unknown";
  if (percent >= 95) return "critical";
  if (percent >= 85) return "warning";
  return "normal";
}

export function diskCapacityColor(health: DiskCapacityHealth): string {
  if (health === "critical") return "var(--neu-danger)";
  if (health === "warning") return "var(--neu-warning)";
  return "var(--neu-signal-secondary)";
}

function DiskHealthBadge({ health }: { health: DiskCapacityHealth }) {
  if (health !== "warning" && health !== "critical") return null;
  const label = health === "critical" ? "CRÍTICO" : "ATENÇÃO";
  return (
    <span className={`disk-health-badge ${health}`} title={health === "critical" ? "Espaço livre crítico" : "Armazenamento quase cheio"}>
      <i aria-hidden="true" />
      {label}
    </span>
  );
}

export function formatFileSize(bytes: number | undefined | null): string {
  if (!bytes || bytes <= 0 || typeof bytes !== "number" || Number.isNaN(bytes)) {
    return "0 B";
  }
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1).replace(".", ",")} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1).replace(".", ",")} GB`;
}

export function formatFileDate(timestampMs: number | undefined | null): string {
  if (!timestampMs || timestampMs <= 0 || typeof timestampMs !== "number" || Number.isNaN(timestampMs)) {
    return "Data indisponível";
  }
  const date = new Date(timestampMs);
  const now = new Date();
  const diffMs = now.getTime() - date.getTime();
  const diffMinutes = Math.floor(diffMs / 60000);
  const diffHours = Math.floor(diffMs / 3600000);
  const diffDays = Math.floor(diffMs / 86400000);

  const timeStr = date.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });

  if (diffMinutes < 1) return "Agora mesmo";
  if (diffMinutes < 60) return `Há ${diffMinutes} min`;
  if (diffHours < 24 && date.getDate() === now.getDate()) return `Hoje às ${timeStr}`;
  if (diffDays === 1 || (diffDays === 0 && date.getDate() !== now.getDate())) return `Ontem às ${timeStr}`;
  if (diffDays < 7) {
    const dayName = date.toLocaleDateString("pt-BR", { weekday: "short" });
    return `${dayName} às ${timeStr}`;
  }

  return date.toLocaleDateString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function formatStartupDuration(ms: number | undefined | null): string {
  if (ms == null || ms <= 0 || typeof ms !== "number" || Number.isNaN(ms)) {
    return "";
  }
  if (ms >= 1000) {
    return `${(ms / 1000).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} s`;
  }
  return `${ms} ms`;
}

type CrashBoundaryProps = { children: ReactNode; onRecover: () => void };
type CrashBoundaryState = { message?: string; details?: string };

export class CrashBoundary extends Component<CrashBoundaryProps, CrashBoundaryState> {
  state: CrashBoundaryState = {};

  static getDerivedStateFromError(error: Error): CrashBoundaryState {
    return {
      message: error.message || "Falha inesperada ao renderizar este módulo.",
      details: error.stack,
    };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    void invoke("record_client_error", {
      message: `${error.name}: ${error.message}`,
      componentStack: info.componentStack ?? "",
    }).catch(() => undefined);
  }

  render() {
    if (this.state.message) {
      return (
        <main className="crash-screen" role="alert">
          <p className="eyebrow">RECUPERAÇÃO LOCAL</p>
          <h1>Este módulo não pôde ser exibido.</h1>
          <p className="crash-message">{this.state.message}</p>
          {this.state.details && <pre className="crash-details">{this.state.details}</pre>}
          <div className="crash-actions">
            <button onClick={this.props.onRecover}>VOLTAR À VISÃO GERAL</button>
            <button className="crash-secondary" onClick={() => window.location.reload()}>
              REABRIR INTERFACE
            </button>
            <button className="crash-secondary" onClick={() => window.close()}>
              FECHAR
            </button>
          </div>
        </main>
      );
    }
    return this.props.children;
  }
}


export function ProcessList({ processes }: { processes: TopProcess[] }) {
  return (
    <div className="process-list-shell">
      <ol className="process-list">
        {processes.slice(0, TOP_PROCESS_LIMIT).map((p, i) => (
          <li key={`${p.id}-${p.name}`}>
            <span className="process-rank">{String(i + 1).padStart(2, "0")}</span>
            <div className="process-identity">
              <span className={`process-icon ${p.icon ? "" : "process-icon-empty"}`} aria-hidden="true">
                {p.icon ? (
                  <img src={p.icon} alt="" className="process-icon-img" />
                ) : (
                  <ProcessFallbackIcon kind={p.systemKind} />
                )}
              </span>
              <span className="process-name" title={[p.displayName || p.name, p.name, p.publisher].filter(Boolean).join(" · ")}>
                <strong>{p.displayName || p.name}</strong>
                <small>
                  {[p.name, p.publisher].filter(Boolean).join(" · ") || `PID ${p.id}`}
                  {(p.processCount ?? 1) > 1 ? ` · ${p.processCount} processos` : ""}
                </small>
              </span>
            </div>
            <span className="process-memory">{metric(p.memoryMb, " MB")}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}

export type ToastStatus = {
  type: "loading" | "success" | "info" | "error";
  message: string;
};

export function ToastNotification({
  toast,
  onDismiss,
}: {
  toast: ToastStatus | null;
  onDismiss: () => void;
}) {
  if (!toast) return null;

  return (
    <div
      className={`pulse-toast pulse-toast-${toast.type}`}
      role="status"
      aria-live="polite"
      onClick={onDismiss}
    >
      <div className="toast-icon">
        {toast.type === "loading" && <PulseMark animated />}
        {toast.type === "success" && <span className="toast-check" aria-hidden="true">✓</span>}
        {toast.type === "info" && <span className="toast-info-mark" aria-hidden="true">ℹ</span>}
        {toast.type === "error" && <span className="toast-err-mark" aria-hidden="true">✕</span>}
      </div>
      <div className="toast-content">
        <span className="toast-title">
          {toast.type === "loading" && "BUSCANDO"}
          {toast.type === "success" && "CONCLUÍDO"}
          {toast.type === "info" && "INFORMAÇÃO"}
          {toast.type === "error" && "ATENÇÃO"}
        </span>
        <span className="toast-message">{toast.message}</span>
      </div>
      <button
        className="toast-close"
        onClick={e => {
          e.stopPropagation();
          onDismiss();
        }}
        aria-label="Fechar notificação"
      >
        ×
      </button>
    </div>
  );
}

export function ScanFoldersBar({
  customFolders,
  newFolderPath,
  loading,
  onNewFolderPathChange,
  onAddFolder,
  onRemoveFolder,
}: {
  customFolders: string[];
  newFolderPath: string;
  loading: boolean;
  onNewFolderPathChange: (path: string) => void;
  onAddFolder: (path?: string) => void;
  onRemoveFolder: (path: string) => void;
}) {
  const [showConfig, setShowConfig] = useState(true);
  const pc = usePlatformCopy();

  return (
    <section className="panel scan-folders-panel" aria-labelledby="scan-folders-title">
      <div className="panel-title">
        <div>
          <p className="eyebrow">ESCOPO DE VARREDURA</p>
          <h3 id="scan-folders-title">Pastas monitoradas ({6 + customFolders.length})</h3>
        </div>
        <button
          type="button"
          className="text-button"
          onClick={() => setShowConfig(!showConfig)}
          aria-expanded={showConfig}
        >
          {showConfig ? "OCULTAR PASTAS" : "CONFIGURAR PASTAS"}
        </button>
      </div>

      {showConfig && (
        <div className="scan-folders-body">
          <div className="scan-folders-list">
            <div className="scan-folder-chip default-chip" title={pc.defaultFoldersTitle}>
              <FileIcon folder />
              <span className="folder-name">Padrão do Usuário (Downloads, Documentos, Desktop, Imagens, Vídeos, Músicas)</span>
              <span className="folder-badge">PADRÃO</span>
            </div>

            {customFolders.map(folder => (
              <div key={folder} className="scan-folder-chip custom-chip" title={folder}>
                <ModuleIcon index={3} />
                <span className="folder-name font-mono">{folder}</span>
                <span className="folder-badge custom-badge">PERSONALIZADA</span>
                <button
                  type="button"
                  className="folder-remove-btn"
                  title={`Remover pasta ${folder}`}
                  aria-label={`Remover pasta ${folder}`}
                  disabled={loading}
                  onClick={() => onRemoveFolder(folder)}
                >
                  ✕
                </button>
              </div>
            ))}
          </div>

          <form
            className="add-folder-form"
            onSubmit={e => {
              e.preventDefault();
              onAddFolder();
            }}
          >
            <input
              type="text"
              aria-label="Caminho da nova pasta para vasculhar"
              placeholder={pc.folderPlaceholder}
              value={newFolderPath}
              onChange={e => onNewFolderPathChange(e.target.value)}
              className="add-folder-input font-mono"
              disabled={loading}
            />
            <button
              type="submit"
              className="btn-primary add-folder-btn"
              disabled={loading || !newFolderPath.trim()}
            >
              + ADICIONAR PASTA
            </button>
          </form>
        </div>
      )}
    </section>
  );
}

export function FileTypeIcon({ category }: { category: string }) {
  switch (category) {
    case "image":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <rect x="3" y="3" width="18" height="18" rx="2" />
          <circle cx="8.5" cy="8.5" r="1.5" />
          <polyline points="21 15 16 10 5 21" />
        </svg>
      );
    case "code":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <polyline points="16 18 22 12 16 6" />
          <polyline points="8 6 2 12 8 18" />
        </svg>
      );
    case "document":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
          <polyline points="14 2 14 8 20 8" />
          <line x1="16" y1="13" x2="8" y2="13" />
          <line x1="16" y1="17" x2="8" y2="17" />
          <line x1="10" y1="9" x2="8" y2="9" />
        </svg>
      );
    case "media":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <polygon points="5 3 19 12 5 21 5 3" />
        </svg>
      );
    case "installer":
    case "archive":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
          <polyline points="3.27 6.96 12 12.01 20.73 6.96" />
          <line x1="12" y1="22.08" x2="12" y2="12" />
        </svg>
      );
    default:
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z" />
          <polyline points="13 2 13 9 20 9" />
        </svg>
      );
  }
}

export function FileThumbnail({ file }: { file: RecentFile }) {
  const isImage = file.category === "image";
  const [preview, setPreview] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!isImage) return;
    let active = true;
    invoke<string | null>("get_image_preview", { path: file.path })
      .then(res => {
        if (active && res) {
          setPreview(res);
        }
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    return () => {
      active = false;
    };
  }, [file.path, isImage]);

  if (isImage && preview && !failed) {
    return (
      <span className="file-badge file-badge-image has-preview" aria-hidden="true">
        <img
          src={preview}
          alt=""
          className="file-preview-img"
          onError={() => setFailed(true)}
        />
      </span>
    );
  }

  return (
    <span className={`file-badge file-badge-${file.category || "generic"}`} aria-hidden="true">
      <FileTypeIcon category={file.category} />
    </span>
  );
}

export function FileList({
  files,
  busy,
  fileQuery,
  fileCategory,
  fileSort,
  onQueryChange,
  onCategoryChange,
  onSortChange,
  onRefresh,
  onOpen,
}: {
  files: RecentFile[];
  busy: boolean;
  fileQuery: string;
  fileCategory: string;
  fileSort: string;
  onQueryChange: (query: string) => void;
  onCategoryChange: (category: string) => void;
  onSortChange: (sort: string) => void;
  onRefresh: () => void;
  onOpen: (file: RecentFile, location?: boolean) => void;
}) {
  return (
    <section className="panel recent-panel" aria-labelledby="recent-title">
      <div className="panel-title">
        <div>
          <p className="eyebrow">ESCOPO LOCAL</p>
          <h3 id="recent-title">Arquivos recentes</h3>
        </div>
        <button className="text-button" onClick={onRefresh} disabled={busy}>
          {busy ? "ATUALIZANDO…" : "RELER"}
        </button>
      </div>
      <div className="file-tools">
        <input
          aria-label="Buscar arquivos"
          placeholder="Buscar por nome ou caminho"
          value={fileQuery}
          onChange={e => onQueryChange(e.target.value)}
        />
        <select
          aria-label="Filtrar categoria"
          value={fileCategory}
          onChange={e => onCategoryChange(e.target.value)}
        >
          <option value="">Todas as categorias</option>
          <option value="document">Documentos</option>
          <option value="image">Imagens</option>
          <option value="archive">Arquivos compactados</option>
          <option value="code">Código-fonte</option>
          <option value="media">Mídia</option>
        </select>
        <select
          aria-label="Ordenar arquivos"
          value={fileSort}
          onChange={e => onSortChange(e.target.value)}
          className="sort-select"
        >
          <option value="recent">Mais recentes</option>
          <option value="oldest">Mais antigos</option>
          <option value="name">Nome (A-Z)</option>
          <option value="size">Maior tamanho</option>
        </select>
      </div>
      <div className="recent-list">
        {busy ? (
          <div className="skeleton-file-list" aria-label="Carregando arquivos recentes…">
            {[1, 2, 3, 4, 5].map(i => (
              <div className="file-row skeleton-row" key={i}>
                <div className="file-main">
                  <div className="file-entry-group">
                    <div className="skeleton-file-badge" />
                    <div className="file-info">
                      <div className="skeleton-line skeleton-line-title" />
                      <div className="file-meta">
                        <div className="skeleton-line skeleton-line-tag" />
                        <div className="skeleton-line skeleton-line-size" />
                      </div>
                    </div>
                  </div>
                </div>
                <div className="file-date-block">
                  <div className="skeleton-line skeleton-line-date" />
                </div>
                <div className="file-actions">
                  <div className="skeleton-line skeleton-line-btn" />
                </div>
              </div>
            ))}
          </div>
        ) : files.length ? (
          files.map(file => {
            const formattedDate = formatFileDate(file.modifiedAtUnixMs);
            const fullDate = new Date(file.modifiedAtUnixMs).toLocaleString("pt-BR");
            return (
              <div className="file-row" key={file.path}>
                <div className="file-main">
                  <div className="file-entry-group">
                    <FileThumbnail file={file} />
                    <div className="file-info">
                      <span className="file-name" title={file.path}>
                        {file.name}
                      </span>
                      <div className="file-meta">
                        <span className="file-category-tag">{file.category}</span>
                        <span className="file-size">{formatFileSize(file.sizeBytes)}</span>
                      </div>
                    </div>
                  </div>
                </div>
                <div className="file-date-block" title={`Modificado em: ${fullDate}`}>
                  <span className="file-date-label">MODIFICAÇÃO</span>
                  <time className="file-date-value" dateTime={new Date(file.modifiedAtUnixMs).toISOString()}>
                    {formattedDate}
                  </time>
                </div>
                <div className="file-actions">
                  <button onClick={() => onOpen(file)}>Abrir</button>
                  <button onClick={() => onOpen(file, true)}>Localização</button>
                </div>
              </div>
            );
          })
        ) : (
          <p className="muted">Nenhum arquivo encontrado.</p>
        )}
      </div>
    </section>
  );
}

function MixerSpeakerIcon({ muted }: { muted: boolean }) {
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M2 6v4h3l4 3V3L5 6H2z" fill="currentColor" />
      {muted ? (
        <path d="M11 6l4 4M15 6l-4 4" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
      ) : (
        <path d="M11.5 5.5a3.5 3.5 0 010 5M13.2 3.8a6 6 0 010 8.4" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
      )}
    </svg>
  );
}

export function TrayFlyout({
  onOpenMain,
  isForeground = true,
}: {
  onOpenMain: () => void;
  isForeground?: boolean | null;
}) {
  const [theme, toggleTheme] = useNeumorphicTheme();
  const pc = usePlatformCopy();
  const [overview, setOverview] = useState<SystemOverview>();
  const [processToClose, setProcessToClose] = useState<TopProcess | null>(null);
  const [terminatingId, setTerminatingId] = useState<number | null>(null);
  const [processError, setProcessError] = useState("");
  const [cpuHistory, setCpuHistory] = useState<number[]>([]);
  const [ramHistory, setRamHistory] = useState<number[]>([]);
  const [subscriptionProviders, setSubscriptionProviders] = useState<ProviderUsage[]>(() => {
    try {
      const cached = localStorage.getItem("pulse-subscription-providers");
      if (cached) {
        const parsed = JSON.parse(cached);
        if (Array.isArray(parsed) && parsed.length > 0) return parsed;
      }
    } catch {}
    return [];
  });
  const [subscriptionScanStatus, setSubscriptionScanStatus] = useState("idle");
  const [audioDevices, setAudioDevices] = useState<AudioDeviceInventory | null>(null);
  const [audioBusy, setAudioBusy] = useState<"input" | "output" | null>(null);
  const [audioError, setAudioError] = useState("");
  const [legacyAudioError, setLegacyAudioError] = useState("");
  // Volume Mixer: sempre recolhido por padrão; expande sob demanda e mostra
  // os apps com sessão ativa na saída padrão atual.
  const [mixerOpen, setMixerOpen] = useState(false);
  const [mixer, setMixer] = useState<AudioMixerInventory | null>(null);
  const [mixerLoading, setMixerLoading] = useState(false);
  const [mixerError, setMixerError] = useState("");
  const [mixerBusy, setMixerBusy] = useState<string | null>(null);
  const mixerTimers = useRef(new Map<string, number>());
  const mixerAdjusting = useRef(false);
  // Portas & Projetos Dev: recolhido por padrão; abre sob demanda e alterna com
  // o Volume Mixer para manter o flyout sempre compacto dentro dos 740 px.
  const [devPortsOpen, setDevPortsOpen] = useState(false);
  const [devPorts, setDevPorts] = useState<DevPortsInventory | null>(null);
  const [devPortsLoading, setDevPortsLoading] = useState(false);
  const [devPortsError, setDevPortsError] = useState("");
  const [killingPortId, setKillingPortId] = useState<string | null>(null);
  const [copiedPortId, setCopiedPortId] = useState<string | null>(null);
  const [thermalSensors, setThermalSensors] = useState<ThermalSensor[]>([]);
  const [telemetryPrefs, setTelemetryPrefs] = useState<TelemetryPreferences>(DEFAULT_TELEMETRY_PREFERENCES);
  const [hardwareTelemetry, setHardwareTelemetry] = useState<HardwareTelemetrySnapshot | null>(null);
  const [flyoutDevices, setFlyoutDevices] = useState<PerformanceDevices | null>(null);
  const [flyoutMetricHistories, setFlyoutMetricHistories] = useState<Record<string, number[]>>({});
  const [customizeOpen, setCustomizeOpen] = useState(false);

  const saveFlyoutTelemetryPrefs = useCallback((next: TelemetryPreferences) => {
    const clean = sanitizeTelemetryPreferences(next);
    setTelemetryPrefs(clean);
    void Promise.resolve(
      invoke<TelemetryPreferences>("set_telemetry_preferences", { preferences: clean }),
    ).catch(() => undefined);
  }, []);

  useEffect(() => {
    let disposed = false;
    void Promise.resolve(invoke<TelemetryPreferences>("get_telemetry_preferences"))
      .then(result => {
        if (!disposed && result && typeof result === "object") {
          setTelemetryPrefs(sanitizeTelemetryPreferences(result));
        }
      })
      .catch(() => undefined);

    let unlisten: (() => void) | undefined;
    listen<TelemetryPreferences>("pulse://telemetry-preferences-updated", event => {
      if (!disposed && event.payload && typeof event.payload === "object") {
        setTelemetryPrefs(sanitizeTelemetryPreferences(event.payload));
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);
  const [peripheralBatteryEnabled, setPeripheralBatteryEnabled] = useState(false);
  const [customDockEnabled, setCustomDockEnabled] = useState(false);
  const [flyoutMode, setFlyoutMode] = useState<"full" | "audio" | "quotas" | "clock" | "peripherals" | ResourceKind>("full");
  const [resourceRefreshToken, setResourceRefreshToken] = useState(0);
  const [peripheralSnapshot, setPeripheralSnapshot] = useState<PeripheralBatterySnapshot | null>(null);
  const flyoutContainerRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (isForeground !== true || flyoutMode === "full") return;
    const node = flyoutContainerRef.current;
    if (!node) return;
    let rafId = 0;
    let lastSent = 0;
    const syncHeight = () => {
      rafId = 0;
      const measured = Math.ceil(node.getBoundingClientRect().height);
      if (measured > 0 && Math.abs(measured - lastSent) > 2) {
        lastSent = measured;
        void Promise.resolve(invoke("resize_tray_flyout", { logicalHeight: measured })).catch(() => undefined);
      }
    };
    const schedule = () => {
      if (rafId) window.cancelAnimationFrame(rafId);
      rafId = window.requestAnimationFrame(syncHeight);
    };
    schedule();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(schedule) : null;
    observer?.observe(node);
    const settleTimer = window.setTimeout(schedule, 120);
    return () => {
      if (rafId) window.cancelAnimationFrame(rafId);
      window.clearTimeout(settleTimer);
      observer?.disconnect();
    };
  }, [isForeground, flyoutMode, mixerOpen, mixer, subscriptionProviders.length, peripheralSnapshot]);

  useEffect(() => {
    let disposed = false;
    let unlistenMode: (() => void) | undefined;
    listen<string>("pulse://flyout-mode", event => {
      if (disposed) return;
      const mode = event.payload;
      if (
        mode === "audio" ||
        mode === "quotas" ||
        mode === "clock" ||
        mode === "peripherals" ||
        mode === "cpu" ||
        mode === "ram" ||
        mode === "gpu" ||
        mode === "network" ||
        mode === "full"
      ) {
        setFlyoutMode(mode);
        if (mode === "audio") {
          setMixerOpen(true);
          setDevPortsOpen(false);
        }
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlistenMode = cleanup;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      if (unlistenMode) unlistenMode();
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    invoke<BetaFeaturesConfig>("get_beta_features")
      .then(cfg => {
        if (!disposed && cfg && typeof cfg.peripheralBattery === "boolean") {
          setPeripheralBatteryEnabled(cfg.peripheralBattery);
          setCustomDockEnabled(Boolean(cfg.customDock));
          if (!cfg.peripheralBattery) {
            setPeripheralSnapshot(null);
          }
        }
      })
      .catch(() => undefined);

    listen<BetaFeaturesConfig>("pulse://beta-features-changed", event => {
      if (!disposed && event.payload && typeof event.payload.peripheralBattery === "boolean") {
        setPeripheralBatteryEnabled(event.payload.peripheralBattery);
        setCustomDockEnabled(Boolean(event.payload.customDock));
        if (!event.payload.peripheralBattery) {
          setPeripheralSnapshot(null);
        }
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  // Carrega bateria de periféricos de forma leve quando o flyout está visível e o recurso Beta está ativo.
  useEffect(() => {
    if (isForeground !== true || !peripheralBatteryEnabled) return;
    let disposed = false;
    const timers: number[] = [];
    const loadPeripherals = async () => {
      try {
        const snap = await invoke<PeripheralBatterySnapshot>("get_peripheral_batteries");
        if (!disposed && snap && Array.isArray(snap.devices)) {
          setPeripheralSnapshot(snap);
        }
      } catch {
        // Mantém silencioso no flyout
      }
    };
    timers.push(
      window.setTimeout(() => {
        if (disposed) return;
        void loadPeripherals();
        timers.push(window.setInterval(() => void loadPeripherals(), 30_000));
      }, 150),
    );
    return () => {
      disposed = true;
      timers.forEach(timer => {
        window.clearTimeout(timer);
        window.clearInterval(timer);
      });
    };
  }, [isForeground, peripheralBatteryEnabled]);

  const updateSubscriptionProviders = (newProviders?: ProviderUsage[], scanStatus?: string) => {
    if (Array.isArray(newProviders) && newProviders.length > 0) {
      setSubscriptionProviders(prev => {
        const hasMeasured = newProviders.some(hasMeasuredQuota);
        if (hasMeasured) {
          try {
            localStorage.setItem("pulse-subscription-providers", JSON.stringify(newProviders));
          } catch {}
          return newProviders;
        }
        if (prev.some(hasMeasuredQuota)) {
          return prev;
        }
        return newProviders;
      });
    }
    if (scanStatus) {
      setSubscriptionScanStatus(scanStatus);
    }
  };

  const loadData = async () => {
    try {
      const result = await invoke<SystemOverview>("get_system_overview");
      if (result && Array.isArray(result.topProcesses)) {
        setOverview(previous => ({
          ...result,
          topProcesses: result.topProcesses.length > 0 ? result.topProcesses : (previous?.topProcesses ?? []),
        }));
        const cpu =
          typeof result.cpuPercent === "number" && !Number.isNaN(result.cpuPercent)
            ? Math.max(0, Math.min(100, result.cpuPercent))
            : Number.NaN;
        const ram =
          typeof result.memoryTotalGb === "number" && result.memoryTotalGb > 0 && typeof result.memoryUsedGb === "number"
            ? Math.round((result.memoryUsedGb / result.memoryTotalGb) * 100)
            : Number.NaN;
        setCpuHistory(prev =>
          [...prev, cpu].slice(-20),
        );
        setRamHistory(prev =>
          [...prev, ram].slice(-20),
        );
        if (typeof result.gpuPercent === "number" && Number.isFinite(result.gpuPercent)) {
          const gpuPct = result.gpuPercent;
          setFlyoutMetricHistories(prev => ({
            ...prev,
            "gpu.usage": [...(prev["gpu.usage"] ?? []), gpuPct].slice(-20),
          }));
        }
      }
    } catch {
      // Continua silencioso no flyout
    }
  };

  useEffect(() => {
    if (isForeground !== true) return;

    void loadData();
    const timer = window.setInterval(() => void loadData(), TELEMETRY_POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [isForeground]);

  // Temperaturas em streaming adiado: a primeira leitura só parte 1,2 s após
  // abrir (caminho crítico limpo: overview + áudio), depois a cada 15 s.
  useEffect(() => {
    if (isForeground !== true) return;
    let disposed = false;
    const timers: number[] = [];
    const loadThermal = async () => {
      try {
        const result = await invoke<Performance>("get_performance_details");
        if (disposed || !result || typeof result !== "object") return;
        const sensors = Array.isArray(result.thermalSensors)
          ? result.thermalSensors.filter(
              (sensor): sensor is ThermalSensor =>
                !!sensor &&
                typeof sensor.celsius === "number" &&
                Number.isFinite(sensor.celsius) &&
                typeof sensor.label === "string" &&
                sensor.label.length > 0,
            )
          : [];
        setThermalSensors(sensors);
        const cpuT = sensors.find(s => /cpu|package|tctl|tdie|core/i.test(s.label));
        const gpuT = sensors.find(s => /gpu|nvidia|radeon|amdgpu/i.test(s.label));
        if (cpuT || gpuT) {
          setFlyoutMetricHistories(prev => ({
            ...prev,
            ...(cpuT ? { "cpu.temp": [...(prev["cpu.temp"] ?? []), cpuT.celsius].slice(-20) } : {}),
            ...(gpuT ? { "gpu.temp": [...(prev["gpu.temp"] ?? []), gpuT.celsius].slice(-20) } : {}),
          }));
        }
      } catch {
        // Continua silencioso no flyout
      }
      try {
        const hw = await invoke<HardwareTelemetrySnapshot>("get_hardware_telemetry");
        if (!disposed && hw && typeof hw === "object" && Array.isArray(hw.metrics)) {
          setHardwareTelemetry(hw);
          setFlyoutMetricHistories(prev => {
            const next = { ...prev };
            for (const item of hw.metrics) {
              if (typeof item.value === "number" && Number.isFinite(item.value)) {
                next[item.id] = [...(next[item.id] ?? []), item.value].slice(-20);
              }
            }
            return next;
          });
        }
      } catch {
        // Continua silencioso se o comando não estiver disponível
      }
      try {
        const dev = await invoke<PerformanceDevices>("get_performance_devices");
        if (!disposed && dev && typeof dev === "object") {
          setFlyoutDevices(dev);
          const adapters = Array.isArray(dev.adapters?.value) ? dev.adapters.value : [];
          let dl = 0;
          let ul = 0;
          let hasNet = false;
          for (const adapter of adapters) {
            if (typeof adapter?.receivedBps?.value === "number" && Number.isFinite(adapter.receivedBps.value)) {
              dl += adapter.receivedBps.value;
              hasNet = true;
            }
            if (typeof adapter?.sentBps?.value === "number" && Number.isFinite(adapter.sentBps.value)) {
              ul += adapter.sentBps.value;
              hasNet = true;
            }
          }
          if (hasNet) {
            setFlyoutMetricHistories(prev => ({
              ...prev,
              "net.download": [...(prev["net.download"] ?? []), Math.round(dl)].slice(-20),
              "net.upload": [...(prev["net.upload"] ?? []), Math.round(ul)].slice(-20),
            }));
          }
        }
      } catch {
        // Continua silencioso no flyout
      }
    };
    timers.push(
      window.setTimeout(() => {
        if (disposed) return;
        void loadThermal();
        timers.push(window.setInterval(() => void loadThermal(), THERMAL_POLL_INTERVAL_MS));
      }, THERMAL_INITIAL_DELAY_MS),
    );
    return () => {
      disposed = true;
      timers.forEach(timer => {
        window.clearTimeout(timer);
        window.clearInterval(timer);
      });
    };
  }, [isForeground]);

  useEffect(() => {
    if (isForeground !== true) return;
    let disposed = false;
    void invoke<AudioDeviceInventory>("get_audio_devices")
      .then(result => {
        if (disposed) return;
        setAudioDevices(result && Array.isArray(result.input) && Array.isArray(result.output)
          ? result
          : {
              input: [],
              output: [],
              unavailableReason: `${currentPlatformCopy().osSubject} não retornou a lista de dispositivos de áudio.`,
            });
      })
      .catch(error => {
        if (!disposed) {
          setAudioDevices({
            input: [],
            output: [],
            unavailableReason: typeof error === "string" ? error : "Não foi possível consultar o Core Audio.",
          });
        }
      });
    return () => { disposed = true; };
  }, [isForeground]);

  const changeAudioDevice = async (direction: "input" | "output", deviceId: string) => {
    if (!deviceId || audioBusy) return;
    setAudioBusy(direction);
    setAudioError("");
    try {
      const result = await invoke<AudioDeviceInventory>("set_default_audio_device", {
        direction,
        deviceId,
      });
      if (result && Array.isArray(result.input) && Array.isArray(result.output)) {
        setAudioDevices(result);
      } else {
        setAudioError(`${currentPlatformCopy().osSubject} não confirmou a alteração do dispositivo.`);
      }
    } catch (error) {
      setAudioError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu alterar o dispositivo padrão.`);
    } finally {
      setAudioBusy(null);
    }
  };

  const sanitizeMixerLevel = (value: unknown): number | undefined =>
    typeof value === "number" && Number.isFinite(value)
      ? Math.max(0, Math.min(1, value))
      : undefined;

  const loadMixer = useCallback(async (deviceId: string | null, silent = false) => {
    if (!silent) {
      setMixerLoading(true);
      setMixerError("");
    }
    try {
      const result = await invoke<AudioMixerInventory>("get_audio_mixer", {
        deviceId,
      });
      if (result && Array.isArray(result.apps)) {
        setMixer(result);
        if (!silent) setMixerError("");
      } else if (!silent) {
        setMixerError(`${currentPlatformCopy().osSubject} não retornou as sessões de áudio.`);
      }
    } catch (error) {
      if (!silent) {
        setMixerError(typeof error === "string" ? error : "Não foi possível consultar o mixer de volume.");
      }
    } finally {
      if (!silent) setMixerLoading(false);
    }
  }, []);

  const mixerOutputId = audioDevices?.outputDefaultId ?? null;

  useEffect(() => {
    if (flyoutMode === "audio" && isForeground === true) {
      setMixerOpen(true);
      void loadMixer(mixerOutputId);
    }
  }, [flyoutMode, isForeground, loadMixer, mixerOutputId]);

  const toggleMixer = () => {
    const next = !mixerOpen;
    setMixerOpen(next);
    if (next) {
      setDevPortsOpen(false);
      void loadMixer(mixerOutputId);
    }
  };

  const loadDevPorts = useCallback(async (forceRefresh = false, silent = false) => {
    if (!silent) {
      setDevPortsLoading(true);
      setDevPortsError("");
    }
    try {
      const result = await invoke<DevPortsInventory>("get_dev_ports", { forceRefresh });
      if (result && Array.isArray(result.ports)) {
        setDevPorts(result);
        if (!silent) setDevPortsError("");
      } else if (!silent) {
        setDevPortsError("Não foi possível consultar as portas em escuta.");
      }
    } catch (error) {
      if (!silent) {
        setDevPortsError(typeof error === "string" ? error : "Falha ao consultar portas locais.");
      }
    } finally {
      if (!silent) setDevPortsLoading(false);
    }
  }, []);

  const toggleDevPorts = () => {
    const next = !devPortsOpen;
    setDevPortsOpen(next);
    if (next) {
      setMixerOpen(false);
      void loadDevPorts(true);
    }
  };

  const handleCopyPortUrl = async (entry: DevPortEntry) => {
    try {
      await navigator.clipboard.writeText(entry.url);
      setCopiedPortId(entry.id);
      window.setTimeout(() => {
        setCopiedPortId(current => (current === entry.id ? null : current));
      }, 1600);
    } catch {
      // Clipboard pode não estar disponível em ambientes restritos
    }
  };

  const handleOpenPortUrl = (entry: DevPortEntry) => {
    void Promise.resolve(openUrl(entry.url)).catch(() => undefined);
  };

  const handleKillDevPort = async (entry: DevPortEntry) => {
    if (killingPortId) return;
    setKillingPortId(entry.id);
    setDevPortsError("");
    try {
      const updated = await invoke<DevPortsInventory>("kill_dev_port", {
        port: entry.port,
        pid: entry.pid,
        environment: entry.environment,
        wslDistro: entry.wslDistro ?? null,
      });
      if (updated && Array.isArray(updated.ports)) {
        setDevPorts(updated);
      } else {
        setDevPorts(previous =>
          previous
            ? { ...previous, ports: previous.ports.filter(item => item.id !== entry.id) }
            : previous,
        );
      }
    } catch (error) {
      setDevPortsError(
        typeof error === "string"
          ? error
          : `Não foi possível encerrar ${entry.projectName} (PID ${entry.pid}).`,
      );
    } finally {
      setKillingPortId(null);
    }
  };

  useEffect(() => {
    if (isForeground !== true) return;
    void loadDevPorts(false, true);
  }, [isForeground, loadDevPorts]);

  useEffect(() => {
    if (!devPortsOpen || isForeground !== true) return;
    const timer = window.setInterval(() => {
      if (killingPortId) return;
      void loadDevPorts(true, true);
    }, MIXER_POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [devPortsOpen, isForeground, killingPortId, loadDevPorts]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen("pulse://dev-ports-changed", () => {
      void loadDevPorts(false, true);
    })
      .then(cleanup => {
        unlisten = cleanup;
      })
      .catch(() => undefined);
    return () => {
      if (unlisten) unlisten();
    };
  }, [loadDevPorts]);

  // Acompanha a saída padrão atual: trocou a saída com o mixer aberto,
  // o mixer passa a controlar a nova saída.
  useEffect(() => {
    if (!mixerOpen || isForeground !== true) return;
    void loadMixer(mixerOutputId, true);
  }, [mixerOpen, isForeground, mixerOutputId, loadMixer]);

  // Polling leve enquanto aberto; pausa durante ajustes e comandos para
  // não brigar com o slider arrastado.
  useEffect(() => {
    if (!mixerOpen || isForeground !== true) return;
    const timer = window.setInterval(() => {
      if (mixerAdjusting.current || mixerBusy) return;
      void loadMixer(mixerOutputId, true);
    }, MIXER_POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [mixerOpen, isForeground, mixerOutputId, mixerBusy, loadMixer]);

  useEffect(() => () => {
    mixerTimers.current.forEach(timer => window.clearTimeout(timer));
    mixerTimers.current.clear();
  }, []);

  const scheduleMixerCommit = (key: string, commit: () => void) => {
    const previous = mixerTimers.current.get(key);
    if (previous) window.clearTimeout(previous);
    mixerTimers.current.set(key, window.setTimeout(() => {
      mixerTimers.current.delete(key);
      mixerAdjusting.current = false;
      commit();
    }, MIXER_VOLUME_DEBOUNCE_MS));
  };

  const handleAppVolumeSlider = (appName: string, percent: number) => {
    if (!Number.isFinite(percent)) return;
    const level = Math.max(0, Math.min(1, percent / 100));
    mixerAdjusting.current = true;
    setMixer(previous => previous
      ? { ...previous, apps: previous.apps.map(app => app.appName === appName ? { ...app, volume: level } : app) }
      : previous);
    scheduleMixerCommit(`vol:${appName}`, () => {
      setMixerBusy(`vol:${appName}`);
      void invoke<AudioMixerInventory>("set_audio_mixer_app_volume", {
        deviceId: mixerOutputId,
        appName,
        volume: level,
      }).then(result => {
        if (result && Array.isArray(result.apps)) {
          setMixer(result);
          setMixerError("");
        }
      }).catch(error => {
        setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu ajustar o volume.`);
        void loadMixer(mixerOutputId, true);
      }).finally(() => setMixerBusy(null));
    });
  };

  const handleAppMuteToggle = (app: AudioMixerApp) => {
    const next = !app.muted;
    const key = `mute:${app.appName}`;
    setMixer(previous => previous
      ? { ...previous, apps: previous.apps.map(entry => entry.appName === app.appName ? { ...entry, muted: next } : entry) }
      : previous);
    setMixerBusy(key);
    void invoke<AudioMixerInventory>("set_audio_mixer_app_muted", {
      deviceId: mixerOutputId,
      appName: app.appName,
      muted: next,
    }).then(result => {
      if (result && Array.isArray(result.apps)) {
        setMixer(result);
        setMixerError("");
      }
    }).catch(error => {
      setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu silenciar o app.`);
      void loadMixer(mixerOutputId, true);
    }).finally(() => setMixerBusy(null));
  };

  const handleMasterVolumeSlider = (percent: number) => {
    if (!Number.isFinite(percent)) return;
    const level = Math.max(0, Math.min(1, percent / 100));
    mixerAdjusting.current = true;
    setMixer(previous => previous ? { ...previous, masterVolume: level } : previous);
    scheduleMixerCommit("__master_vol", () => {
      setMixerBusy("__master_vol");
      void invoke<AudioMixerInventory>("set_audio_mixer_master", {
        deviceId: mixerOutputId,
        volume: level,
      }).then(result => {
        if (result && Array.isArray(result.apps)) {
          setMixer(result);
          setMixerError("");
        }
      }).catch(error => {
        setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu ajustar o volume geral.`);
        void loadMixer(mixerOutputId, true);
      }).finally(() => setMixerBusy(null));
    });
  };

  const handleMasterMuteToggle = () => {
    const next = !(mixer?.masterMuted ?? false);
    setMixer(previous => previous ? { ...previous, masterMuted: next } : previous);
    setMixerBusy("__master_mute");
    void invoke<AudioMixerInventory>("set_audio_mixer_master", {
      deviceId: mixerOutputId,
      muted: next,
    }).then(result => {
      if (result && Array.isArray(result.apps)) {
        setMixer(result);
        setMixerError("");
      }
    }).catch(error => {
      setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu ajustar o volume geral.`);
      void loadMixer(mixerOutputId, true);
    }).finally(() => setMixerBusy(null));
  };

  const masterLevel = sanitizeMixerLevel(mixer?.masterVolume);
  const mixerAppCount = mixer && Array.isArray(mixer.apps) ? mixer.apps.length : 0;
  const devPortCount = devPorts && Array.isArray(devPorts.ports) ? devPorts.ports.length : 0;

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen<{ providers?: ProviderUsage[]; scanStatus?: string }>(
      "pulse://subscription-usage-updated",
      event => {
        const payload = event.payload;
        if (payload) {
          updateSubscriptionProviders(payload.providers, payload.scanStatus);
        }
      },
    )
      .then(cleanup => {
        unlisten = cleanup;
      })
      .catch(() => undefined);

    const handleStorage = (event: StorageEvent) => {
      if (event.key === "pulse-subscription-providers" && event.newValue) {
        try {
          const parsed = JSON.parse(event.newValue);
          if (Array.isArray(parsed) && parsed.length > 0) {
            setSubscriptionProviders(parsed);
          }
        } catch {}
      }
    };
    window.addEventListener("storage", handleStorage);

    return () => {
      if (unlisten) unlisten();
      window.removeEventListener("storage", handleStorage);
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    void invoke<{ providers?: ProviderUsage[]; scanStatus?: string }>("get_subscription_usage", { forceRefresh: false })
      .then(result => {
        if (!disposed && result) {
          updateSubscriptionProviders(result.providers, result.scanStatus);
        }
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
  }, []);

  useEffect(() => {
    if (isForeground !== true) return;
    let disposed = false;
    const readQuotas = async () => {
      // Feedback imediato no clique do tray: o backend pode responder "ready"
      // a partir do cache de 60s; o loop abaixo corrige para o estado real.
      setSubscriptionScanStatus("running");
      for (let attempt = 0; attempt < 12 && !disposed; attempt += 1) {
        try {
          const result = await invoke<{ providers?: ProviderUsage[]; scanStatus?: string }>("get_subscription_usage", { forceRefresh: false });
          if (result) {
            updateSubscriptionProviders(result.providers, result.scanStatus);
            if (result.scanStatus !== "running") break;
          }
          await new Promise(resolve => window.setTimeout(resolve, 700));
        } catch {
          if (!disposed) setSubscriptionScanStatus("ready");
          break;
        }
      }
    };
    void readQuotas();
    return () => { disposed = true; };
  }, [isForeground]);

  const memoryPercent =
    overview && typeof overview.memoryTotalGb === "number" && overview.memoryTotalGb > 0 && typeof overview.memoryUsedGb === "number"
      ? Math.round((overview.memoryUsedGb / overview.memoryTotalGb) * 100)
      : undefined;

  const diskPercent =
    overview && typeof overview.diskTotalGb === "number" && overview.diskTotalGb > 0 && typeof overview.diskUsedGb === "number"
      ? Math.round((overview.diskUsedGb / overview.diskTotalGb) * 100)
      : undefined;
  const diskHealth = getDiskCapacityHealth(diskPercent);
  const flyoutCpuSensor = selectCpuSensor(thermalSensors);
  const flyoutGpuSensor = selectGpuSensor(thermalSensors);
  const flyoutGpuUsage =
    overview && typeof overview.gpuPercent === "number" && Number.isFinite(overview.gpuPercent)
      ? Math.max(0, Math.min(100, overview.gpuPercent))
      : undefined;
  // Durante o loading o card de GPU entra como skeleton: o layout nasce em 2×2
  // e só colapsa o Disco para a linha inteira se a coleta confirmar que não há GPU.
  const flyoutLoading = overview == null;
  const showFlyoutGpuCard = flyoutLoading || flyoutGpuSensor !== undefined || flyoutGpuUsage !== undefined;
  const flyoutNetTotals = useMemo(() => {
    const adapters = Array.isArray(flyoutDevices?.adapters?.value) ? flyoutDevices.adapters.value : [];
    let dl = 0;
    let ul = 0;
    let measured = false;
    for (const adapter of adapters) {
      if (typeof adapter?.receivedBps?.value === "number" && Number.isFinite(adapter.receivedBps.value)) {
        dl += adapter.receivedBps.value;
        measured = true;
      }
      if (typeof adapter?.sentBps?.value === "number" && Number.isFinite(adapter.sentBps.value)) {
        ul += adapter.sentBps.value;
        measured = true;
      }
    }
    return measured ? { dl, ul } : { dl: null, ul: null };
  }, [flyoutDevices]);

  const flyoutUnifiedMetrics = useMemo(
    () =>
      buildUnifiedMetrics({
        cpuPercent: overview?.cpuPercent ?? null,
        memoryPercent: memoryPercent ?? null,
        memoryUsedGb: overview?.memoryUsedGb ?? null,
        memoryTotalGb: overview?.memoryTotalGb ?? null,
        diskPercent: diskPercent ?? null,
        diskUsedGb: overview?.diskUsedGb ?? null,
        diskTotalGb: overview?.diskTotalGb ?? null,
        systemDiskLabel: pc.systemDiskUpper,
        gpuPercent: flyoutGpuUsage ?? null,
        gpuName: hardwareTelemetry?.gpu?.name ?? null,
        downloadBps: flyoutNetTotals.dl,
        uploadBps: flyoutNetTotals.ul,
        cpuTempCelsius: flyoutCpuSensor?.celsius ?? null,
        cpuTempSource: flyoutCpuSensor?.source ?? null,
        gpuTempCelsius: flyoutGpuSensor?.celsius ?? null,
        gpuTempSource: flyoutGpuSensor?.source ?? null,
        extraThermalSensors: thermalSensors,
        hardwareTelemetry,
      }),
    [
      overview,
      memoryPercent,
      diskPercent,
      pc.systemDiskUpper,
      flyoutGpuUsage,
      hardwareTelemetry,
      flyoutNetTotals,
      flyoutCpuSensor,
      flyoutGpuSensor,
      thermalSensors,
    ],
  );

  const flyoutMetricsById = useMemo(() => {
    const map = new Map(flyoutUnifiedMetrics.map(item => [item.id, item]));
    return map;
  }, [flyoutUnifiedMetrics]);

  const usingDefaultTray = isDefaultTraySelection(telemetryPrefs.trayMetrics);

  const handleSlotChange = (slotIndex: number, metricId: string) => {
    const nextSlots = [...telemetryPrefs.trayMetrics];
    while (nextSlots.length <= slotIndex) {
      nextSlots.push("cpu.usage");
    }
    const previousId = nextSlots[slotIndex];
    const duplicateIdx = nextSlots.findIndex((id, idx) => idx !== slotIndex && id === metricId);
    if (duplicateIdx >= 0 && previousId) {
      // Troca os slots de posição em vez de encolher o número de gráficos do Tray.
      nextSlots[duplicateIdx] = previousId;
    }
    nextSlots[slotIndex] = metricId;
    saveFlyoutTelemetryPrefs({
      ...telemetryPrefs,
      trayMetrics: nextSlots,
    });
  };
  const visibleQuotaProviders = useMemo(
    () => subscriptionProviders.filter(provider => provider.disabled !== true && hasMeasuredQuota(provider)),
    [subscriptionProviders],
  );
  const openrouterCredits = visibleQuotaProviders.find(provider => provider.id === "openrouter")?.creditsRemaining;
  const hasQuotaResult = visibleQuotaProviders.length > 0;
  const isQuotaRefreshing = subscriptionScanStatus === "running";

  const handleClose = async () => {
    try {
      await invoke("hide_tray_flyout");
    } catch {
      // Ignora erro
    }
  };

  // Abre a janela principal já na área pedida (mesmo fluxo dos cards de cota)
  const openMainArea = (area: NavigationItem | "Recursos Beta" | "Informações") => {
    void Promise.resolve(invoke("show_main_module", { module: area })).catch(() => undefined);
  };

  // Dispositivos conectados com percentual medido para a faixa compacta do flyout
  const flyoutPeripherals = useMemo(() => {
    if (!peripheralBatteryEnabled || !peripheralSnapshot?.devices) return [];
    return peripheralSnapshot.devices.filter(device => {
      if (!device.connected) return false;
      const pct = device.batteryPercent?.value;
      return typeof pct === "number" && Number.isFinite(pct) && pct >= 0 && pct <= 100;
    });
  }, [peripheralBatteryEnabled, peripheralSnapshot]);

  const peripheralKindShort = (kind: PeripheralKind): string => {
    switch (kind) {
      case "mouse":
        return "Mouse";
      case "keyboard":
        return "Teclado";
      case "headset":
        return "Fone";
      case "controller":
        return "Controle";
      case "stylus":
        return "Caneta";
      default:
        return "Perif.";
    }
  };

  // Props de card clicável/acessível por teclado que leva a uma área da janela principal
  const metricCardLink = (area: NavigationItem, label: string) => ({
    role: "button" as const,
    tabIndex: 0,
    "aria-label": label,
    title: `Clique para abrir ${area}`,
    onClick: () => openMainArea(area),
    onKeyDown: (event: ReactKeyboardEvent<HTMLElement>) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        openMainArea(area);
      }
    },
  });

  const handleExit = async () => {
    try {
      await invoke("exit_app");
    } catch {
      window.close();
    }
  };

  const confirmTerminateProcess = async () => {
    if (!processToClose) return;
    setTerminatingId(processToClose.id);
    setProcessError("");
    try {
      await invoke("terminate_process", { id: processToClose.id });
      setOverview(previous => previous ? {
        ...previous,
        topProcesses: previous.topProcesses.filter(process => process.id !== processToClose.id),
      } : previous);
      setProcessToClose(null);
      setResourceRefreshToken(value => value + 1);
      void loadData();
    } catch (error) {
      setProcessError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu fechar este aplicativo.`);
    } finally {
      setTerminatingId(null);
    }
  };

  const isResourcePanel =
    flyoutMode === "cpu" || flyoutMode === "ram" || flyoutMode === "gpu" || flyoutMode === "network";

  const flyoutSubtitle =
    flyoutMode === "audio"
      ? "PAINEL DE ÁUDIO"
      : flyoutMode === "quotas"
        ? "COTAS DE IA"
        : flyoutMode === "clock"
          ? "DATA E HORA"
          : flyoutMode === "peripherals"
            ? "PERIFÉRICOS"
            : flyoutMode === "cpu"
              ? "CPU · APLICATIVOS"
              : flyoutMode === "ram"
                ? "RAM · APLICATIVOS"
                : flyoutMode === "gpu"
                  ? "GPU · APLICATIVOS"
                  : flyoutMode === "network"
                    ? "REDE · APLICATIVOS"
                    : "PAINEL RÁPIDO";

  const showMetricsSection = flyoutMode === "full" && !customDockEnabled;
  const showAudioSection = flyoutMode === "full" || flyoutMode === "audio";
  const showDevPortsSub = flyoutMode === "full";
  const showPeripheralsSection =
    flyoutMode === "peripherals" ||
    (flyoutMode === "full" && peripheralBatteryEnabled && flyoutPeripherals.length > 0);
  const showQuotasSection =
    flyoutMode === "quotas" || (flyoutMode === "full" && !customDockEnabled);
  const showProcessesSection = flyoutMode === "full";

  const handleAddTraySlot = () => {
    if (telemetryPrefs.trayMetrics.length >= MAX_TRAY_METRICS) return;
    const used = new Set(telemetryPrefs.trayMetrics);
    const nextMetric =
      flyoutUnifiedMetrics.find(item => !used.has(item.id))?.id ?? "cpu.usage";
    saveFlyoutTelemetryPrefs({
      ...telemetryPrefs,
      trayMetrics: [...telemetryPrefs.trayMetrics, nextMetric],
    });
  };

  const handleRemoveTraySlot = (slotIndex: number) => {
    if (telemetryPrefs.trayMetrics.length <= 1) return;
    saveFlyoutTelemetryPrefs({
      ...telemetryPrefs,
      trayMetrics: telemetryPrefs.trayMetrics.filter((_, idx) => idx !== slotIndex),
    });
  };

  return (
    <div className="tray-flyout-window">
      <aside
        ref={flyoutContainerRef}
        className={`tray-flyout-container${flyoutMode !== "full" ? " is-modular-popup" : ""}`}
        role="complementary"
        aria-label="Painel rápido do tray"
      >
        <header className="flyout-header">
          <div className="flyout-brand">
            <span
              className="flyout-brand-mark"
              role={!overview || isQuotaRefreshing ? "status" : undefined}
              aria-label={!overview ? "Conectando à telemetria local" : isQuotaRefreshing ? "Atualizando cotas de IA" : undefined}
              title={!overview ? "Conectando à telemetria local…" : isQuotaRefreshing ? "Atualizando cotas de IA…" : undefined}
            >
              <PulseMark animated={!overview || isQuotaRefreshing} />
            </span>
            <div>
              <h2>Pulse</h2>
              <div className="flyout-brand-sub">
                <p>{flyoutSubtitle}</p>
                {!overview && flyoutMode === "full" && <span className="flyout-loading-tag">CONECTANDO</span>}
              </div>
            </div>
            {showQuotasSection && typeof openrouterCredits === "number" && Number.isFinite(openrouterCredits) && (
              <span className="flyout-training-credit" title="Saldo OpenRouter disponível em dólares (USD)" aria-label="Saldo OpenRouter disponível em dólares (USD)">
                {formatUsd(openrouterCredits)}
              </span>
            )}
          </div>
          <div className="flyout-header-actions">
            <button
              type="button"
              className="flyout-theme-toggle"
              aria-label={`Alternar para tema ${theme === "light" ? "escuro" : "claro"}`}
              title={`Tema atual: ${theme === "light" ? "Claro (Porcelain)" : "Escuro (Obsidian)"}`}
              onClick={toggleTheme}
            >
              {theme === "light" ? (
                <Sun className="theme-toggle-icon" size={20} aria-hidden="true" />
              ) : (
                <Moon className="theme-toggle-icon" size={20} aria-hidden="true" />
              )}
            </button>
            <button
              aria-label="Fechar painel rápido"
              className="flyout-close-button"
              onClick={() => void handleClose()}
            >
              ✕
            </button>
          </div>
        </header>

        {flyoutMode === "clock" && (
          <Suspense fallback={<PulseLoading />}>
            <ShellClockPopup />
          </Suspense>
        )}

        {isResourcePanel && (
          <ResourceProcessPanel
            key={flyoutMode}
            kind={flyoutMode as ResourceKind}
            isForeground={isForeground}
            closingId={terminatingId}
            refreshToken={resourceRefreshToken}
            onRequestClose={process => {
              setProcessError("");
              setProcessToClose(resourceProcessToTopProcess(process));
            }}
            onOpenPerformance={() => {
              void invoke("show_main_module", { module: "Desempenho" }).catch(() => undefined);
            }}
          />
        )}

        {showMetricsSection && (
        <section className="flyout-metrics">
          <div className="flyout-metrics-header">
            <span>TELEMETRIA ({telemetryPrefs.trayMetrics.length}/{MAX_TRAY_METRICS})</span>
            <button
              type="button"
              className={`flyout-customize-btn ${customizeOpen ? "is-active" : ""}`}
              aria-expanded={customizeOpen}
              aria-label="Personalizar gráficos do painel rápido"
              onClick={() => setCustomizeOpen(v => !v)}
            >
              <SlidersHorizontal size={11} aria-hidden="true" />
              <span>{customizeOpen ? "Concluir" : "Personalizar"}</span>
            </button>
          </div>

          {customizeOpen && (
            <div className="flyout-customize-panel" role="region" aria-label={`Configurar até ${MAX_TRAY_METRICS} gráficos do tray`}>
              <div className="flyout-customize-slots">
                {telemetryPrefs.trayMetrics.map((currentId, slotIdx) => (
                  <label key={slotIdx} className="flyout-slot-field">
                    <div className="flyout-slot-field-head">
                      <span>GRÁFICO {slotIdx + 1}</span>
                      {telemetryPrefs.trayMetrics.length > 1 && (
                        <button
                          type="button"
                          className="flyout-slot-remove"
                          aria-label={`Remover gráfico ${slotIdx + 1}`}
                          onClick={() => handleRemoveTraySlot(slotIdx)}
                        >
                          ✕
                        </button>
                      )}
                    </div>
                    <select
                      aria-label={`Métrica do slot ${slotIdx + 1} do tray`}
                      value={currentId}
                      onChange={event => handleSlotChange(slotIdx, event.target.value)}
                    >
                      {flyoutUnifiedMetrics.map(option => (
                        <option key={option.id} value={option.id}>
                          {option.label}
                          {option.value != null ? ` (${formatTelemetryNumber(option.value, option.unit)})` : ""}
                        </option>
                      ))}
                    </select>
                  </label>
                ))}
              </div>
              <div className="flyout-customize-footer">
                {telemetryPrefs.trayMetrics.length < MAX_TRAY_METRICS ? (
                  <button
                    type="button"
                    className="flyout-reset-btn"
                    onClick={handleAddTraySlot}
                  >
                    + Adicionar atalho ({telemetryPrefs.trayMetrics.length}/{MAX_TRAY_METRICS})
                  </button>
                ) : (
                  <small>Limite de {MAX_TRAY_METRICS} atalhos atingido</small>
                )}
                <button
                  type="button"
                  className="flyout-reset-btn"
                  onClick={() =>
                    saveFlyoutTelemetryPrefs({
                      ...telemetryPrefs,
                      trayMetrics: [...DEFAULT_TRAY_METRICS],
                    })
                  }
                >
                  Restaurar padrão
                </button>
              </div>
            </div>
          )}

          {usingDefaultTray ? (
            <>
              <div className="flyout-metrics-row">
                <div className="flyout-metric-card is-clickable" {...metricCardLink("Desempenho", "Abrir Desempenho — CPU")}>
                  <div className="flyout-metric-head">
                    <span>CPU</span>
                    <strong title={flyoutCpuSensor ? `${flyoutCpuSensor.label} · ${flyoutCpuSensor.source}` : undefined}>
                      {overview ? (
                        `${metric(overview.cpuPercent, "%")}${flyoutCpuSensor ? ` · ${metric(flyoutCpuSensor.celsius, " °C")}` : ""}`
                      ) : (
                        <span className="flyout-skeleton-value" aria-hidden="true" />
                      )}
                    </strong>
                  </div>
                  <SparklineChart
                    data={cpuHistory}
                    color="var(--neu-accent)"
                    height={20}
                    ariaLabel="Gráfico de histórico de CPU no tray"
                  />
                </div>

                <div className="flyout-metric-card is-clickable" {...metricCardLink("Desempenho", "Abrir Desempenho — Memória RAM")}>
                  <div className="flyout-metric-head">
                    <span>RAM</span>
                    <strong>
                      {overview ? (
                        `${metric(overview.memoryUsedGb, " GB")} (${metric(memoryPercent, "%")})`
                      ) : (
                        <span className="flyout-skeleton-value" aria-hidden="true" />
                      )}
                    </strong>
                  </div>
                  <SparklineChart
                    data={ramHistory}
                    color="var(--neu-signal-secondary)"
                    height={20}
                    ariaLabel="Gráfico de histórico de Memória RAM no tray"
                  />
                </div>
              </div>

              <div className="flyout-metrics-row flyout-metrics-row--split">
                <div
                  className={`flyout-metric-card disk-health-card disk-health-${diskHealth} is-clickable`}
                  style={showFlyoutGpuCard ? undefined : { gridColumn: "1 / -1" }}
                  {...metricCardLink("Armazenamento", `Abrir Armazenamento — ${pc.systemDisk}`)}
                >
                  <div className="flyout-metric-head">
                    <div className="disk-metric-label">
                      <span>{pc.systemDiskUpper}</span>
                      {overview && <DiskHealthBadge health={diskHealth} />}
                    </div>
                    <strong>
                      {overview ? metric(diskPercent, "%") : <span className="flyout-skeleton-value" aria-hidden="true" />}
                    </strong>
                  </div>
                  <MiniCapacityBar
                    usedGb={overview?.diskUsedGb}
                    totalGb={overview?.diskTotalGb}
                    percent={diskPercent}
                    color={diskCapacityColor(diskHealth)}
                    loading={flyoutLoading}
                    ariaLabel="Gráfico de alocação de disco no tray"
                  />
                </div>

                {showFlyoutGpuCard && (
                  <div className="flyout-metric-card is-clickable" {...metricCardLink("Desempenho", "Abrir Desempenho — GPU")}>
                    <div className="flyout-metric-head">
                      <span>GPU</span>
                      <strong
                        title={
                          flyoutLoading
                            ? undefined
                            : flyoutGpuSensor
                              ? `${flyoutGpuSensor.label} · ${flyoutGpuSensor.source}`
                              : "Nenhum sensor de temperatura da GPU respondeu"
                        }
                      >
                        {flyoutLoading ? (
                          <span className="flyout-skeleton-value" aria-hidden="true" />
                        ) : flyoutGpuSensor ? (
                          `${metric(flyoutGpuSensor.celsius)} °C`
                        ) : (
                          "—"
                        )}
                      </strong>
                    </div>
                    <MiniUsageBar
                      percent={flyoutGpuUsage}
                      color="var(--neu-info)"
                      ariaLabel="Uso da GPU no tray"
                      leftLabel={flyoutLoading ? undefined : `USO ${metric(flyoutGpuUsage, "%")}`}
                      rightLabel={flyoutLoading ? undefined : flyoutGpuSensor ? flyoutGpuSensor.source : "SEM SENSOR"}
                    />
                  </div>
                )}
              </div>
            </>
          ) : (
            <div className="flyout-metrics-row">
              {telemetryPrefs.trayMetrics.slice(0, MAX_TRAY_METRICS).map(slotId => {
                const item = flyoutMetricsById.get(slotId);
                if (slotId === "storage.system_disk") {
                  return (
                    <div
                      key={slotId}
                      className={`flyout-metric-card disk-health-card disk-health-${diskHealth} is-clickable`}
                      {...metricCardLink("Armazenamento", `Abrir Armazenamento — ${pc.systemDisk}`)}
                    >
                      <div className="flyout-metric-head">
                        <div className="disk-metric-label">
                          <span>{pc.systemDiskUpper}</span>
                          {overview && <DiskHealthBadge health={diskHealth} />}
                        </div>
                        <strong>{overview ? metric(diskPercent, "%") : "—"}</strong>
                      </div>
                      <MiniCapacityBar
                        usedGb={overview?.diskUsedGb}
                        totalGb={overview?.diskTotalGb}
                        percent={diskPercent}
                        color={diskCapacityColor(diskHealth)}
                        loading={flyoutLoading}
                        ariaLabel="Gráfico de alocação de disco no tray"
                      />
                    </div>
                  );
                }
                const history =
                  slotId === "cpu.usage"
                    ? cpuHistory
                    : slotId === "ram.usage"
                      ? ramHistory
                      : flyoutMetricHistories[slotId] ??
                        (item && typeof item.value === "number" ? [item.value] : []);
                const label = item?.shortLabel ?? slotId.toUpperCase();
                const valueText = item ? formatTelemetryNumber(item.value, item.unit) : "Indisponível";
                const color = item ? telemetryMetricColor(item) : "var(--neu-accent)";
                const autoScale = item ? item.maxValue == null && item.unit !== "%" : true;
                const maxVal = item?.maxValue ?? (item?.unit === "%" ? 100 : 10);
                return (
                  <div
                    key={slotId}
                    className="flyout-metric-card is-clickable"
                    {...metricCardLink("Desempenho", `Abrir Desempenho — ${item?.label ?? slotId}`)}
                  >
                    <div className="flyout-metric-head">
                      <span title={item?.label}>{label}</span>
                      <strong title={item?.detail ?? item?.source}>{valueText}</strong>
                    </div>
                    <SparklineChart
                      data={history}
                      color={color}
                      height={20}
                      max={maxVal}
                      autoScale={autoScale}
                      loading={flyoutLoading && history.length === 0}
                      ariaLabel={`Gráfico de ${item?.label ?? slotId} no tray`}
                    />
                  </div>
                );
              })}
            </div>
          )}
        </section>
        )}

        {showAudioSection && (
        <section className="flyout-audio" aria-labelledby="flyout-audio-title">
          <div className="flyout-section-title">
            <span id="flyout-audio-title">{pc.flyoutAudio}</span>
            <small>PADRÕES</small>
          </div>
          {audioDevices?.unavailableReason ? (
            <p className="flyout-audio-unavailable" role="status">{audioDevices.unavailableReason}</p>
          ) : (
            <div className="flyout-audio-grid">
              <label className="flyout-audio-field">
                <span>SAÍDA PADRÃO</span>
                <select
                  aria-label="Dispositivo de saída padrão"
                  value={audioDevices?.outputDefaultId || ""}
                  disabled={!audioDevices || audioDevices.output.length === 0 || audioBusy != null}
                  onChange={event => void changeAudioDevice("output", event.target.value)}
                >
                  {!audioDevices && <option value="">Consultando dispositivos…</option>}
                  {audioDevices?.output.length === 0 && <option value="">Nenhuma saída disponível</option>}
                  {audioDevices?.output.map(device => <option value={device.id} key={device.id}>{device.name}</option>)}
                </select>
              </label>
              <label className="flyout-audio-field">
                <span>ENTRADA PADRÃO</span>
                <select
                  aria-label="Dispositivo de entrada padrão"
                  value={audioDevices?.inputDefaultId || ""}
                  disabled={!audioDevices || audioDevices.input.length === 0 || audioBusy != null}
                  onChange={event => void changeAudioDevice("input", event.target.value)}
                >
                  {!audioDevices && <option value="">Consultando dispositivos…</option>}
                  {audioDevices?.input.length === 0 && <option value="">Nenhuma entrada disponível</option>}
                  {audioDevices?.input.map(device => <option value={device.id} key={device.id}>{device.name}</option>)}
                </select>
              </label>
            </div>
          )}
          {audioBusy && <p className="flyout-audio-status" role="status">Aplicando dispositivo de {audioBusy === "input" ? "entrada" : "saída"}…</p>}
          {audioError && <p className="flyout-audio-error" role="alert">{audioError}</p>}
          <div className="flyout-mixer">
            <button
              type="button"
              className="flyout-mixer-toggle"
              aria-expanded={mixerOpen}
              aria-controls="flyout-volume-mixer"
              onClick={toggleMixer}
            >
              <span className="flyout-mixer-chevron" aria-hidden="true">{mixerOpen ? "▾" : "▸"}</span>
              VOLUME MIXER
              {mixerOpen && mixerAppCount > 0 && (
                <small>{mixerAppCount} {mixerAppCount === 1 ? "APP" : "APPS"}</small>
              )}
            </button>
            {mixerOpen && (
              <div className="flyout-mixer-body" id="flyout-volume-mixer">
                {mixerLoading && !mixer ? (
                  <p className="flyout-audio-status" role="status">Consultando apps com áudio…</p>
                ) : mixerError ? (
                  <p className="flyout-audio-error" role="alert">{mixerError}</p>
                ) : mixer?.unavailableReason ? (
                  <p className="flyout-audio-unavailable" role="status">{mixer.unavailableReason}</p>
                ) : (
                  <>
                    {masterLevel != null && (
                      <div className="flyout-mixer-row flyout-mixer-master">
                        <div className="flyout-mixer-head">
                          <span className="flyout-mixer-name" title={mixer?.deviceName ?? "Saída atual"}>VOLUME GERAL</span>
                          <span className="flyout-mixer-pct">{Math.round(masterLevel * 100)}%</span>
                        </div>
                        <div className="flyout-mixer-controls">
                          <button
                            type="button"
                            className="flyout-mixer-mute"
                            aria-pressed={mixer?.masterMuted ?? false}
                            aria-label={`${mixer?.masterMuted ? "Ativar som da saída " : "Silenciar saída "}${mixer?.deviceName ?? "atual"}`}
                            disabled={mixerBusy != null}
                            onClick={handleMasterMuteToggle}
                          >
                            <MixerSpeakerIcon muted={mixer?.masterMuted ?? false} />
                          </button>
                          <input
                            type="range"
                            min={0}
                            max={100}
                            step={1}
                            value={Math.round(masterLevel * 100)}
                            aria-label={`Volume geral da saída ${mixer?.deviceName ?? "atual"}`}
                            disabled={mixerBusy != null}
                            onChange={event => handleMasterVolumeSlider(Number(event.target.value))}
                          />
                        </div>
                      </div>
                    )}
                    {mixer && mixerAppCount > 0 ? (
                      <ul className="flyout-mixer-list">
                        {mixer.apps.map(app => {
                          const level = sanitizeMixerLevel(app.volume) ?? 0;
                          const label = app.displayName || app.appName;
                          return (
                            <li key={app.appName} className="flyout-mixer-row">
                              <div className="flyout-mixer-head">
                                <span className="flyout-mixer-icon" aria-hidden="true">
                                  {app.icon ? (
                                    <img src={app.icon} alt="" loading="lazy" />
                                  ) : (
                                    <MixerSpeakerIcon muted={app.muted} />
                                  )}
                                </span>
                                <span
                                  className="flyout-mixer-name"
                                  title={`${label}${app.sessionCount > 1 ? ` · ${app.sessionCount} sessões` : ""}`}
                                >
                                  {label}
                                </span>
                                <span className="flyout-mixer-pct">{app.muted ? "MUDO" : `${Math.round(level * 100)}%`}</span>
                              </div>
                              <div className="flyout-mixer-controls">
                                <button
                                  type="button"
                                  className="flyout-mixer-mute"
                                  aria-pressed={app.muted}
                                  aria-label={app.muted ? `Ativar som de ${label}` : `Silenciar ${label}`}
                                  disabled={mixerBusy != null}
                                  onClick={() => handleAppMuteToggle(app)}
                                >
                                  <MixerSpeakerIcon muted={app.muted} />
                                </button>
                                <input
                                  type="range"
                                  min={0}
                                  max={100}
                                  step={1}
                                  value={Math.round(level * 100)}
                                  aria-label={`Volume de ${label}`}
                                  disabled={mixerBusy != null}
                                  onChange={event => handleAppVolumeSlider(app.appName, Number(event.target.value))}
                                />
                              </div>
                            </li>
                          );
                        })}
                      </ul>
                    ) : (
                      <p className="flyout-audio-unavailable" role="status">Nenhum app com áudio ativo nesta saída.</p>
                    )}
                    <button
                      type="button"
                      className="flyout-mixer-refresh"
                      disabled={mixerLoading}
                      onClick={() => void loadMixer(mixerOutputId)}
                    >
                      ⟳ ATUALIZAR
                    </button>
                  </>
                )}
              </div>
            )}
            {pc.osLabel === "Windows" && (
              <div className="flyout-audio-legacy">
                <button
                  type="button"
                  className="flyout-mixer-toggle"
                  onClick={() => {
                    setLegacyAudioError("");
                    void invoke("open_legacy_audio_panel").catch(error => {
                      setLegacyAudioError(typeof error === "string" ? error : "Não foi possível abrir o painel de áudio do Windows.");
                    });
                  }}
                >
                  Abrir painel de áudio clássico do Windows
                </button>
                {legacyAudioError && <p className="flyout-audio-error" role="alert">{legacyAudioError}</p>}
              </div>
            )}
          </div>
          {showDevPortsSub && (
          <div className="flyout-dev-ports">
            <button
              type="button"
              className="flyout-mixer-toggle flyout-dev-ports-toggle"
              aria-expanded={devPortsOpen}
              aria-controls="flyout-dev-ports-list"
              onClick={toggleDevPorts}
            >
              <span className="flyout-mixer-chevron" aria-hidden="true">{devPortsOpen ? "▾" : "▸"}</span>
              PORTAS &amp; PROJETOS DEV
              <small className={devPortCount > 0 ? "is-active" : undefined}>
                {devPortCount > 0 ? `${devPortCount} ${devPortCount === 1 ? "ATIVO" : "ATIVOS"}` : "0 ATIVOS"}
              </small>
            </button>
            {devPortsOpen && (
              <div className="flyout-dev-ports-body" id="flyout-dev-ports-list">
                {devPortsLoading && !devPorts ? (
                  <p className="flyout-audio-status" role="status">Verificando portas locais e WSL…</p>
                ) : devPortsError ? (
                  <p className="flyout-audio-error" role="alert">{devPortsError}</p>
                ) : devPorts?.unavailableReason ? (
                  <p className="flyout-audio-unavailable" role="status">{devPorts.unavailableReason}</p>
                ) : devPorts && devPortCount > 0 ? (
                  <ul className="flyout-dev-ports-list">
                    {devPorts.ports.map(entry => {
                      const envLabel = entry.environment === "wsl"
                        ? `WSL${entry.wslDistro ? ` (${entry.wslDistro})` : ""}`
                        : "Win";
                      const detailsTitle = [
                        entry.projectName,
                        entry.url,
                        entry.projectPath,
                        entry.commandLine,
                      ]
                        .filter(Boolean)
                        .join("\n");
                      const isKilling = killingPortId === entry.id;
                      const isCopied = copiedPortId === entry.id;

                      return (
                        <li key={entry.id} className="flyout-port-row">
                          <button
                            type="button"
                            className="flyout-port-badge"
                            title={`Abrir ${entry.url} no navegador`}
                            aria-label={`Abrir porta ${entry.port} de ${entry.projectName} (${entry.url})`}
                            onClick={() => handleOpenPortUrl(entry)}
                          >
                            :{entry.port}
                          </button>
                          <div className="flyout-port-identity" title={detailsTitle}>
                            <strong>{entry.projectName}</strong>
                            <small>
                              {entry.runtime} · {envLabel} · PID {entry.pid}
                            </small>
                          </div>
                          <div className="flyout-port-actions">
                            <button
                              type="button"
                              className={`flyout-port-action-btn${isCopied ? " is-copied" : ""}`}
                              title={isCopied ? "URL copiada!" : `Copiar ${entry.url}`}
                              aria-label={`Copiar URL de ${entry.projectName} (${entry.url})`}
                              onClick={() => void handleCopyPortUrl(entry)}
                            >
                              {isCopied ? "✓" : "⧉"}
                            </button>
                            <button
                              type="button"
                              className="flyout-port-action-btn"
                              title={`Abrir ${entry.url}`}
                              aria-label={`Abrir ${entry.url} no navegador`}
                              onClick={() => handleOpenPortUrl(entry)}
                            >
                              ↗
                            </button>
                            <button
                              type="button"
                              className="flyout-process-close"
                              title={`Encerrar ${entry.processName} (PID ${entry.pid}) na porta ${entry.port}`}
                              aria-label={`Encerrar ${entry.projectName} na porta ${entry.port}`}
                              disabled={killingPortId != null}
                              onClick={() => void handleKillDevPort(entry)}
                            >
                              {isKilling ? "…" : "✕"}
                            </button>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                ) : (
                  <p className="flyout-audio-unavailable" role="status">
                    Nenhuma porta de desenvolvimento em escuta.
                  </p>
                )}
                <button
                  type="button"
                  className="flyout-mixer-refresh"
                  disabled={devPortsLoading}
                  onClick={() => void loadDevPorts(true)}
                >
                  ⟳ ATUALIZAR
                </button>
              </div>
            )}
          </div>
          )}
        </section>
        )}

        {showPeripheralsSection && flyoutMode === "peripherals" && (
          <section className="flyout-peripherals flyout-peripherals-dedicated" aria-label="Periféricos">
            <Suspense fallback={<PulseLoading />}>
              <PeripheralBattery compact />
            </Suspense>
          </section>
        )}

        {showPeripheralsSection && flyoutMode === "full" && (
          <section className="flyout-peripherals" aria-label="Periféricos">
            <div className="flyout-section-title">
              <span>PERIFÉRICOS</span>
              <small>
                {flyoutPeripherals.length} {flyoutPeripherals.length === 1 ? "CONECTADO" : "CONECTADOS"}
              </small>
            </div>
            <div className="flyout-peripheral-strip">
              {flyoutPeripherals.map(device => {
                const pct = Math.round(device.batteryPercent.value as number);
                const isLow = pct <= 20;
                const isCharging = device.charging === true;
                const kindLabel = peripheralKindShort(device.kind);
                const titleParts = [
                  device.name,
                  device.hardwareName && device.hardwareName !== device.name
                    ? `(${device.hardwareName})`
                    : null,
                  `${kindLabel} · ${pct}%${isCharging ? " · Carregando" : ""}`,
                  "Clique para abrir Recursos Beta",
                ].filter(Boolean);

                return (
                  <button
                    key={device.id}
                    type="button"
                    className={`flyout-peripheral-chip${isLow ? " is-low" : ""}${isCharging ? " is-charging" : ""}`}
                    title={titleParts.join(" — ")}
                    aria-label={`${device.name}, ${kindLabel}, ${pct}%${isCharging ? ", carregando" : ""}${isLow ? ", bateria baixa" : ""}. Abrir Recursos Beta`}
                    onClick={() => openMainArea("Recursos Beta")}
                  >
                    <span className="flyout-peripheral-kind">{kindLabel}</span>
                    <strong className="flyout-peripheral-name">{device.name}</strong>
                    <span className={`flyout-peripheral-pct${isLow ? " is-low" : isCharging ? " is-charging" : ""}`}>
                      {isCharging ? <span aria-hidden="true">⚡</span> : null}
                      {pct}%
                    </span>
                  </button>
                );
              })}
            </div>
          </section>
        )}

        {showQuotasSection && (
        <section className="flyout-quotas" aria-label="Cotas de assinaturas de IA">
          <div className="flyout-section-title">
            <span>COTAS DE IA</span>
            <small>
              {visibleQuotaProviders.length || "—"} DISPONÍVEIS
              {isQuotaRefreshing && (
                <span className="flyout-quota-sync" role="status" aria-label="Atualizando cotas de IA">
                  <i aria-hidden="true" />ATUALIZANDO…
                </span>
              )}
            </small>
          </div>
          {isQuotaRefreshing && !hasQuotaResult ? <p className="flyout-quota-empty">Consultando fontes locais…</p> : visibleQuotaProviders.length > 0 ? (
            <div className="flyout-quota-grid">
              {visibleQuotaProviders.map(provider => {
                const trayWindows = selectFlyoutQuotaWindows(provider.windows);
                const planName = provider.plan?.trim() ? provider.plan.toUpperCase() : "ATUAL";

                const openQuotas = () => openMainArea("Cotas de IA");
                const windowPaces = trayWindows.map(w => computeQuotaPace(w));
                const urgentPace =
                  windowPaces.find(p => p?.status === "exhausted") ??
                  windowPaces.find(p => p?.status === "will-deplete") ??
                  windowPaces.find(p => p?.status === "tight") ??
                  null;
                const urgentBadge =
                  urgentPace?.status === "exhausted"
                    ? { tone: "danger" as const, label: "ESGOTADA", title: "Cota esgotada — aguardando reset" }
                    : urgentPace?.status === "will-deplete" && urgentPace.timeToDepleteMs != null
                      ? {
                          tone: "danger" as const,
                          label: `! ~${formatCompactDuration(urgentPace.timeToDepleteMs)}`,
                          title: `No ritmo atual, esgota em ~${formatCompactDuration(urgentPace.timeToDepleteMs)} antes do reset`,
                        }
                      : urgentPace?.status === "tight"
                        ? { tone: "warning" as const, label: "NO LIMITE", title: "No ritmo atual, chega perto de 100% antes do reset" }
                        : null;
                const resetSummary = trayWindows
                  .map(window => {
                    const countdown = formatCountdown(window.resetsAtUnixSeconds);
                    return countdown ? `${shortQuotaWindowLabel(window)} renova em ${countdown}` : null;
                  })
                  .filter(Boolean)
                  .join(" · ");

                return (
                  <article
                    className="flyout-quota-mini-card is-clickable"
                    key={provider.id}
                    role="button"
                    tabIndex={0}
                    aria-label={`Abrir Cotas de IA: ${provider.provider}${resetSummary ? ` — ${resetSummary}` : ""}`}
                    title={[urgentBadge?.title, resetSummary, "Clique para abrir Cotas de IA"].filter(Boolean).join("\n")}
                    onClick={openQuotas}
                    onKeyDown={event => {
                      if (event.key === "Enter" || event.key === " ") {
                        event.preventDefault();
                        openQuotas();
                      }
                    }}
                  >
                    <header className="flyout-quota-head">
                      <div className="flyout-quota-brand">
                        <ProviderIcon providerId={provider.id} size={15} />
                        <strong title={provider.provider}>{provider.provider}</strong>
                      </div>
                      <div className="flyout-quota-badges">
                        {urgentBadge && (
                          <span
                            className={`flyout-quota-alert is-${urgentBadge.tone}`}
                            title={urgentBadge.title}
                          >
                            {urgentBadge.label}
                          </span>
                        )}
                        <small className="flyout-quota-plan">{planName}</small>
                      </div>
                    </header>
                    {provider.id === "openrouter" && provider.creditsRemaining != null ? (
                      <div className="flyout-quota-usd">
                        <span>SALDO</span>
                        <strong>{formatUsd(provider.creditsRemaining)}</strong>
                      </div>
                    ) : trayWindows.length > 0 ? (
                      <div className="flyout-quota-bars">
                        {trayWindows.map((window, idx) => {
                          const remaining = safePercent(window.remainingPercent) ?? 0;
                          const shortLabel = shortQuotaWindowLabel(window);
                          const countdown = formatCountdown(window.resetsAtUnixSeconds);

                          return (
                            <div className="flyout-quota-row" key={window.id || `${provider.id}-${idx}`}>
                              <span className="flyout-quota-window-label" title={window.label}>
                                {shortLabel}
                              </span>
                              <div className={`flyout-quota-bar${countdown ? " has-countdown" : ""}`}>
                                <i
                                  style={{ width: `${remaining}%` }}
                                  className={remaining <= 20 ? "is-critical" : remaining <= 45 ? "is-warning" : ""}
                                />
                                {countdown && (
                                  <span className="flyout-quota-countdown" aria-hidden="true">
                                    {countdown === "renovado" ? "renovado" : `↻ ${countdown}`}
                                  </span>
                                )}
                              </div>
                              <span className="flyout-quota-value">{Math.round(remaining)}%</span>
                            </div>
                          );
                        })}
                      </div>
                    ) : (
                      <div className="flyout-quota-credit">
                        <span>COTA</span>
                        <strong>Confirmada</strong>
                      </div>
                    )}
                  </article>
                );
              })}
            </div>
          ) : <p className="flyout-quota-empty">Nenhuma cota confirmada nesta consulta.</p>}
        </section>
        )}

        {showProcessesSection && (
        <section className="flyout-processes">
          <div className="flyout-section-title">
            <span>TOP PROCESSOS</span>
            <small>{!overview ? "CONECTANDO…" : "MAIOR CONSUMO DE MEMÓRIA"}</small>
          </div>
          <ul className="flyout-process-list">
            {!overview ? (
              Array.from({ length: 4 }).map((_, i) => (
                <li key={`skeleton-${i}`} className="flyout-process-skeleton" aria-hidden="true">
                  <span className="flyout-skeleton-box rank" />
                  <div className="flyout-skeleton-details">
                    <span className="flyout-skeleton-box title" />
                    <span className="flyout-skeleton-box sub" />
                  </div>
                  <span className="flyout-skeleton-box mem" />
                </li>
              ))
            ) : overview.topProcesses?.length ? (
              overview.topProcesses.slice(0, 5).map((p, i) => (
                <li key={p.id}>
                  <span className="flyout-process-rank">{String(i + 1).padStart(2, "0")}</span>
                  <div className="flyout-process-identity">
                    <span className={`flyout-process-icon ${p.icon ? "" : "flyout-process-icon-empty"}`} aria-hidden="true">
                      {p.icon ? <img src={p.icon} alt="" /> : <ProcessFallbackIcon kind={p.systemKind} />}
                    </span>
                    <span className="flyout-process-name" title={[p.displayName || p.name, p.name, p.publisher].filter(Boolean).join(" · ")}>
                      <strong>{p.displayName || p.name}</strong>
                      <small>
                        {[p.name, p.publisher].filter(Boolean).join(" · ") || `PID ${p.id}`}
                        {(p.processCount ?? 1) > 1 ? ` · ${p.processCount} processos` : ""}
                      </small>
                    </span>
                  </div>
                  <span className="flyout-process-mem">{metric(p.memoryMb, " MB")}</span>
                  <button
                    type="button"
                    className="flyout-process-close"
                    aria-label={`Fechar ${p.displayName || p.name}`}
                    disabled={p.name.toLocaleLowerCase("pt-BR").startsWith("pulse")}
                    onClick={() => { setProcessError(""); setProcessToClose(p); }}
                  >
                    ✕
                  </button>
                </li>
              ))
            ) : (
              <li className="flyout-process-empty muted">Processos indisponíveis nesta coleta.</li>
            )}
          </ul>
        </section>
        )}

        {!isResourcePanel && (
          <footer className="flyout-actions">
            <button
              aria-label="Abrir interface completa"
              className="flyout-btn-primary"
              onClick={onOpenMain}
            >
              ABRIR INTERFACE COMPLETA ↗
            </button>
            <button
              aria-label="Sair do aplicativo"
              className="flyout-btn-danger"
              onClick={() => void handleExit()}
            >
              SAIR
            </button>
          </footer>
        )}
        {processToClose && (
          <div className="process-confirmation" role="dialog" aria-modal="true" aria-label="Confirmar encerramento do processo">
            <p>Fechar <strong>{processToClose.displayName || processToClose.name}</strong>?</p>
            <small>
              {isWslHostProcess(processToClose)
                ? "Isso desligará o WSL e encerrará todas as distribuições e processos Linux em execução."
                : `Serão encerrados todos os ${processToClose.processCount ?? 1} processos deste grupo${(processToClose.processCount ?? 1) === 1 ? "" : " ao mesmo tempo"}. Se necessário, será usado o encerramento forçado. Trabalho não salvo pode ser perdido.`}
            </small>
            {processError && <span role="status">{processError}</span>}
            <div>
              <button type="button" onClick={() => void confirmTerminateProcess()} disabled={terminatingId != null}>
                {terminatingId != null ? "FECHANDO…" : "FECHAR AGORA"}
              </button>
              <button type="button" onClick={() => setProcessToClose(null)} disabled={terminatingId != null}>CANCELAR</button>
            </div>
          </div>
        )}
      </aside>
    </div>
  );
}

function MainApp({
  theme,
  toggleTheme,
  isWindowForeground,
}: {
  theme: "light" | "dark";
  toggleTheme: () => void;
  isWindowForeground: boolean | null;
}) {
  const pc = usePlatformCopy();
  const windowLabel = "main";
  const [initialLoadAllowed, setInitialLoadAllowed] = useState(false);
  const [activeArea, setActiveArea] = useState("Visão geral");
  const [overview, setOverview] = useState<SystemOverview>();
  const [performance, setPerformance] = useState<Performance>();
  const [hardwareTelemetry, setHardwareTelemetry] = useState<HardwareTelemetrySnapshot | null>(null);
  const [metricHistories, setMetricHistories] = useState<Record<string, number[]>>({});
  const [telemetryPrefs, setTelemetryPrefs] = useState<TelemetryPreferences>(DEFAULT_TELEMETRY_PREFERENCES);
  const [perfSelectedGroup, setPerfSelectedGroup] = useState<PerformanceGroup | null>(null);
  const [files, setFiles] = useState<RecentFile[]>([]);
  const [startupItems, setStartupItems] = useState<StartupItem[]>([]);
  const [startupItemsLoaded, setStartupItemsLoaded] = useState(false);
  const [startupLoadError, setStartupLoadError] = useState("");
  const [startupEnabled, setStartupEnabled] = useState(false);
  const [autoUpdateEnabled, setAutoUpdateEnabled] = useState(true);
  const [selfUpdateStatus, setSelfUpdateStatus] = useState<SelfUpdateStatus | null>(null);
  const [selfUpdateBusy, setSelfUpdateBusy] = useState(false);
  const selfUpdateMutatedRef = useRef(false);
  const [fileQuery, setFileQuery] = useState("");
  const [fileCategory, setFileCategory] = useState("");
  const [fileSort, setFileSort] = useState("recent");
  const [busy, setBusy] = useState(false);
  const [booting, setBooting] = useState(true);
  const [overviewLoading, setOverviewLoading] = useState(true);
  const [filesLoading, setFilesLoading] = useState(true);
  const [toast, setToast] = useState<ToastStatus | null>(null);
  const [error, setError] = useState("");

  const showToast = (
    type: "loading" | "success" | "info" | "error",
    message: string,
    autoDismissMs?: number,
  ) => {
    setToast({ type, message });
    if (autoDismissMs) {
      window.setTimeout(() => {
        setToast(current => (current?.message === message ? null : current));
      }, autoDismissMs);
    }
  };
  const [debugEnabled, setDebugEnabled] = useState(false);
  const [debugLog, setDebugLog] = useState<DebugEntry[]>([]);
  const [debugAuditInfo, setDebugAuditInfo] = useState<DebugAuditInfo>();
  const [debugQuery, setDebugQuery] = useState("");
  const [debugOutcome, setDebugOutcome] = useState<"all" | "ok" | "error">("all");
  const [debugCategory, setDebugCategory] = useState("all");
  const [debugLoading, setDebugLoading] = useState(false);
  const debugLoadingRef = useRef(false);
  const [showCloseDialog, setShowCloseDialog] = useState(false);
  const [storageSubTab, setStorageSubTab] = useState<"analyzer" | "recent" | "cleanup">("analyzer");
  const [customFolders, setCustomFolders] = useState<string[]>([]);
  const [newFolderPath, setNewFolderPath] = useState<string>("");
  const [folderActionLoading, setFolderActionLoading] = useState(false);
  const [cpuHistory, setCpuHistory] = useState<number[]>([]);
  const [ramHistory, setRamHistory] = useState<number[]>([]);
  const [gpuHistory, setGpuHistory] = useState<number[]>([]);
  const [devices, setDevices] = useState<PerformanceDevices>();
  const [downloadHistory, setDownloadHistory] = useState<number[]>([]);
  const [uploadHistory, setUploadHistory] = useState<number[]>([]);
  const [startupSort, setStartupSort] = useState<"recommended" | "slowest" | "name" | "status">("recommended");
  const [startupSearch, setStartupSearch] = useState("");
  const [processToClose, setProcessToClose] = useState<TopProcess | null>(null);
  const [terminatingProcessId, setTerminatingProcessId] = useState<number | null>(null);
  const [processSort, setProcessSort] = useState<ProcessSortColumn>("memory");
  const [processSortDirection, setProcessSortDirection] = useState<ProcessSortDirection>("desc");
  const [betaFeatures, setBetaFeatures] = useState<BetaFeaturesConfig>(DEFAULT_BETA_FEATURES);
  const initialLoadStarted = useRef(false);
  const lastOverviewCollectionAt = useRef(0);

  const startupStats = useMemo(() => {
    const total = startupItems.length;
    const active = startupItems.filter(i => i.enabled).length;
    const disabled = startupItems.filter(i => !i.enabled).length;
    const slowest = startupItems.filter(
      i =>
        i.impact === "Alto impacto" ||
        (i.startupTimeMs != null && i.startupTimeMs >= 1000),
    ).length;
    return { total, active, disabled, slowest };
  }, [startupItems]);

  const filteredStartupItems = useMemo(() => {
    let list = [...startupItems];

    if (startupSearch.trim()) {
      const q = startupSearch.toLowerCase().trim();
      list = list.filter(
        i =>
          i.name.toLowerCase().includes(q) ||
          i.command.toLowerCase().includes(q) ||
          i.origin.toLowerCase().includes(q),
      );
    }

    list.sort((a, b) => {
      const compareSlowest = (first: StartupItem, second: StartupItem) => {
        const getWeight = (item: StartupItem) => {
          if (
            item.impact === "Alto impacto" ||
            (item.startupTimeMs != null && item.startupTimeMs >= 1000)
          )
            return 3;
          if (
            item.impact === "Médio impacto" ||
            (item.startupTimeMs != null && item.startupTimeMs >= 300)
          )
            return 2;
          if (item.impact === "Baixo impacto") return 1;
          return 0;
        };
        const diff = getWeight(second) - getWeight(first);
        if (diff !== 0) return diff;
        const timeA = first.startupTimeMs ?? 0;
        const timeB = second.startupTimeMs ?? 0;
        if (timeB !== timeA) return timeB - timeA;
        return first.name.localeCompare(second.name, "pt-BR");
      };

      if (startupSort === "recommended") {
        if (a.enabled !== b.enabled) return a.enabled ? -1 : 1;
        return compareSlowest(a, b);
      }
      if (startupSort === "slowest") {
        return compareSlowest(a, b);
      }
      if (startupSort === "name") {
        return a.name.localeCompare(b.name, "pt-BR");
      }
      if (startupSort === "status") {
        if (a.enabled !== b.enabled) return a.enabled ? -1 : 1;
        return a.name.localeCompare(b.name, "pt-BR");
      }
      return 0;
    });

    return list;
  }, [startupItems, startupSearch, startupSort]);

  const debugStats = useMemo(() => {
    const durations = debugLog
      .map(entry => entry.durationMs)
      .filter(value => typeof value === "number" && Number.isFinite(value));
    const errors = debugLog.filter(entry => entry.outcome === "error").length;
    const slowest = durations.length ? Math.max(...durations) : undefined;
    const average = durations.length
      ? Math.round(durations.reduce((total, value) => total + value, 0) / durations.length)
      : undefined;
    return { total: debugLog.length, errors, slowest, average };
  }, [debugLog]);

  const debugCategories = useMemo(
    () => Array.from(new Set(debugLog.map(entry => entry.category ?? "application"))).sort(),
    [debugLog],
  );

  const visibleNavigationItems = useMemo(
    () =>
      ALL_NAVIGATION_ITEMS.filter(
        // "Arquivos" saiu do menu: o gerenciador é janela própria (`files`) e
        // abriria a mesma tela duas vezes dentro do painel.
        item =>
          (item !== "Debug" || debugEnabled) &&
          (item !== "Assistente" || betaFeatures.pulseAssistant) &&
          item !== "Arquivos",
      ),
    [debugEnabled, betaFeatures.pulseAssistant],
  );

  const filteredDebugLog = useMemo(() => {
    const query = debugQuery.trim().toLocaleLowerCase("pt-BR");
    return [...debugLog]
      .reverse()
      .filter(entry => debugOutcome === "all" || entry.outcome === debugOutcome)
      .filter(entry => debugCategory === "all" || (entry.category ?? "application") === debugCategory)
      .filter(entry => {
        if (!query) return true;
        return [entry.operation, entry.message, entry.source, entry.category, entry.stage, entry.detail, entry.context]
          .filter(Boolean)
          .some(value => value!.toLocaleLowerCase("pt-BR").includes(query));
      });
  }, [debugCategory, debugLog, debugOutcome, debugQuery]);

  const groupedDebugLog = useMemo(
    () => groupConsecutiveDebugEntries(filteredDebugLog),
    [filteredDebugLog],
  );


  // Revela a janela nativa após a primeira pintura do React: a janela `main`
  // nasce oculta (visible: false) para que o plugin window-state restaure o
  // tamanho salvo e o tema seja aplicado antes de qualquer pixel aparecer,
  // eliminando o clarão branco e o salto de resize do arranque.
  // Com a splash nativa ativa o Rust devolve `true` e mantém a `main` oculta
  // até `boot_complete`; sem foreground a coleta inicial nunca começaria, então
  // ela é liberada aqui. Sem splash (Linux/macOS/falha) o fluxo antigo vale.
  useEffect(() => {
    void Promise.resolve(invoke<boolean | undefined>("frontend_ready"))
      .then(splashActive => {
        if (splashActive === true) setInitialLoadAllowed(true);
      })
      .catch(() => undefined);
  }, []);

  // Painel pronto: o Rust mostra a `main` e encerra a splash com fade.
  // Idempotente; sem splash ativa o comando não faz nada.
  useEffect(() => {
    if (!booting) {
      void Promise.resolve(invoke("boot_complete")).catch(() => undefined);
    }
  }, [booting]);

  useEffect(() => {
    if (isWindowForeground === true) {
      setInitialLoadAllowed(true);
    }
  }, [isWindowForeground]);

  const memoryPercent =
    overview && typeof overview.memoryTotalGb === "number" && overview.memoryTotalGb > 0 && typeof overview.memoryUsedGb === "number"
      ? Math.round((overview.memoryUsedGb / overview.memoryTotalGb) * 100)
      : undefined;

  const diskPercent =
    overview && typeof overview.diskTotalGb === "number" && overview.diskTotalGb > 0 && typeof overview.diskUsedGb === "number"
      ? Math.round((overview.diskUsedGb / overview.diskTotalGb) * 100)
      : undefined;
  const diskHealth = getDiskCapacityHealth(diskPercent);
  const gpuPercent =
    overview && typeof overview.gpuPercent === "number" && Number.isFinite(overview.gpuPercent)
      ? Math.max(0, Math.min(100, overview.gpuPercent))
      : undefined;
  const cpuSampleCount = cpuHistory.filter(value => Number.isFinite(value)).length;
  const ramSampleCount = ramHistory.filter(value => Number.isFinite(value)).length;
  const gpuSampleCount = gpuHistory.filter(value => Number.isFinite(value)).length;
  // Uma única amostra renderiza só o marcador e parece um gráfico zerado.
  // Mantemos o skeleton até haver pontos suficientes para uma tendência legível.
  const cpuChartLoading = overviewLoading || (
    cpuSampleCount > 0 && cpuSampleCount < MIN_CHART_HISTORY_SAMPLES
  );
  const ramChartLoading = overviewLoading || (
    ramSampleCount > 0 && ramSampleCount < MIN_CHART_HISTORY_SAMPLES
  );
  const gpuChartLoading = overviewLoading || (
    gpuSampleCount > 0 && gpuSampleCount < MIN_CHART_HISTORY_SAMPLES
  );

  const updateTelemetryPrefs = useCallback((next: TelemetryPreferences) => {
    const clean = sanitizeTelemetryPreferences(next);
    setTelemetryPrefs(clean);
    void Promise.resolve(
      invoke<TelemetryPreferences>("set_telemetry_preferences", { preferences: clean }),
    ).catch(() => undefined);
  }, []);

  useEffect(() => {
    if (windowLabel !== "main") return;
    let disposed = false;
    void Promise.resolve(invoke<TelemetryPreferences>("get_telemetry_preferences"))
      .then(result => {
        if (!disposed && result && typeof result === "object") {
          setTelemetryPrefs(sanitizeTelemetryPreferences(result));
        }
      })
      .catch(() => undefined);

    let unlisten: (() => void) | undefined;
    listen<TelemetryPreferences>("pulse://telemetry-preferences-updated", event => {
      if (!disposed && event.payload && typeof event.payload === "object") {
        setTelemetryPrefs(sanitizeTelemetryPreferences(event.payload));
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [windowLabel]);

  const loadFiles = async (isInitial = false) => {
    setFilesLoading(true);
    if (!isInitial) {
      showToast("loading", "Buscando arquivos recentes…");
    }
    try {
      const result = await invoke<RecentFile[]>("list_recent_files", { limit: 50 });
      setFiles(Array.isArray(result) ? result : []);
      if (!isInitial) {
        showToast("success", "Arquivos recentes atualizados", 2000);
      }
    } catch {
      setError("Arquivos recentes indisponíveis no momento.");
      showToast("error", "Não foi possível carregar os arquivos recentes", 3000);
    } finally {
      setFilesLoading(false);
    }
  };

  const loadCustomFolders = async () => {
    try {
      const result = await invoke<string[]>("get_custom_scan_folders");
      setCustomFolders(Array.isArray(result) ? result : []);
    } catch {
      // Continua seguro se falhar
    }
  };

  const handleAddCustomFolder = async (folderToAdd?: string) => {
    const target = (folderToAdd ?? newFolderPath).trim();
    if (!target) return;
    setFolderActionLoading(true);
    try {
      const updated = await invoke<string[]>("add_custom_scan_folder", { path: target });
      setCustomFolders(Array.isArray(updated) ? updated : []);
      setNewFolderPath("");
      showToast("success", `Pasta adicionada: ${target}`, 3000);
      void refresh();
    } catch (err) {
      showToast(
        "error",
        typeof err === "string" ? err : "Não foi possível adicionar a pasta.",
        4000,
      );
    } finally {
      setFolderActionLoading(false);
    }
  };

  const handleRemoveCustomFolder = async (pathToRemove: string) => {
    setFolderActionLoading(true);
    try {
      const updated = await invoke<string[]>("remove_custom_scan_folder", { path: pathToRemove });
      setCustomFolders(Array.isArray(updated) ? updated : []);
      showToast("info", `Pasta removida: ${pathToRemove}`, 3000);
      void refresh();
    } catch (err) {
      showToast(
        "error",
        typeof err === "string" ? err : "Não foi possível remover a pasta.",
        4000,
      );
    } finally {
      setFolderActionLoading(false);
    }
  };

  const loadPerformance = async () => {
    try {
      const result = await invoke<Performance>("get_performance_details");
      if (result && typeof result === "object") {
        setPerformance(result);
      }
    } catch {
      // Continua seguro se falhar
    }
  };

  const loadHardwareTelemetry = async () => {
    try {
      const result = await invoke<HardwareTelemetrySnapshot>("get_hardware_telemetry");
      if (result && typeof result === "object" && Array.isArray(result.metrics)) {
        setHardwareTelemetry(result);
        setMetricHistories(prev => {
          const next = { ...prev };
          for (const item of result.metrics) {
            if (typeof item.value === "number" && Number.isFinite(item.value)) {
              next[item.id] = [...(next[item.id] ?? []), item.value].slice(-30);
            }
          }
          return next;
        });
      }
    } catch {
      // Continua seguro se falhar
    }
  };

  const loadDevices = async () => {
    try {
      const result = await invoke<PerformanceDevices>("get_performance_devices");
      if (!result || typeof result !== "object") return;
      setDevices(result);
      const adapters = Array.isArray(result.adapters?.value) ? result.adapters.value : [];
      let download = 0;
      let upload = 0;
      let measured = false;
      for (const adapter of adapters) {
        const received = adapter?.receivedBps?.value;
        const sent = adapter?.sentBps?.value;
        if (typeof received === "number" && Number.isFinite(received)) {
          download += received;
          measured = true;
        }
        if (typeof sent === "number" && Number.isFinite(sent)) {
          upload += sent;
          measured = true;
        }
      }
      if (measured) {
        setDownloadHistory(previous => [...previous, Math.round(download)].slice(-30));
        setUploadHistory(previous => [...previous, Math.round(upload)].slice(-30));
      }
    } catch {
      // Continua seguro se falhar
    }
  };

  const collect = async () => {
    lastOverviewCollectionAt.current = Date.now();
    try {
      const result = await invoke<SystemOverview>("get_system_overview");
      if (result && Array.isArray(result.topProcesses)) {
        setOverview(result);
        setError("");
        const cpu =
          typeof result.cpuPercent === "number" && !Number.isNaN(result.cpuPercent)
            ? Math.max(0, Math.min(100, result.cpuPercent))
            : Number.NaN;
        const ram =
          typeof result.memoryTotalGb === "number" && result.memoryTotalGb > 0 && typeof result.memoryUsedGb === "number"
            ? Math.round((result.memoryUsedGb / result.memoryTotalGb) * 100)
            : Number.NaN;
        const gpu =
          typeof result.gpuPercent === "number" && !Number.isNaN(result.gpuPercent)
            ? Math.max(0, Math.min(100, result.gpuPercent))
            : Number.NaN;
        setCpuHistory(prev =>
          [...prev, cpu].slice(-30),
        );
        setRamHistory(prev =>
          [...prev, ram].slice(-30),
        );
        setGpuHistory(prev =>
          [...prev, gpu].slice(-30),
        );
      } else {
        setOverview(undefined);
      }
    } catch {
      setError("Telemetria indisponível.");
    }
  };

  useEffect(() => {
    if (
      windowLabel !== "main" ||
      !initialLoadAllowed ||
      initialLoadStarted.current
    ) return;

    initialLoadStarted.current = true;

    // 1. Coleta inicial instantânea da máquina
    let disposed = false;
    let bootTimer: number | undefined;
    let chartSkeletonTimer: number | undefined;
    const minimumBootTime = new Promise<void>(resolve => {
      bootTimer = window.setTimeout(resolve, INITIAL_BOOT_MINIMUM_MS);
    });
    const minimumChartSkeletonTime = new Promise<void>(resolve => {
      chartSkeletonTimer = window.setTimeout(resolve, INITIAL_CHART_SKELETON_MS);
    });
    const initialCollection = collect();
    void Promise.allSettled([initialCollection, minimumChartSkeletonTime]).then(() => {
      if (!disposed) setOverviewLoading(false);
    });
    void Promise.allSettled([initialCollection, minimumBootTime]).then(() => {
      if (!disposed) setBooting(false);
    });

    // 2. Registro e itens de boot escalonados para não concorrer na largada
    const t1 = window.setTimeout(() => {
      void invoke<StartupRegistration>("get_startup_registration")
        .then(x => setStartupEnabled(x?.enabled === true))
        .catch(() => undefined);
      void invoke<SelfUpdateStatus>("get_self_update_status")
        .then(status => {
          if (!disposed && !selfUpdateMutatedRef.current && status && typeof status === "object") {
            setSelfUpdateStatus(status);
            if (typeof status.enabled === "boolean") {
              setAutoUpdateEnabled(status.enabled);
            }
          }
        })
        .catch(() => undefined);
      void loadStartupItems();
    }, 150);

    // 3. Busca de arquivos recentes com indicador transparente e sem travar o mouse
    const t2 = window.setTimeout(() => {
      void loadFiles(true);
    }, 300);

    // 4. Detalhes de GPU / Desempenho escalonados
    const t3 = window.setTimeout(() => {
      void loadPerformance();
    }, 550);

    // 5. Rede e discos físicos depois do restante para não disputar a largada
    const t4 = window.setTimeout(() => {
      void loadDevices();
    }, 800);

    // 6. Telemetria expandida (DXGI VRAM, núcleos CPU, disco I/O, sensores)
    const t5 = window.setTimeout(() => {
      void loadHardwareTelemetry();
    }, 950);

    return () => {
      disposed = true;
      if (bootTimer !== undefined) window.clearTimeout(bootTimer);
      if (chartSkeletonTimer !== undefined) window.clearTimeout(chartSkeletonTimer);
      window.clearTimeout(t1);
      window.clearTimeout(t2);
      window.clearTimeout(t3);
      window.clearTimeout(t4);
      window.clearTimeout(t5);
    };
    // Carga inicial escalonada: roda só na largada, não quando as funções de carga são recriadas.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialLoadAllowed, windowLabel]);

  useEffect(() => {
    if (windowLabel !== "main" || isWindowForeground !== true) return;

    // Retoma imediatamente ao voltar ao primeiro plano, sem duplicar a coleta da abertura.
    if (Date.now() - lastOverviewCollectionAt.current > 500) {
      void collect();
      void loadPerformance();
      void loadDevices();
      void loadHardwareTelemetry();
    }

    const delayUntilNextSample = Math.max(
      0,
      Math.min(
        INITIAL_CHART_SAMPLE_DELAY_MS,
        TELEMETRY_POLL_INTERVAL_MS - (Date.now() - lastOverviewCollectionAt.current),
      ),
    );
    let telemetryTimer: number | undefined;
    const startTimer = window.setTimeout(() => {
      void collect();
      void loadDevices();
      void loadHardwareTelemetry();
      telemetryTimer = window.setInterval(
        () => {
          void collect();
          void loadDevices();
          void loadHardwareTelemetry();
        },
        TELEMETRY_POLL_INTERVAL_MS,
      );
    }, delayUntilNextSample);

    return () => {
      window.clearTimeout(startTimer);
      if (telemetryTimer !== undefined) window.clearInterval(telemetryTimer);
    };
  }, [isWindowForeground, windowLabel]);

  // Clique num card de cota do flyout ou menu da Dock: o backend mostra a janela e pede o módulo.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<string>("pulse://navigate-area", event => {
      if (typeof event.payload !== "string") return;
      const normalized = event.payload === "Assinaturas" ? "Cotas de IA" : event.payload;
      if (
        (ALL_NAVIGATION_ITEMS as readonly string[]).includes(normalized) ||
        normalized === "Recursos Beta" ||
        normalized === "Informações"
      ) {
        setActiveArea(normalized);
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    invoke<BetaFeaturesConfig>("get_beta_features")
      .then(cfg => {
        if (!disposed && cfg && typeof cfg.peripheralBattery === "boolean") {
          setBetaFeatures(cfg);
        }
      })
      .catch(() => undefined);

    listen<BetaFeaturesConfig>("pulse://beta-features-changed", event => {
      if (!disposed && event.payload && typeof event.payload.peripheralBattery === "boolean") {
        setBetaFeatures(event.payload);
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<SelfUpdateStatus>("pulse://self-update-status", event => {
      const payload = event.payload;
      if (!payload || typeof payload !== "object") return;
      selfUpdateMutatedRef.current = true;
      setSelfUpdateStatus(payload);
      if (typeof payload.enabled === "boolean") {
        setAutoUpdateEnabled(payload.enabled);
      }
      if (payload.phase === "downloading" && payload.availableVersion) {
        showToast("loading", `Baixando atualização do Pulse (${payload.availableVersion})…`);
      } else if (payload.phase === "installing" && payload.availableVersion) {
        showToast("loading", `Instalando Pulse ${payload.availableVersion} e reiniciando…`);
      }
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen("pulse://close-requested", () => {
      setShowCloseDialog(true);
    })
      .then(cleanup => {
        unlisten = cleanup;
      })
      .catch(() => undefined);

    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const loadDebugAudit = useCallback(async () => {
    if (debugLoadingRef.current) return;
    debugLoadingRef.current = true;
    setDebugLoading(true);
    try {
      const [enabled, entries, info] = await Promise.all([
        invoke<boolean>("get_debug_mode"),
        invoke<DebugEntry[]>("get_debug_log"),
        invoke<DebugAuditInfo>("get_debug_audit_info"),
      ]);
      setDebugEnabled(enabled === true);
      setDebugLog(Array.isArray(entries) ? entries : []);
      if (info && typeof info === "object") setDebugAuditInfo(info);
    } catch {
      setError("Não foi possível ler a trilha de auditoria local.");
    } finally {
      debugLoadingRef.current = false;
      setDebugLoading(false);
    }
  }, []);

  useEffect(() => {
    if (activeArea === "Debug") void loadDebugAudit();
  }, [activeArea, loadDebugAudit]);

  useEffect(() => {
    if (activeArea !== "Debug" || !debugEnabled) return;
    const refreshTimer = window.setInterval(() => {
      void loadDebugAudit();
    }, 2000);
    return () => window.clearInterval(refreshTimer);
  }, [activeArea, debugEnabled, loadDebugAudit]);

  useEffect(() => {
    invoke<boolean>("get_debug_mode")
      .then(enabled => {
        const isEnabled = enabled === true;
        setDebugEnabled(isEnabled);
        if (!isEnabled && activeArea === "Debug") {
          setActiveArea("Visão geral");
        }
      })
      .catch(() => undefined);
  }, [activeArea]);

  useEffect(() => {
    if (activeArea === "Armazenamento") {
      void loadFiles(true);
      void loadCustomFolders();
    }
    if (activeArea === "Desempenho") {
      void loadPerformance();
      void loadDevices();
    }
    if (activeArea === "Inicialização e segurança") {
      void loadStartupItems();
    }
    // Recarrega só na troca de área, não quando as funções de carga são recriadas.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeArea]);

  const loadStartupItems = async () => {
    try {
      const result = await invoke<StartupItem[]>("list_startup_items");
      const items = Array.isArray(result) ? result : [];
      setStartupItems(items);
      setStartupItemsLoaded(true);
      setStartupLoadError("");
      setOverview(previous =>
        previous ? { ...previous, startupItemCount: items.length } : previous,
      );
    } catch (cause) {
      setStartupItems([]);
      setStartupItemsLoaded(false);
      setStartupLoadError(String(cause));
    }
  };

  const handleToggleStartup = (item: StartupItem, nextChecked: boolean) => {
    void invoke<StartupItem>("set_startup_item_enabled", {
      name: item.name,
      origin: item.origin,
      enabled: nextChecked,
    })
      .then(res => {
        setStartupItems(xs =>
          xs.map(x =>
            x.name.toLowerCase() === item.name.toLowerCase() &&
            x.origin.toLowerCase() === item.origin.toLowerCase()
              ? { ...x, enabled: res?.enabled ?? nextChecked }
              : x,
          ),
        );
      })
      .catch(() => {
        setError("Não foi possível alterar este item de inicialização.");
      });
  };

  const refresh = async () => {
    setBusy(true);
    setError("");
    showToast("loading", "Atualizando dados da máquina…");
    try {
      const result = await invoke<RecentFile[]>("refresh_recent_files");
      setFiles(Array.isArray(result) ? result : []);
      await Promise.allSettled([
        collect(),
        loadPerformance(),
        loadStartupItems(),
        loadCustomFolders(),
      ]);
      showToast("success", "Dados atualizados com sucesso", 2500);
    } catch {
      setError("Não foi possível atualizar os dados.");
      showToast("error", "Não foi possível atualizar os dados", 3000);
    } finally {
      setBusy(false);
    }
  };

  const togglePulse = async (enabled: boolean) => {
    setStartupEnabled(enabled);
    try {
      const result = await invoke<StartupRegistration>("set_startup_registration", { enabled });
      setStartupEnabled(result.enabled);
    } catch {
      setStartupEnabled(!enabled);
      setError(`${currentPlatformCopy().osSubject} não permitiu alterar a inicialização do Pulse.`);
    }
  };

  const toggleAutoUpdate = async (enabled: boolean) => {
    selfUpdateMutatedRef.current = true;
    setAutoUpdateEnabled(enabled);
    try {
      const status = await invoke<SelfUpdateStatus>("set_auto_self_update", { enabled });
      if (status && typeof status === "object") {
        setSelfUpdateStatus(status);
        setAutoUpdateEnabled(status.enabled === true);
      }
    } catch {
      setAutoUpdateEnabled(!enabled);
      setError("Não foi possível alterar a preferência de atualização automática.");
    }
  };

  const handleCheckSelfUpdate = async () => {
    if (selfUpdateBusy) return;
    selfUpdateMutatedRef.current = true;
    setSelfUpdateBusy(true);
    try {
      const status = await invoke<SelfUpdateStatus>("check_self_update", { installIfAvailable: true });
      if (status && typeof status === "object") {
        setSelfUpdateStatus(status);
        if (status.phase === "up_to_date") {
          showToast("success", `O Pulse ${status.currentVersion} já está na versão mais recente`, 2500);
        } else if (status.phase === "available" && status.availableVersion) {
          showToast("info", `Nova versão ${status.availableVersion} disponível`, 3000);
        }
      }
    } catch (err) {
      showToast(
        "error",
        typeof err === "string" ? err : "Não foi possível verificar atualizações do Pulse.",
        3500,
      );
    } finally {
      setSelfUpdateBusy(false);
    }
  };

  const toggleDebug = async (enabled: boolean) => {
    setDebugEnabled(enabled);
    if (!enabled && activeArea === "Debug") {
      setActiveArea("Visão geral");
    }
    try {
      await invoke<boolean>("set_debug_mode", { enabled });
      if (enabled && activeArea === "Debug") await loadDebugAudit();
    } catch {
      setDebugEnabled(!enabled);
      setError("Não foi possível alterar o modo Debug.");
    }
  };

  const clearDebugAudit = async () => {
    try {
      await invoke("clear_debug_log");
      setDebugLog([]);
      setDebugAuditInfo(info => info ? { ...info, entryCount: 0 } : info);
      showToast("success", "Histórico desta execução removido", 2200);
    } catch {
      showToast("error", "Não foi possível limpar o histórico", 3000);
    }
  };

  const copyDebugAudit = async () => {
    const report = {
      generatedAt: new Date().toISOString(),
      audit: debugAuditInfo,
      filters: { query: debugQuery || null, outcome: debugOutcome, category: debugCategory },
      entries: filteredDebugLog,
    };
    try {
      await navigator.clipboard.writeText(JSON.stringify(report, null, 2));
      showToast("success", "Relatório JSON copiado", 2200);
    } catch {
      showToast("error", `${currentPlatformCopy().osSubject} não permitiu copiar o relatório`, 3000);
    }
  };

  const exportDebugAudit = () => {
    const report = {
      generatedAt: new Date().toISOString(),
      audit: debugAuditInfo,
      entries: debugLog,
    };
    const blob = new Blob([JSON.stringify(report, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = `pulse-auditoria-${new Date().toISOString().replace(/[:.]/g, "-")}.json`;
    anchor.click();
    URL.revokeObjectURL(url);
  };

  const handleMinimizeToTray = async (remember = false) => {
    setShowCloseDialog(false);
    try {
      await invoke(remember ? "minimize_to_tray_and_remember" : "minimize_to_tray");
    } catch {
      setError("Não foi possível minimizar para o tray icon.");
    }
  };

  const handleExitApp = async () => {
    setShowCloseDialog(false);
    try {
      await invoke("exit_app");
    } catch {
      window.close();
    }
  };

  const handleCancelClose = () => {
    setShowCloseDialog(false);
  };

  const handleTerminateProcess = async () => {
    if (!processToClose) return;
    setTerminatingProcessId(processToClose.id);
    try {
      await invoke("terminate_process", { id: processToClose.id });
      setOverview(previous => previous ? {
        ...previous,
        topProcesses: previous.topProcesses.filter(process => process.id !== processToClose.id),
      } : previous);
      showToast("success", `${processToClose.displayName || processToClose.name} foi fechado`, 2500);
      setProcessToClose(null);
      window.setTimeout(() => void collect(), 500);
    } catch (error) {
      showToast("error", typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu fechar este aplicativo.`, 4000);
    } finally {
      setTerminatingProcessId(null);
    }
  };

  const filteredFiles = useMemo(() => {
    const query = fileQuery.trim().toLocaleLowerCase("pt-BR");
    const list = files.filter(
      file =>
        (!fileCategory || file.category === fileCategory) &&
        (!query || `${file.name} ${file.path}`.toLocaleLowerCase("pt-BR").includes(query)),
    );

    return list.sort((a, b) => {
      switch (fileSort) {
        case "oldest":
          return a.modifiedAtUnixMs - b.modifiedAtUnixMs;
        case "name":
          return a.name.localeCompare(b.name, "pt-BR");
        case "size":
          return b.sizeBytes - a.sizeBytes;
        case "recent":
        default:
          return b.modifiedAtUnixMs - a.modifiedAtUnixMs;
      }
    });
  }, [files, fileCategory, fileQuery, fileSort]);

  const openFile = (file: RecentFile, location = false) =>
    void invoke(location ? "open_recent_file_location" : "open_recent_file", {
      path: file.path,
    }).catch(() => setError("Não foi possível abrir esse item."));

  const processes = useMemo(() => overview?.topProcesses ?? [], [overview]);
  const sortedProcesses = useMemo(
    () => sortProcesses(processes, processSort, processSortDirection),
    [processes, processSort, processSortDirection],
  );
  const handleProcessSort = (column: ProcessSortColumn) => {
    if (column === processSort) {
      setProcessSortDirection(direction => (direction === "desc" ? "asc" : "desc"));
    } else {
      setProcessSort(column);
      setProcessSortDirection("desc");
    }
  };

  // Se esta janela for o painel flutuante do tray icon, renderiza a barra flutuante
  const thermalSensors = useMemo(
    () =>
      Array.isArray(performance?.thermalSensors)
        ? performance.thermalSensors.filter(
            (sensor): sensor is ThermalSensor =>
              !!sensor &&
              typeof sensor.celsius === "number" &&
              Number.isFinite(sensor.celsius) &&
              typeof sensor.label === "string" &&
              sensor.label.length > 0,
          )
        : [],
    [performance?.thermalSensors],
  );
  const cpuSensor = selectCpuSensor(thermalSensors);
  const gpuSensor = selectGpuSensor(thermalSensors);
  const otherSensors = thermalSensors.filter(sensor => sensor !== cpuSensor && sensor !== gpuSensor);

  const unifiedMetrics = useMemo(
    () =>
      buildUnifiedMetrics({
        cpuPercent: overview?.cpuPercent ?? null,
        memoryPercent: memoryPercent ?? null,
        memoryUsedGb: overview?.memoryUsedGb ?? null,
        memoryTotalGb: overview?.memoryTotalGb ?? null,
        diskPercent: diskPercent ?? null,
        diskUsedGb: overview?.diskUsedGb ?? null,
        diskTotalGb: overview?.diskTotalGb ?? null,
        systemDiskLabel: pc.systemDiskUpper,
        gpuPercent: gpuPercent ?? null,
        gpuName: performance?.gpu?.value ?? null,
        downloadBps: downloadHistory.length > 0 ? downloadHistory[downloadHistory.length - 1] : null,
        uploadBps: uploadHistory.length > 0 ? uploadHistory[uploadHistory.length - 1] : null,
        cpuTempCelsius: cpuSensor?.celsius ?? null,
        cpuTempSource: cpuSensor?.source ?? null,
        gpuTempCelsius: gpuSensor?.celsius ?? null,
        gpuTempSource: gpuSensor?.source ?? null,
        extraThermalSensors: thermalSensors,
        hardwareTelemetry,
      }),
    [
      overview,
      memoryPercent,
      diskPercent,
      pc.systemDiskUpper,
      gpuPercent,
      performance?.gpu?.value,
      downloadHistory,
      uploadHistory,
      cpuSensor,
      gpuSensor,
      thermalSensors,
      hardwareTelemetry,
    ],
  );

  const module = moduleCopyFor(activeArea, pc);

  return (
    <CrashBoundary key={activeArea} onRecover={() => setActiveArea("Visão geral")}>
      <main className="app-shell">
        {booting && <div className="boot-overlay"><PulseLoading minimal /><button onClick={() => setBooting(false)}>Continuar para o painel</button></div>}
        <aside className="sidebar">
          <div className="brand">
            <PulseMark />
            <div>
              <h1>Pulse</h1>
              <p>{pc.brandSubtitle}</p>
            </div>
          </div>
          <nav aria-label="Navegação principal">
            <p className="nav-label">MÓDULOS</p>
            <ul>
              {visibleNavigationItems.map(item => (
                <li key={item}>
                  <button
                    aria-current={activeArea === item ? "page" : undefined}
                    className={`nav-item ${activeArea === item ? "active" : ""}`}
                    title={item}
                    onClick={() => setActiveArea(item)}
                  >
                    <ModuleIcon name={item} index={ALL_NAVIGATION_ITEMS.indexOf(item)} />
                    <span className="nav-title">{item}</span>
                  </button>
                </li>
              ))}
            </ul>
          </nav>
          <div className="sidebar-foot">
            <div className="sidebar-actions">
              <button
                type="button"
                className={`about-nav ${activeArea === "Recursos Beta" ? "active" : ""}`}
                aria-current={activeArea === "Recursos Beta" ? "page" : undefined}
                aria-label="Recursos Beta"
                title="Recursos Beta"
                onClick={() => setActiveArea("Recursos Beta")}
              >
                <span aria-hidden="true" className="beta-mark">β</span>
                {(betaFeatures.peripheralBattery ||
                  betaFeatures.customDock ||
                  betaFeatures.pulseRunner ||
                  betaFeatures.pulseAssistant) && (
                  <small className="beta-nav-count">
                    {Number(betaFeatures.peripheralBattery) +
                      Number(betaFeatures.customDock) +
                      Number(betaFeatures.pulseRunner) +
                      Number(betaFeatures.pulseAssistant)}
                  </small>
                )}
              </button>
              <button
                type="button"
                className={`about-nav ${activeArea === "Informações" ? "active" : ""}`}
                aria-current={activeArea === "Informações" ? "page" : undefined}
                aria-label="Sobre o Pulse"
                title="Sobre o Pulse"
                onClick={() => setActiveArea("Informações")}
              >
                <span aria-hidden="true">i</span>
              </button>
              <button
                type="button"
                className="about-nav about-nav-exit"
                aria-label="Sair do Pulse"
                title="Sair do Pulse"
                onClick={() => setShowCloseDialog(true)}
              >
                <span aria-hidden="true">⏻</span>
              </button>
            </div>
            <div className="sidebar-status">
              <span className="connection-state">LOCAL</span>
              <p>
                Sem nuvem
                <br />
                Sem conta
              </p>
            </div>
          </div>
        </aside>

        <section className="content">
          <header className="command-bar">
            <div>
              <span>HOST</span>
              <b>ESTAÇÃO LOCAL</b>
            </div>
            <div>
              <span>COLETA</span>
              <b className={overview ? "state-good" : "state-pending"}>
                {overview ? "ATIVA" : "INICIANDO"}
              </b>
            </div>
            <PrivilegeIndicator />
            <label className="header-toggle">
              <span>{pc.startWithOs}</span>
              <input
                aria-label={pc.startWithOsAria}
                type="checkbox"
                checked={startupEnabled}
                onChange={e => void togglePulse(e.target.checked)}
              />
            </label>
            <label
              className="header-toggle"
              title="Verificar e instalar novas versões do Pulse automaticamente ao iniciar"
            >
              <span>ATUALIZAR AO INICIAR</span>
              <input
                aria-label="Atualizar ao iniciar"
                type="checkbox"
                checked={autoUpdateEnabled}
                onChange={e => void toggleAutoUpdate(e.target.checked)}
              />
            </label>
            <label className="header-toggle">
              <span>DEBUG</span>
              <input
                aria-label="Modo Debug"
                type="checkbox"
                checked={debugEnabled}
                onChange={e => void toggleDebug(e.target.checked)}
              />
            </label>
            <button
              type="button"
              className="theme-toggle-button"
              aria-label={`Alternar para tema ${theme === "light" ? "escuro" : "claro"}`}
              title={`Tema atual: ${theme === "light" ? "Claro (Porcelain)" : "Escuro (Obsidian)"}. Clique para alternar.`}
              onClick={toggleTheme}
            >
              {theme === "light" ? (
                <>CLARO <Sun className="theme-toggle-icon" size={16} aria-hidden="true" /></>
              ) : (
                <>ESCURO <Moon className="theme-toggle-icon" size={16} aria-hidden="true" /></>
              )}
            </button>
            <button
              type="button"
              aria-label="Minimizar para o tray icon"
              className="tray-minimize-button"
              title="Minimizar para a área de notificação da barra de tarefas"
              onClick={() => void handleMinimizeToTray()}
            >
              BANDEJA 🗕
            </button>
            <button className="refresh-button" onClick={() => void refresh()}>
              RELER DADOS <span>↻</span>
            </button>
          </header>

          <div className={`overview-heading${activeArea === "Armazenamento" ? " storage-overview-heading" : ""}`}>
            <div>
              <p className="eyebrow">
                {module.eyebrow} /{" "}
                {activeArea === "Informações"
                  ? "INFO"
                  : activeArea === "Recursos Beta"
                    ? "BETA"
                    : `0${ALL_NAVIGATION_ITEMS.indexOf(activeArea as NavigationItem) + 1}`}
              </p>
              <h2>{module.title}</h2>
            </div>
            <p className="intro">{module.intro}</p>
          </div>

          <div className="workspace">
            {activeArea === "Visão geral" && (
              <section className="dashboard">
                <h3 className="sr-only">Painel de telemetria local</h3>
                <div className="metric-grid">
                  <span className="sr-only">Inicialização e cobertura</span>
                  <button
                    aria-label="Abrir desempenho — CPU"
                    className="metric-card"
                    onClick={() => setActiveArea("Desempenho")}
                  >
                    <div className="metric-card-top">
                      <p>CPU agora</p>
                      <span className="metric-badge-live">AO VIVO</span>
                    </div>
                    <strong>{metric(overview?.cpuPercent, "%")}</strong>
                    <SparklineChart
                      data={cpuHistory}
                      loading={cpuChartLoading}
                      color="var(--neu-accent)"
                      height={32}
                      showGrid
                      ariaLabel="Gráfico de tendência de CPU"
                    />
                  </button>
                  <button
                    className="metric-card"
                    onClick={() => setActiveArea("Desempenho")}
                  >
                    <div className="metric-card-top">
                      <p>Memória RAM</p>
                      <span className="metric-badge-live">AO VIVO</span>
                    </div>
                    <strong>{metric(overview?.memoryUsedGb, " GB")}</strong>
                    <SparklineChart
                      data={ramHistory}
                      loading={ramChartLoading}
                      color="var(--neu-signal-secondary)"
                      height={32}
                      showGrid
                      ariaLabel="Gráfico de tendência de memória RAM"
                    />
                  </button>
                  <button
                    className={`metric-card disk-health-card disk-health-${diskHealth}`}
                    aria-label={`Abrir armazenamento — ${diskHealth === "critical" ? "espaço crítico" : diskHealth === "warning" ? "armazenamento quase cheio" : "capacidade local"}`}
                    onClick={() => setActiveArea("Armazenamento")}
                  >
                    <div className="metric-card-top">
                      <p>{pc.systemDisk}</p>
                      <DiskHealthBadge health={diskHealth} />
                    </div>
                    <strong>{metric(overview?.diskUsedGb, " GB")}</strong>
                    <MiniCapacityBar
                      usedGb={overview?.diskUsedGb}
                      totalGb={overview?.diskTotalGb}
                      percent={diskPercent}
                      color={diskCapacityColor(diskHealth)}
                      ariaLabel="Gráfico de ocupação de disco"
                      loading={overviewLoading}
                    />
                  </button>
                  <button
                    aria-label="Abrir inicialização e segurança"
                    className="metric-card"
                    onClick={() => setActiveArea("Inicialização e segurança")}
                  >
                    <div className="metric-card-top">
                      <p>Inicialização</p>
                      <span className="startup-active-badge">
                        {startupItemsLoaded
                          ? `${startupStats.active} ${startupStats.active === 1 ? "ATIVO" : "ATIVOS"}`
                          : "ATIVOS —"}
                      </span>
                    </div>
                    <strong>{overview?.startupItemCount ?? "—"}</strong>
                    <div className="startup-metric-visual" aria-hidden="true">
                      <div className="startup-dots">
                        {Array.from({ length: Math.min(8, overview?.startupItemCount ?? 0) }).map(
                          (_, i) => (
                            <span key={i} className="startup-dot active" />
                          ),
                        )}
                      </div>
                    </div>
                    <small>{pc.startupDetected}</small>
                  </button>
                </div>

                <div className="detail-grid">
                  <section className="panel process-panel">
                    <div className="panel-title">
                      <h3>Processos com mais RAM</h3>
                      <span className="live-dot">AO VIVO</span>
                    </div>
                    <ProcessList processes={processes} />
                  </section>
                  <FileList
                    files={filteredFiles}
                    busy={busy || filesLoading}
                    fileQuery={fileQuery}
                    fileCategory={fileCategory}
                    fileSort={fileSort}
                    onQueryChange={setFileQuery}
                    onCategoryChange={setFileCategory}
                    onSortChange={setFileSort}
                    onRefresh={() => void refresh()}
                    onOpen={openFile}
                  />
                </div>
              </section>
            )}

            {activeArea === "Atividade" && (
              <section className="module-dashboard">
                <section className="panel tall-panel">
                  <div className="panel-title">
                    <div className="panel-title-copy">
                      <h3>Grupos de aplicativos em execução</h3>
                      <small>
                        Até {TOP_PROCESS_LIMIT} grupos ordenados por {processSortColumnLabel[processSort]} · passe o
                        mouse sobre uma linha para ver a ação dela
                      </small>
                    </div>
                    <span className="live-dot">AO VIVO</span>
                  </div>
                  <ActivityProcessTable
                    processes={sortedProcesses}
                    limit={TOP_PROCESS_LIMIT}
                    memoryTotalGb={overview?.memoryTotalGb}
                    onTerminate={setProcessToClose}
                    terminatingId={terminatingProcessId}
                    sortBy={processSort}
                    sortDirection={processSortDirection}
                    onSortChange={handleProcessSort}
                  />
                </section>
              </section>
            )}

            {activeArea === "Desempenho" && (
              <PerformanceModule
                overview={overview ?? null}
                performance={performance ?? null}
                devices={devices ?? null}
                hardwareTelemetry={hardwareTelemetry}
                unifiedMetrics={unifiedMetrics}
                metricHistories={metricHistories}
                preferences={telemetryPrefs}
                onUpdatePreferences={updateTelemetryPrefs}
                selectedGroup={perfSelectedGroup}
                onSelectGroup={setPerfSelectedGroup}
                cpuHistory={cpuHistory}
                ramHistory={ramHistory}
                gpuHistory={gpuHistory}
                downloadHistory={downloadHistory}
                uploadHistory={uploadHistory}
                cpuChartLoading={cpuChartLoading}
                ramChartLoading={ramChartLoading}
                gpuChartLoading={gpuChartLoading}
                cpuSensor={cpuSensor}
                gpuSensor={gpuSensor}
                otherSensors={otherSensors}
                metricFmt={metric}
                formatByteRate={formatByteRate}
                formatCapacity={formatCapacity}
                diskCapacityColor={diskCapacityColor}
                getDiskCapacityHealth={getDiskCapacityHealth}
                diskHealthTagClass={diskHealthTagClass}
              />
            )}

            {activeArea === "Armazenamento" && (
              <section className="module-dashboard storage-module">
                <nav className="storage-tabs-bar" aria-label="Ferramentas de armazenamento">
                  <button
                    type="button"
                    className={`storage-tab-btn ${storageSubTab === "analyzer" ? "active" : ""}`}
                    onClick={() => setStorageSubTab("analyzer")}
                  >
                    <span>ANÁLISE DE DISCO (TREE SIZE)</span>
                    <span className="storage-tab-badge">NOVO</span>
                  </button>
                  <button
                    type="button"
                    className={`storage-tab-btn ${storageSubTab === "recent" ? "active" : ""}`}
                    onClick={() => setStorageSubTab("recent")}
                  >
                    <span>ARQUIVOS RECENTES</span>
                  </button>
                  <button
                    type="button"
                    className={`storage-tab-btn ${storageSubTab === "cleanup" ? "active" : ""}`}
                    onClick={() => setStorageSubTab("cleanup")}
                  >
                    <span>LIMPEZA DE DISCO</span>
                    <span className="storage-tab-badge">SEGURO</span>
                  </button>
                </nav>

                <div
                  style={{
                    display: storageSubTab === "analyzer" ? "flex" : "none",
                    flexDirection: "column",
                    flex: 1,
                    minHeight: 0,
                    height: "auto",
                    overflow: "hidden",
                  }}
                >
                  <Suspense fallback={<PulseLoading compact />}>
                    <DiskAnalyzer
                      overviewDiskUsedGb={overview?.diskUsedGb}
                      overviewDiskTotalGb={overview?.diskTotalGb}
                    />
                  </Suspense>
                </div>

                <div
                  style={{
                    display: storageSubTab === "recent" ? "flex" : "none",
                    flexDirection: "column",
                    flex: 1,
                    minHeight: 0,
                    height: "auto",
                    overflow: "hidden",
                  }}
                >
                  <ScanFoldersBar
                    customFolders={customFolders}
                    newFolderPath={newFolderPath}
                    loading={folderActionLoading}
                    onNewFolderPathChange={setNewFolderPath}
                    onAddFolder={handleAddCustomFolder}
                    onRemoveFolder={handleRemoveCustomFolder}
                  />
                  <FileList
                    files={filteredFiles}
                    busy={busy || filesLoading}
                    fileQuery={fileQuery}
                    fileCategory={fileCategory}
                    fileSort={fileSort}
                    onQueryChange={setFileQuery}
                    onCategoryChange={setFileCategory}
                    onSortChange={setFileSort}
                    onRefresh={() => void refresh()}
                    onOpen={openFile}
                  />
                </div>

                <div
                  style={{
                    display: storageSubTab === "cleanup" ? "flex" : "none",
                    flexDirection: "column",
                    flex: 1,
                    minHeight: 0,
                    height: "auto",
                    overflow: "hidden",
                  }}
                >
                  <Suspense fallback={<PulseLoading compact />}>
                    <DiskCleanup />
                  </Suspense>
                </div>
              </section>
            )}

            {activeArea === "Desinstalar programas" && (
              <Suspense fallback={<PulseLoading compact />}>
                <UninstallHub />
              </Suspense>
            )}

            {activeArea === "Inicialização e segurança" && (
              <section className="module-dashboard st-hub" aria-label="Inicialização e segurança">
                <div className="dt dt--startup">
                  <div className="dt-toolbar">
                    <div className="dt-toolbar-start">
                      <label className="dt-search">
                        <Search size={15} aria-hidden="true" />
                        <input
                          type="search"
                          placeholder="Filtrar por nome, comando ou origem"
                          value={startupSearch}
                          onChange={e => setStartupSearch(e.target.value)}
                          aria-label="Buscar itens de inicialização"
                        />
                      </label>
                    </div>
                    <dl className="dt-summary" aria-label="Resumo dos itens de inicialização">
                      <div>
                        <dt>Itens</dt>
                        <dd>{startupItemsLoaded ? startupStats.total : "—"}</dd>
                      </div>
                      <div>
                        <dt>Ativados</dt>
                        <dd className="st-summary-active">{startupItemsLoaded ? startupStats.active : "—"}</dd>
                      </div>
                      <div>
                        <dt>Desativados</dt>
                        <dd>{startupItemsLoaded ? startupStats.disabled : "—"}</dd>
                      </div>
                      <div>
                        <dt>Alto impacto</dt>
                        <dd className={startupStats.slowest > 0 ? "st-summary-slow" : undefined}>
                          {startupItemsLoaded ? startupStats.slowest : "—"}
                        </dd>
                      </div>
                    </dl>
                  </div>
                  <p className="dt-note">
                    {pc.startupSources || (
                      <>
                        Registro HKCU/HKLM, pasta Inicializar e pacotes do Windows. Ativar e desativar usa o
                        StartupApproved, o mesmo do Gerenciador de Tarefas; impacto medido pelo log de desempenho de boot.
                      </>
                    )}
                  </p>

                  {startupStats.slowest > 0 && (
                    <div className="startup-alert" role="note">
                      <span className="startup-alert-badge">AVISO DE DESEMPENHO</span>
                      <p>
                        <strong>{startupStats.slowest} {startupStats.slowest === 1 ? "aplicativo de alto impacto detectado" : "aplicativos de alto impacto detectados"}.</strong> Eles demandam mais tempo de CPU e disco na inicialização. Desativar itens desnecessários acelera o boot do {pc.osLabel}.
                      </p>
                    </div>
                  )}

                  <div className="dt-table">
                    <div className="dt-head">
                      {STARTUP_SORT_COLUMNS.map(({ id, label, hint, start }) => {
                        const isActive = startupSort === id;
                        return (
                          <button
                            key={id}
                            type="button"
                            className={`dt-sort${start ? " is-start" : ""}${isActive ? " is-active" : ""}`}
                            aria-label={`Ordenar por ${label.toLowerCase()}`}
                            aria-pressed={isActive}
                            title={isActive ? "Voltar à ordem recomendada (ativos e mais lentos primeiro)" : hint}
                            onClick={() => setStartupSort(isActive ? "recommended" : id)}
                          >
                            {label}
                            {isActive && (
                              <span className="dt-sort-arrow" aria-hidden="true">
                                {id === "name" ? "↑" : "↓"}
                              </span>
                            )}
                          </button>
                        );
                      })}
                      <span className="dt-center" aria-hidden="true">Iniciar</span>
                    </div>

                    {startupLoadError && !startupItemsLoaded ? (
                      <div className="dt-empty" role="alert">
                        <p>Não foi possível ler os itens de inicialização: {startupLoadError}</p>
                        <button type="button" className="dt-empty-reset" onClick={() => void loadStartupItems()}>
                          Tentar de novo
                        </button>
                      </div>
                    ) : !startupItemsLoaded ? (
                      <div className="dt-empty" role="status">
                        <p>{pc.startupReading}</p>
                      </div>
                    ) : filteredStartupItems.length === 0 ? (
                      <div className="dt-empty" role="status">
                        {startupSearch.trim() ? (
                          <>
                            <p>Nenhum item corresponde a “{startupSearch.trim()}”.</p>
                            <button type="button" className="dt-empty-reset" onClick={() => setStartupSearch("")}>
                              Limpar filtro
                            </button>
                          </>
                        ) : (
                          <p>Nenhum item de inicialização encontrado.</p>
                        )}
                      </div>
                    ) : (
                      <ul className="dt-list" role="list">
                        {filteredStartupItems.map(item => {
                          const isHigh =
                            item.impact === "Alto impacto" ||
                            (item.startupTimeMs != null && item.startupTimeMs >= 1000);
                          const isMed =
                            item.impact === "Médio impacto" ||
                            (item.startupTimeMs != null &&
                              item.startupTimeMs >= 300 &&
                              item.startupTimeMs < 1000);
                          const impactClass = isHigh
                            ? "impact-high"
                            : isMed
                              ? "impact-medium"
                              : "impact-low";
                          const durationStr = formatStartupDuration(item.startupTimeMs);

                          return (
                            <li
                              className={`dt-row row-hl st-row${!item.enabled ? " is-disabled" : ""}${isHigh ? " is-high-impact" : ""}`}
                              key={`${item.origin}-${item.name}`}
                            >
                              <div className="dt-identity" title={`${item.name} · ${item.command}`}>
                                <span className="dt-icon" aria-hidden="true">
                                  {item.icon ? (
                                    <img src={item.icon} alt="" loading="lazy" />
                                  ) : (
                                    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth={1.6}>
                                      <rect x="3.75" y="3.75" width="16.5" height="16.5" rx="4.5" />
                                      <path d="M8.25 9.25h7.5M8.25 13h4.75" strokeLinecap="round" />
                                    </svg>
                                  )}
                                </span>
                                <span className="dt-name">
                                  <strong>{item.name}</strong>
                                  <small>
                                    {item.origin} · {item.command}
                                  </small>
                                </span>
                              </div>
                              <span className="st-impact-cell">
                                <span className={`impact-badge ${impactClass}`}>
                                  {item.impact || "Não medido"}
                                  {durationStr ? ` · ${durationStr}` : ""}
                                </span>
                              </span>
                              <span className="st-status-cell">
                                <span className={`status-badge ${item.enabled ? "status-enabled" : "status-disabled"}`}>
                                  {item.enabled ? "Ativado" : "Desativado"}
                                </span>
                              </span>
                              <span className="dt-action">
                                {item.canChange ? (
                                  <span className="startup-toggle-cell">
                                    <input
                                      aria-label={`${item.enabled ? "Desativar" : "Ativar"} ${item.name}`}
                                      type="checkbox"
                                      checked={item.enabled}
                                      onChange={e => handleToggleStartup(item, e.target.checked)}
                                    />
                                  </span>
                                ) : (
                                  <small className="st-readonly" title={item.unavailableReason ?? "Somente leitura"}>
                                    Somente leitura
                                  </small>
                                )}
                              </span>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </div>
                </div>
              </section>
            )}

            {activeArea === "Segurança" && (
              <Suspense fallback={<PulseLoading compact />}>
                <SecurityHub onNavigate={setActiveArea} />
              </Suspense>
            )}

            {activeArea === "Rede e segurança" && (
              <Suspense fallback={<PulseLoading compact />}>
                <NetworkSecurity />
              </Suspense>
            )}

            {activeArea === "Serviços e atualizações" && (
              <Suspense fallback={<PulseLoading compact />}>
                <ServicesHub />
              </Suspense>
            )}

            {activeArea === "Arquivos" && (
              <Suspense fallback={<PulseLoading compact />}>
                <FileExplorer />
              </Suspense>
            )}

            {activeArea === "Cotas de IA" && (
              <Suspense fallback={<PulseLoading compact />}>
                <SubscriptionUsage />
              </Suspense>
            )}

            {activeArea === "Assistente" && (
              <Suspense fallback={<PulseLoading compact />}>
                <AssistantHub betaConfig={betaFeatures} onBetaConfigChange={setBetaFeatures} />
              </Suspense>
            )}

            {activeArea === "Recursos Beta" && (
              <Suspense fallback={<PulseLoading compact />}>
                <BetaHub config={betaFeatures} onConfigChange={setBetaFeatures} />
              </Suspense>
            )}

            {activeArea === "Debug" && (
              <section className="module-dashboard debug-dashboard">
                <section className="panel debug-overview">
                  <div className="debug-overview-heading">
                    <div className="debug-control-copy">
                      <div className={`debug-live-indicator ${debugEnabled ? "is-active" : ""}`}>
                        <span aria-hidden="true" />
                        {debugEnabled ? "AUDITORIA ATIVA" : "AUDITORIA PAUSADA"}
                      </div>
                      <h3>Registro técnico da execução</h3>
                      <p>
                        Operações instrumentadas, duração e resultado — sem inspecionar arquivos ou enviar dados.
                      </p>
                    </div>
                    <label className="debug-switch">
                      <span>{debugEnabled ? "Registrando" : "Pausado"}</span>
                      <input
                        aria-label="Modo Debug"
                        type="checkbox"
                        checked={debugEnabled}
                        onChange={e => void toggleDebug(e.target.checked)}
                      />
                    </label>
                  </div>

                  <div className="debug-summary">
                    <section className="debug-stats" aria-label="Resumo da auditoria">
                      <article className="debug-stat"><span>EVENTOS</span><strong>{debugStats.total}</strong><small>nesta execução</small></article>
                      <article className={`debug-stat ${debugStats.errors ? "has-error" : ""}`}><span>FALHAS</span><strong>{debugStats.errors}</strong><small>resultado técnico</small></article>
                      <article className="debug-stat"><span>TEMPO MÉDIO</span><strong>{debugStats.average != null ? `${debugStats.average} ms` : "—"}</strong><small>operações medidas</small></article>
                      <article className="debug-stat"><span>MAIS LENTA</span><strong>{debugStats.slowest != null ? `${debugStats.slowest} ms` : "—"}</strong><small>nesta execução</small></article>
                    </section>

                    <section className="debug-transparency" aria-label="Escopo e privacidade da auditoria">
                      <div><span>VERSÃO / PLATAFORMA</span><strong>{debugAuditInfo ? `${debugAuditInfo.applicationVersion} · ${debugAuditInfo.platform}` : "Consultando…"}</strong></div>
                      <div><span>RETENÇÃO</span><strong>{debugAuditInfo ? `${debugAuditInfo.entryCount} de ${debugAuditInfo.retentionLimit} eventos` : "Consultando…"}</strong></div>
                      <div><span>PERSISTÊNCIA REAL</span><strong>{debugAuditInfo?.persistence ?? "Somente a execução atual"}</strong></div>
                      {debugAuditInfo?.enabled && debugAuditInfo.logDirectory && (
                        <div><span>PASTA DOS LOGS</span><strong className="debug-log-directory">{debugAuditInfo.logDirectory}</strong></div>
                      )}
                      <div><span>RESIDÊNCIA DOS DADOS</span><strong>{debugAuditInfo?.dataResidency ?? "Local neste computador"}</strong></div>
                    </section>
                  </div>
                </section>

                <section className="panel debug-events-panel">
                  <div className="debug-toolbar">
                    <div>
                      <p className="eyebrow">TRILHA DE EVENTOS</p>
                      <h3>
                        {filteredDebugLog.length} {filteredDebugLog.length === 1 ? "evento visível" : "eventos visíveis"}
                        {groupedDebugLog.length < filteredDebugLog.length && <small className="debug-group-summary"> · {groupedDebugLog.length} grupos</small>}
                      </h3>
                    </div>
                    <div className="debug-actions">
                      <button type="button" onClick={() => void loadDebugAudit()} disabled={debugLoading}>{debugLoading ? "LENDO…" : "ATUALIZAR"}</button>
                      <button type="button" onClick={() => void copyDebugAudit()} disabled={!debugLog.length}>COPIAR JSON</button>
                      <button type="button" onClick={exportDebugAudit} disabled={!debugLog.length}>EXPORTAR</button>
                      <button type="button" className="danger" onClick={() => void clearDebugAudit()} disabled={!debugLog.length}>LIMPAR</button>
                    </div>
                  </div>
                  <div className="debug-filters">
                    <input aria-label="Buscar na auditoria" value={debugQuery} onChange={e => setDebugQuery(e.target.value)} placeholder="Buscar operação, mensagem ou origem…" />
                    <select aria-label="Filtrar resultado" value={debugOutcome} onChange={e => setDebugOutcome(e.target.value as "all" | "ok" | "error")}>
                      <option value="all">Todos os resultados</option>
                      <option value="ok">Somente concluídos</option>
                      <option value="error">Somente falhas</option>
                    </select>
                    <select aria-label="Filtrar categoria" value={debugCategory} onChange={e => setDebugCategory(e.target.value)}>
                      <option value="all">Todas as categorias</option>
                      {debugCategories.map(category => <option key={category} value={category}>{debugCategoryLabel(category)}</option>)}
                    </select>
                  </div>
                  <div className="debug-event-list" aria-live="polite">
                    {groupedDebugLog.length ? groupedDebugLog.map((group, index) => {
                      const entry = group.entries[0];
                      const oldestEntry = group.entries[group.entries.length - 1];
                      const grouped = group.entries.length > 1;
                      const totalDuration = group.entries.reduce(
                        (total, occurrence) => total + (Number.isFinite(occurrence.durationMs) ? occurrence.durationMs : 0),
                        0,
                      );
                      const isError = group.outcome === "error";
                      return (
                        <article
                          className={`debug-event${grouped ? " is-grouped" : ""}${isError ? " is-error" : ""}`}
                          key={`${group.key}-${entry.sequence ?? index}`}
                          aria-label={`${debugOperationLabel(group.operation)}${grouped ? `, ${group.entries.length} ocorrências agrupadas` : ""}`}
                        >
                          <div className="debug-event-marker" aria-hidden="true" />
                          <div className="debug-event-main">
                            <div className="debug-event-heading">
                              <span className={`debug-outcome ${isError ? "is-error" : ""}`}>{isError ? "FALHA" : "OK"}</span>
                              <strong>{debugOperationLabel(group.operation)}</strong>
                              <code>{group.operation}</code>
                              {grouped && <span className="debug-group-count">{group.entries.length} ocorrências</span>}
                            </div>
                            <p>{entry.message}</p>
                            {(entry.stage || entry.detail || entry.context) && (
                              <dl className="debug-event-diagnostic">
                                {entry.stage && <><dt>ETAPA</dt><dd><code>{entry.stage}</code></dd></>}
                                {entry.detail && <><dt>DETALHE</dt><dd>{entry.detail}</dd></>}
                                {entry.context && <><dt>CONTEXTO</dt><dd><code>{entry.context}</code></dd></>}
                              </dl>
                            )}
                            <div className="debug-event-meta">
                              {grouped ? (
                                <>
                                  <span>Última: {new Date(entry.timestampUnixMs).toLocaleString("pt-BR")}</span>
                                  <span>Primeira: {new Date(oldestEntry.timestampUnixMs).toLocaleString("pt-BR")}</span>
                                </>
                              ) : <span>{new Date(entry.timestampUnixMs).toLocaleString("pt-BR")}</span>}
                              <span>{debugCategoryLabel(group.category)}</span>
                              <span>{group.source ?? "rust-backend"}</span>
                              {!grouped && entry.sequence != null && <span>#{entry.sequence}</span>}
                            </div>
                            {grouped && (
                              <div className="debug-group-grid" aria-label="Ocorrências do grupo">
                                {group.entries.map((occurrence, occurrenceIndex) => (
                                  <div className="debug-group-item" key={`${occurrence.sequence ?? occurrenceIndex}-${occurrence.timestampUnixMs}`}>
                                    <div className="debug-group-item-meta">
                                      <span>{occurrence.sequence != null ? `#${occurrence.sequence}` : `#${occurrenceIndex + 1}`}</span>
                                      <time dateTime={new Date(occurrence.timestampUnixMs).toISOString()}>{new Date(occurrence.timestampUnixMs).toLocaleTimeString("pt-BR")}</time>
                                      <strong>{occurrence.durationMs} ms</strong>
                                    </div>
                                    <p>{occurrence.message}</p>
                                  </div>
                                ))}
                              </div>
                            )}
                          </div>
                          <strong className="debug-duration">{grouped ? `${totalDuration} ms total` : `${entry.durationMs} ms`}</strong>
                        </article>
                      );
                    }) : (
                      <div className="debug-empty">
                        <strong>{debugLog.length ? "Nenhum evento corresponde aos filtros." : "Nenhum evento registrado nesta execução."}</strong>
                        <span>{debugEnabled ? "Use o Pulse normalmente e atualize esta trilha para ver as operações instrumentadas." : "Ative a auditoria para registrar as próximas operações."}</span>
                      </div>
                    )}
                  </div>
                </section>
              </section>
            )}

            {activeArea === "Informações" && (
              <section className="module-dashboard info-page" aria-labelledby="about-pulse-title">
                <article className="panel info-card">
                  <div className="info-identity">
                    <PulseMark />
                    <div>
                      <p className="eyebrow">{pc.aboutEyebrow}</p>
                      <h3 id="about-pulse-title">Clareza local sobre o seu sistema.</h3>
                    </div>
                  </div>
                  <p className="info-summary">
                    {pc.aboutTagline}
                    {" "}sem enviar telemetria para a nuvem.
                  </p>
                  <dl className="info-details">
                    <div>
                      <dt>Versão</dt>
                      <dd>
                        <span>
                          {selfUpdateStatus?.currentVersion ?? debugAuditInfo?.applicationVersion ?? "1.5.0"}
                          {selfUpdateStatus?.message ? ` · ${selfUpdateStatus.message}` : ""}
                          {selfUpdateStatus?.error ? ` · ${selfUpdateStatus.error}` : ""}
                        </span>{" "}
                        <button
                          type="button"
                          onClick={() => void handleCheckSelfUpdate()}
                          disabled={
                            selfUpdateBusy ||
                            selfUpdateStatus?.phase === "checking" ||
                            selfUpdateStatus?.phase === "downloading" ||
                            selfUpdateStatus?.phase === "verifying" ||
                            selfUpdateStatus?.phase === "installing"
                          }
                        >
                          {selfUpdateBusy || selfUpdateStatus?.phase === "checking"
                            ? "Verificando…"
                            : selfUpdateStatus?.phase === "downloading" ||
                                selfUpdateStatus?.phase === "verifying" ||
                                selfUpdateStatus?.phase === "installing"
                              ? "Atualizando…"
                              : "Verificar atualização"}
                          <span aria-hidden="true">↻</span>
                        </button>
                      </dd>
                    </div>
                    <div>
                      <dt>Autor</dt>
                      <dd>Lucas Lagrimante</dd>
                    </div>
                    <div>
                      <dt>Site</dt>
                      <dd>
                        <button type="button" onClick={() => void openUrl("https://lagrimante.com.br/")}>
                          lagrimante.com.br
                          <span aria-hidden="true">↗</span>
                        </button>
                      </dd>
                    </div>
                    <div>
                      <dt>Contato</dt>
                      <dd>
                        <button type="button" onClick={() => void openUrl("mailto:llagrimante@gmail.com")}>
                          llagrimante@gmail.com
                          <span aria-hidden="true">↗</span>
                        </button>
                      </dd>
                    </div>
                  </dl>
                  <p className="info-local-note"><span aria-hidden="true">●</span> Privacidade por arquitetura · processamento local</p>
                </article>
              </section>
            )}

            {error && (
              <p className="collection-error" role="status">
                {error}
              </p>
            )}
          </div>
          <PulseMemoryTicker />
        </section>

        {showCloseDialog && (
          <div
            className="modal-backdrop"
            role="dialog"
            aria-modal="true"
            aria-labelledby="dialog-title"
          >
            <div className="modal-card">
              <p className="eyebrow">FINALIZAR OU MINIMIZAR</p>
              <h3 id="dialog-title">Você quer fechar mesmo ou quer ir para o tray icon?</h3>
              <p className="modal-desc">
                Ao ir para o tray icon, o Pulse continuará em execução na bandeja do sistema
                (no canto direito da barra de tarefas, junto aos ícones de internet e volume).
              </p>
              <div className="modal-actions">
                <button
                  className="button-primary"
                  onClick={() => void handleMinimizeToTray(true)}
                  autoFocus
                >
                  IR PARA O TRAY ICON
                </button>
                <button
                  className="button-danger"
                  onClick={() => void handleExitApp()}
                >
                  FECHAR MESMO
                </button>
                <button
                  className="button-secondary"
                  onClick={handleCancelClose}
                >
                  CANCELAR
                </button>
              </div>
            </div>
          </div>
        )}

        {processToClose && (
          <div className="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="process-dialog-title">
            <div className="modal-card process-modal-card">
              <p className="eyebrow">ENCERRAR APLICATIVO</p>
              <h3 id="process-dialog-title">Fechar {processToClose.displayName || processToClose.name}?</h3>
              <p className="modal-desc">
                {isWslHostProcess(processToClose)
                  ? "O Pulse desligará o WSL, encerrando todas as distribuições e processos Linux em execução. Trabalho não salvo pode ser perdido."
                  : `${pc.osSubject} encerrará todos os ${processToClose.processCount ?? 1} processos deste grupo${(processToClose.processCount ?? 1) === 1 ? ` (PID ${processToClose.id})` : " ao mesmo tempo"}. Se necessário, o Pulse usará o encerramento forçado; trabalho não salvo pode ser perdido.`}
              </p>
              <div className="modal-actions">
                <button className="button-danger" onClick={() => void handleTerminateProcess()} disabled={terminatingProcessId != null} autoFocus>
                  {terminatingProcessId != null ? "FECHANDO…" : isWslHostProcess(processToClose) ? "DESLIGAR WSL" : "FECHAR APLICATIVO"}
                </button>
                <button className="button-secondary" onClick={() => setProcessToClose(null)} disabled={terminatingProcessId != null}>
                  CANCELAR
                </button>
              </div>
            </div>
          </div>
        )}

        {betaFeatures.pulseAssistant && (
          <Suspense fallback={null}>
            <AssistantFab />
          </Suspense>
        )}

        <ToastNotification toast={toast} onDismiss={() => setToast(null)} />
      </main>
    </CrashBoundary>
  );
}

function readInitialWindowLabel(): string {
  try {
    const label = (
      window as unknown as {
        __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } };
      }
    ).__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
    if (typeof label === "string" && label.length > 0) {
      return label;
    }
  } catch {
    // Ambiente de teste ou preview web sem runtime Tauri.
  }
  return "main";
}

/**
 * Roteador mínimo por janela: impede que `tray-flyout`, `launcher`, `files` e
 * `assistant-overlay` aloquem estados, históricos de gráficos e efeitos do
 * painel principal (`MainApp`) dentro do próprio processo WebView2.
 */
function App() {
  const [theme, toggleTheme] = useNeumorphicTheme();
  const isWindowForeground = useWindowForeground();
  const [windowLabel, setWindowLabel] = useState<string>(() => {
    const initial = readInitialWindowLabel();
    document.documentElement.dataset.window = initial;
    return initial;
  });

  const handleOpenMain = useCallback(() => {
    void Promise.resolve(invoke("show_main_window")).catch(() => undefined);
  }, []);

  useEffect(() => {
    invoke<string>("get_current_window_label")
      .then(label => {
        const resolved = label || "main";
        document.documentElement.dataset.window = resolved;
        setWindowLabel(prev => (prev === resolved ? prev : resolved));
      })
      .catch(() => {
        document.documentElement.dataset.window = "main";
        setWindowLabel(prev => (prev === "main" ? prev : "main"));
      });
  }, []);

  if (windowLabel === "tray-flyout") {
    return <TrayFlyout isForeground={isWindowForeground} onOpenMain={handleOpenMain} />;
  }

  if (windowLabel === "assistant-overlay") {
    return (
      <CrashBoundary onRecover={() => void invoke("assistant_overlay_dismiss").catch(() => undefined)}>
        <Suspense fallback={null}>
          <AssistantOverlay />
        </Suspense>
      </CrashBoundary>
    );
  }

  if (windowLabel === "launcher") {
    return (
      <CrashBoundary onRecover={() => void invoke("launcher_hide").catch(() => undefined)}>
        <Suspense fallback={<PulseLoading />}>
          <LauncherWindow />
        </Suspense>
      </CrashBoundary>
    );
  }

  if (windowLabel === "files") {
    return (
      <CrashBoundary onRecover={() => void invoke("show_main_window").catch(() => undefined)}>
        <main className="standalone-files-shell" aria-label="Pulse Arquivos">
          <header className="standalone-files-bar">
            <div className="standalone-files-brand">
              <PulseMark />
              <strong>Pulse Arquivos</strong>
              <span className="standalone-files-tag">EXPLORADOR NATIVO</span>
            </div>
            <div className="standalone-files-actions">
              <button
                type="button"
                className="standalone-files-btn"
                onClick={() => void invoke("show_main_window").catch(() => undefined)}
              >
                Abrir Pulse
              </button>
              <button
                type="button"
                className="flyout-theme-toggle"
                aria-label={`Alternar para tema ${theme === "light" ? "escuro" : "claro"}`}
                onClick={toggleTheme}
              >
                {theme === "light" ? (
                  <Sun className="theme-toggle-icon" size={18} aria-hidden="true" />
                ) : (
                  <Moon className="theme-toggle-icon" size={18} aria-hidden="true" />
                )}
              </button>
            </div>
          </header>
          <div className="standalone-files-body">
            <Suspense fallback={<PulseLoading />}>
              <FileExplorer />
            </Suspense>
          </div>
        </main>
      </CrashBoundary>
    );
  }

  return (
    <MainApp
      theme={theme}
      toggleTheme={toggleTheme}
      isWindowForeground={isWindowForeground}
    />
  );
}

export default App;
