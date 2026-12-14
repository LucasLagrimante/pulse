/** Tipos e utilitários puros compartilhados pelo shell e pelas views do Pulse.
 *  Vivem fora de App.tsx para que componentes extraídos (flyout, views) possam
 *  usá-los sem import circular com o módulo de entrada.
 */
import type { PlatformCopy } from "./platform";
import type { ResourceProcess } from "./ResourceProcessPanel";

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

export const INITIAL_BOOT_MINIMUM_MS = 1200;
export const INITIAL_CHART_SKELETON_MS = INITIAL_BOOT_MINIMUM_MS + 850;
export const INITIAL_CHART_SAMPLE_DELAY_MS = 3600;
export const MIN_CHART_HISTORY_SAMPLES = 2;
export const TELEMETRY_POLL_INTERVAL_MS = 5000;
/** Falhas consecutivas do overview antes de o flyout declarar a telemetria
 *  indisponível: 3 ciclos de 5 s = 15 s, tempo suficiente para uma leitura lenta
 *  não piscar erro e curto o bastante para não deixar "CONECTANDO" perpétuo. */
export const OVERVIEW_FAILURE_THRESHOLD = 3;
// Térmica fora do caminho crítico de abertura: o flyout pinta CPU/RAM/disco
// primeiro e as temperaturas entram em streaming ~1,2 s depois, a cada 15 s.
// Cada leitura gera subprocessos (nvidia-smi + 1 PowerShell), por isso nunca
// no mesmo instante do overview.
export const THERMAL_INITIAL_DELAY_MS = 1200;
export const THERMAL_POLL_INTERVAL_MS = 15000;
// Mixer recolhido por padrão; quando aberto, atualiza a lista de apps a
// cada 5 s (leitura COM rápida, sem subprocessos) e pausa durante ajustes.
export const MIXER_POLL_INTERVAL_MS = 5000;
export const MIXER_VOLUME_DEBOUNCE_MS = 250;
export const TOP_PROCESS_LIMIT = 25;
/** Linhas de processo exibidas no flyout do tray; o comando recebe o recorte
 *  para não transferir ícones de processos que a janela nem renderiza. */
export const FLYOUT_PROCESS_LIMIT = 5;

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

export function processSortValue(process: TopProcess, column: ProcessSortColumn): number | null {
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

export function isWslHostProcess(process: TopProcess) {
  return process.name.replace(/\.exe$/i, "").toLowerCase() === "vmmemwsl";
}

export function resourceProcessToTopProcess(process: ResourceProcess): TopProcess {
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

export type ModuleCopy = { title: string; intro: string };

export const copy: Record<string, ModuleCopy> = {
  "Visão geral": {
    title: "Estado da máquina.",
    intro: "Telemetria local para acompanhar recursos, processos, arquivos e inicialização.",
  },
  Atividade: {
    title: "Processos em execução",
    intro: "Leitura local dos grupos de aplicativos com memória, CPU e GPU agregadas neste momento.",
  },
  Desempenho: {
    title: "Recursos em uso",
    intro: "CPU, memória e capacidades de hardware sem dados estimados.",
  },
  Armazenamento: {
    title: "Capacidade local",
    intro: "Analise a ocupação, revise arquivos recentes e recupere espaço com uma limpeza local e controlada.",
  },
  Arquivos: {
    title: "Explorador de arquivos local",
    intro: "Navegação nativa em Rust com abas, pré-visualização, busca rápida e exclusão segura para a Lixeira.",
  },
  "Desinstalar programas": {
    title: "Remoção com rastreamento de resíduos",
    intro: "Desinstalador padrão do fabricante, com varredura conservadora do registro e das pastas que sobraram.",
  },
  "Inicialização e segurança": {
    title: "Controle local",
    intro: "Inventário do boot do Windows e alterações somente onde suportadas.",
  },
  "Serviços e atualizações": {
    title: "Serviços ativos e aplicativos desatualizados",
    intro: "Serviços do Windows lidos direto do gerenciador do sistema e atualizações pendentes pela fonte oficial do Windows.",
  },
  "Segurança": {
    title: "Auditoria determinística de acesso remoto",
    intro: "Verifica configuração e porta real do RDP, sessões do sistema, conexões TCP e agentes em execução — diferenciando WSLg de acesso externo.",
  },
  "Rede e segurança": {
    title: "O que sai desta máquina e como ela está postada",
    intro: "Conexões por processo, portas em escuta e os sinais verificáveis de segurança — sem rotular programas como malware.",
  },
  "Cotas de IA": {
    title: "Assinatura — limites disponíveis",
    intro: "Cotas registradas localmente pelas ferramentas de IA, sem expor credenciais.",
  },
  Assistente: {
    title: "Assistente de voz sem roubar o foco",
    intro: "Voz e índice do vault rodam localmente; o raciocínio usa o OpenRouter com a sua chave, o seu modelo e as suas regras de privacidade.",
  },
  Debug: {
    title: "Rastro técnico do Pulse.",
    intro: "Operações, duração, origem e falhas expostas em uma trilha local e verificável.",
  },
  "Recursos Beta": {
    title: "Laboratório de módulos experimentais.",
    intro: "Ative ou desative recursos em evolução — todos desligados por padrão e sem custo enquanto inativos.",
  },
  Informações: {
    title: "Sobre o Pulse.",
    intro: "Identidade, autoria e canais oficiais deste aplicativo local para Windows.",
  },
};

/** Ajusta as introduções que citam o SO; no Windows devolve o texto original. */
export function moduleCopyFor(area: string, pc: PlatformCopy): ModuleCopy {
  const base = copy[area] || copy["Visão geral"];
  if (area === "Inicialização e segurança") return { ...base, intro: pc.startupIntro };
  if (area === "Serviços e atualizações") return { ...base, intro: pc.servicesIntro };
  if (area === "Informações") return { ...base, intro: pc.aboutIntro };
  if (area === "Desinstalar programas") return { ...base, intro: pc.uninstallIntro };
  if (area === "Segurança") return { ...base, intro: pc.securityIntro };
  if (area === "Arquivos") return { ...base, title: pc.filesTitle };
  return base;
}

export const metric = (v: number | undefined | null, suffix = ""): string => {
  if (v === undefined || v === null || typeof v !== "number" || Number.isNaN(v)) {
    return "—";
  }
  return `${v.toLocaleString("pt-BR", { maximumFractionDigits: 1 })}${suffix}`;
};

/** Sensor de CPU, preferindo o pacote (ex.: "CPU Package" do LHM/OHM). */
export const selectCpuSensor = (sensors: ThermalSensor[]): ThermalSensor | undefined => {
  const cpu = sensors.filter(sensor => /cpu/i.test(sensor.label));
  return cpu.find(sensor => /package/i.test(sensor.label)) ?? cpu[0];
};

/** Sensor da GPU: nvidia-smi ou rótulos de GPU dos monitores de hardware. */
export const selectGpuSensor = (sensors: ThermalSensor[]): ThermalSensor | undefined =>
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

export function diskHealthTagClass(label: string | null | undefined): string {
  if (label === "Saudável") return "healthy";
  if (label === "Atenção") return "warning";
  if (label === "Falha reportada") return "critical";
  return "unknown";
}

export const debugCategoryLabel = (category?: string) => ({
  telemetry: "Telemetria",
  storage: "Armazenamento",
  interface: "Interface",
  system_action: "Ação no sistema",
  assistant: "Assistente",
  application: "Aplicativo",
}[category ?? "application"] ?? category ?? "Aplicativo");

export const debugOperationLabel = (operation: string) => ({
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

/**
 * Plural real para contagens na UI: `1 sessão listada` / `3 sessões listadas`.
 * `(s)` é placeholder de debug, não copy — toda contagem visível passa por aqui.
 */
export function quantia(n: number, one: string, many: string, zero?: string): string {
  if (n === 0 && zero) return zero;
  return `${n} ${n === 1 ? one : many}`;
}

/**
 * Módulos que dependem de privilégio administrativo e a área correspondente em
 * `get_privilege_status` (`Limpeza`, `Desinstalar`, `Serviços`). O aviso de
 * modo padrão só aparece quando o backend reporta limitação real para a área —
 * em modo administrador a lista vem vazia e nada é exibido.
 */
const ADMIN_AREAS_BY_MODULE: Record<string, readonly string[]> = {
  "Desinstalar programas": ["Desinstalar"],
  "Armazenamento": ["Limpeza"],
  "Serviços e atualizações": ["Serviços"],
};

export function adminAreasForModule(module: string): readonly string[] {
  return ADMIN_AREAS_BY_MODULE[module] ?? [];
}
