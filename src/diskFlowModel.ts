import type { AutoCleanupStatus } from "./AutoCleanupPanel";
import type { CleanupCategory, GuidedInsight } from "./DiskCleanup";
import type { DiskItemNode, DriveInfo } from "./diskScanStore";

export type FlowSourceId = "apps" | "games" | "media" | "dev" | "system";
export type FlowTargetId = "auto" | "safe" | "review" | "keep";
export type FlowTone = "success" | "info" | "warning" | "muted";

export type FlowSourceNode = {
  id: FlowSourceId;
  label: string;
  bytes: number;
  directories: DiskItemNode[];
  categories: CleanupCategory[];
  insights: GuidedInsight[];
};

export type FlowTargetNode = {
  id: FlowTargetId;
  label: string;
  subtitle: string;
  tone: FlowTone;
  bytes: number;
  categories: CleanupCategory[];
  insights: GuidedInsight[];
  directories: DiskItemNode[];
};

export type FlowLink = {
  sourceId: FlowSourceId;
  targetId: FlowTargetId;
  bytes: number;
};

export type DiskFlowGraph = {
  sources: FlowSourceNode[];
  targets: FlowTargetNode[];
  links: FlowLink[];
  totalAccountedBytes: number;
  reclaimableBytes: number;
  hasDiskScan: boolean;
};

const SOURCE_META: { id: FlowSourceId; label: string }[] = [
  { id: "apps", label: "Apps e dados" },
  { id: "media", label: "Documentos e mídia" },
  { id: "games", label: "Jogos e GPU" },
  { id: "dev", label: "Desenvolvimento e IA" },
  { id: "system", label: "Sistema operacional" },
];

const TARGET_META: { id: FlowTargetId; label: string; subtitle: string; tone: FlowTone }[] = [
  {
    id: "auto",
    label: "Automático e otimizável",
    subtitle: "Elegível para limpeza automática em segundo plano",
    tone: "success",
  },
  {
    id: "safe",
    label: "Removível com segurança",
    subtitle: "Caches recriados automaticamente sob demanda",
    tone: "info",
  },
  {
    id: "review",
    label: "Revisar e seus arquivos",
    subtitle: "Itens pessoais, downloads, lixeira e ajustes guiados",
    tone: "warning",
  },
  {
    id: "keep",
    label: "A preservar",
    subtitle: "Sistema operacional, aplicativos e dados essenciais",
    tone: "muted",
  },
];

/** Formata bytes no padrão pt-BR com proteção contra null/NaN. */
export function formatFlowBytes(bytes: number | null | undefined): string {
  if (bytes == null || typeof bytes !== "number" || !Number.isFinite(bytes)) {
    return "Indisponível";
  }
  if (bytes <= 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1).replace(".", ",")} MB`;
  if (bytes < 1024 ** 4) return `${(bytes / 1024 ** 3).toFixed(1).replace(".", ",")} GB`;
  return `${(bytes / 1024 ** 4).toFixed(2).replace(".", ",")} TB`;
}

/** Formata o tempo decorrido desde a última varredura em português natural. */
export function formatRelativeScanTime(timestampMs: number | null | undefined, nowMs = Date.now()): string {
  if (timestampMs == null || !Number.isFinite(timestampMs) || timestampMs <= 0) {
    return "Aguardando varredura";
  }
  const diffSec = Math.max(0, Math.floor((nowMs - timestampMs) / 1000));
  if (diffSec < 60) return "Última varredura agora";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `Última varredura há ${diffMin} min`;
  const diffHours = Math.floor(diffMin / 60);
  if (diffHours < 24) return `Última varredura há ${diffHours} ${diffHours === 1 ? "hora" : "horas"}`;
  const diffDays = Math.floor(diffHours / 24);
  return `Última varredura há ${diffDays} ${diffDays === 1 ? "dia" : "dias"}`;
}

export function classifyCleanupSource(categoryId: string): FlowSourceId {
  switch (categoryId) {
    case "shader-cache":
    case "nvidia-shader-cache":
    case "nvidia-installers":
      return "games";
    case "dev-package-caches":
      return "dev";
    case "browser-cache":
    case "internet-cache":
      return "apps";
    case "recycle-bin":
      return "media";
    default:
      return "system";
  }
}

export function classifyCleanupTarget(
  category: CleanupCategory,
  autoCleanup?: AutoCleanupStatus,
): FlowTargetId {
  if (autoCleanup) {
    const autoSet = new Set(autoCleanup.categoryIds);
    if (autoCleanup.enabled && autoSet.has(category.id)) {
      return "auto";
    }
    if (
      !autoCleanup.enabled &&
      autoCleanup.availableCategories.some(item => item.id === category.id && item.recommended)
    ) {
      return "auto";
    }
  } else if (
    category.recommended &&
    (category.id === "user-temp" ||
      category.id === "windows-temp" ||
      category.id === "delivery-optimization" ||
      category.id === "internet-cache")
  ) {
    return "auto";
  }

  return category.recommended ? "safe" : "review";
}

function classifyInsightSource(insight: GuidedInsight): FlowSourceId {
  const haystack = `${insight.id} ${insight.title} ${insight.path ?? ""}`.toLowerCase();
  if (/wsl|docker|vhdx|cargo|npm|node|ollama|cuda/.test(haystack)) return "dev";
  if (/steam|epic|game|shader|nvidia|amd/.test(haystack)) return "games";
  return "system";
}

const CONTAINER_DIR_RE = /^(users|home|program files|program files \(x86\)|arquivos de programas)$/i;
const GAMES_RE =
  /(steam|epic games|riot games|xboxgames|gog galaxy|origin|ea games|ubisoft|battle\.net|games|jogos|blizzard|rockstar|nvidia|amd)/i;
const DEV_RE =
  /(^|[/\\])(projects|projetos|repos|src|github|gitlab|dev|workspace|code|docker|wsl|anaconda|miniconda|venv|\.venv|node_modules|\.cargo|\.rustup|\.npm|\.pnpm|\.yarn|\.gradle|\.m2|\.ollama|\.claude|\.codex|\.gemini|\.cursor|\.vscode|lm-studio|huggingface)($|[/\\])/i;
const MEDIA_RE =
  /(^|[/\\])(documents|documentos|downloads|pictures|imagens|photos|fotos|videos|vídeos|music|música|musica|desktop|área de trabalho|onedrive|dropbox|google drive|icloud)($|[/\\])/i;
const REVIEWABLE_USER_DIR_RE =
  /(^|[/\\])(downloads|videos|vídeos|desktop|área de trabalho|captures|capturas|recordings|gravações|screenshots)($|[/\\])/i;
const SYSTEM_RE =
  /(^|[/\\])(windows|system32|winsxs|programdata|recovery|boot|efi|perflogs|msocache|\$recycle\.bin|system volume information|hiberfil\.sys|pagefile\.sys|swapfile\.sys|var|usr|lib|lib64|etc|sbin|bin|boot|proc|sys|snap|system|library)($|[/\\])/i;
const APPS_RE =
  /(^|[/\\])(program files|program files \(x86\)|arquivos de programas|appdata|applications|opt|flatpak|scoop|chocolatey)($|[/\\])/i;

function matchesPathOrName(regex: RegExp, node: DiskItemNode): boolean {
  return regex.test(node.path) || regex.test(node.name);
}

function classifyNodeSource(node: DiskItemNode): FlowSourceId {
  if (matchesPathOrName(GAMES_RE, node)) return "games";
  if (matchesPathOrName(DEV_RE, node)) return "dev";
  if (matchesPathOrName(MEDIA_RE, node)) return "media";
  if (matchesPathOrName(APPS_RE, node)) return "apps";
  if (matchesPathOrName(SYSTEM_RE, node)) return "system";
  return node.isDir ? "apps" : "media";
}

function classifyNodeTarget(node: DiskItemNode, source: FlowSourceId): FlowTargetId {
  if (matchesPathOrName(REVIEWABLE_USER_DIR_RE, node)) return "review";
  if (source === "media" && !node.isDir && node.sizeBytes >= 100 * 1024 ** 2) return "review";
  return "keep";
}

/**
 * Expande contêineres rasos (`Users`, `Program Files`, `/home`, pasta do usuário)
 * para classificar subpastas reais (Downloads, Steam, projects, AppData, etc.)
 * sem distorcer a soma total de bytes.
 */
function flattenClassifiedNodes(root: DiskItemNode): DiskItemNode[] {
  const result: DiskItemNode[] = [];

  const expandContainer = (node: DiskItemNode, depth: number) => {
    const isTopContainer = depth <= 1 && CONTAINER_DIR_RE.test(node.name);
    const isUserHomeDir = depth === 2 && /[/\\](users|home)[/\\][^/\\]+$/i.test(node.path);

    if ((isTopContainer || isUserHomeDir) && node.children.length > 0) {
      let childrenSum = 0;
      for (const child of node.children) {
        childrenSum += Math.max(0, child.sizeBytes);
        expandContainer(child, depth + 1);
      }
      const remainder = Math.max(0, node.sizeBytes - childrenSum);
      if (remainder > 0) {
        result.push({
          ...node,
          id: `${node.id}::remainder`,
          sizeBytes: remainder,
          children: [],
        });
      }
      return;
    }

    result.push(node);
  };

  if (root.children.length === 0) {
    result.push(root);
    return result;
  }

  let childrenSum = 0;
  for (const child of root.children) {
    childrenSum += Math.max(0, child.sizeBytes);
    expandContainer(child, 1);
  }
  const rootRemainder = Math.max(0, root.sizeBytes - childrenSum);
  if (rootRemainder > 0) {
    result.push({
      ...root,
      id: `${root.id}::root-remainder`,
      name: `${root.name} (arquivos na raiz)`,
      sizeBytes: rootRemainder,
      children: [],
    });
  }

  return result;
}

/**
 * Constrói o grafo Sankey real a partir dos dados já produzidos pelo backend:
 * árvore do `DiskAnalyzer`, categorias do `DiskCleanup`, status da limpeza
 * automática e insights guiados. Sem dados sintéticos.
 */
export function buildDiskFlowGraph(params: {
  scanResult: DiskItemNode | null;
  categories: CleanupCategory[];
  insights: GuidedInsight[];
  autoCleanup?: AutoCleanupStatus;
}): DiskFlowGraph {
  const { scanResult, categories, insights, autoCleanup } = params;

  const sourceMap = new Map<FlowSourceId, FlowSourceNode>(
    SOURCE_META.map(meta => [
      meta.id,
      { id: meta.id, label: meta.label, bytes: 0, directories: [], categories: [], insights: [] },
    ]),
  );

  const targetMap = new Map<FlowTargetId, FlowTargetNode>(
    TARGET_META.map(meta => [
      meta.id,
      {
        id: meta.id,
        label: meta.label,
        subtitle: meta.subtitle,
        tone: meta.tone,
        bytes: 0,
        categories: [],
        insights: [],
        directories: [],
      },
    ]),
  );

  const linkMatrix = new Map<string, number>();
  const addLink = (sourceId: FlowSourceId, targetId: FlowTargetId, bytes: number) => {
    if (!Number.isFinite(bytes) || bytes <= 0) return;
    const key = `${sourceId}->${targetId}`;
    linkMatrix.set(key, (linkMatrix.get(key) ?? 0) + bytes);
  };

  // 1. Categorias reais de limpeza (auto / safe / review)
  const cleanupBytesBySource = new Map<FlowSourceId, number>();
  let reclaimableBytes = 0;

  for (const category of categories) {
    const bytes = Number.isFinite(category.availableBytes) && category.availableBytes > 0 ? category.availableBytes : 0;
    const sourceId = classifyCleanupSource(category.id);
    const targetId = classifyCleanupTarget(category, autoCleanup);

    sourceMap.get(sourceId)!.categories.push(category);
    targetMap.get(targetId)!.categories.push(category);

    if (bytes > 0) {
      cleanupBytesBySource.set(sourceId, (cleanupBytesBySource.get(sourceId) ?? 0) + bytes);
      addLink(sourceId, targetId, bytes);
      reclaimableBytes += bytes;
    }
  }

  // 2. Insights guiados com tamanho conhecido
  for (const insight of insights) {
    const sourceId = classifyInsightSource(insight);
    const bytes = insight.sizeBytes != null && Number.isFinite(insight.sizeBytes) && insight.sizeBytes > 0
      ? insight.sizeBytes
      : 0;
    sourceMap.get(sourceId)!.insights.push(insight);
    targetMap.get("review")!.insights.push(insight);
    if (bytes > 0) {
      cleanupBytesBySource.set(sourceId, (cleanupBytesBySource.get(sourceId) ?? 0) + bytes);
      addLink(sourceId, "review", bytes);
    }
  }

  // 3. Árvore real do disco (quando já existe varredura ou cache)
  const hasDiskScan = Boolean(scanResult && scanResult.sizeBytes > 0);
  if (scanResult && scanResult.sizeBytes > 0) {
    const classified = flattenClassifiedNodes(scanResult);
    const scanKeepBySource = new Map<FlowSourceId, number>();
    const scanReviewBySource = new Map<FlowSourceId, number>();

    for (const node of classified) {
      if (!Number.isFinite(node.sizeBytes) || node.sizeBytes <= 0) continue;
      const sourceId = classifyNodeSource(node);
      const targetId = classifyNodeTarget(node, sourceId);

      sourceMap.get(sourceId)!.directories.push(node);
      targetMap.get(targetId)!.directories.push(node);

      if (targetId === "review") {
        scanReviewBySource.set(sourceId, (scanReviewBySource.get(sourceId) ?? 0) + node.sizeBytes);
      } else {
        scanKeepBySource.set(sourceId, (scanKeepBySource.get(sourceId) ?? 0) + node.sizeBytes);
      }
    }

    // Evita dupla contagem: os caches já contados na limpeza são descontados
    // do montante "keep" (e, se exceder, do "review") da mesma origem.
    for (const meta of SOURCE_META) {
      const cleanupAlreadyAccounted = cleanupBytesBySource.get(meta.id) ?? 0;
      const rawKeep = scanKeepBySource.get(meta.id) ?? 0;
      const rawReview = scanReviewBySource.get(meta.id) ?? 0;

      const deductedFromKeep = Math.min(rawKeep, cleanupAlreadyAccounted);
      const remainingDeduction = cleanupAlreadyAccounted - deductedFromKeep;
      const netKeep = Math.max(0, rawKeep - deductedFromKeep);
      const netReview = Math.max(0, rawReview - remainingDeduction);

      if (netReview > 0) addLink(meta.id, "review", netReview);
      if (netKeep > 0) addLink(meta.id, "keep", netKeep);
    }
  }

  // 4. Consolida totais a partir dos links reais
  const links: FlowLink[] = [];
  let totalAccountedBytes = 0;

  for (const [key, bytes] of linkMatrix.entries()) {
    const [sourceId, targetId] = key.split("->") as [FlowSourceId, FlowTargetId];
    links.push({ sourceId, targetId, bytes });
    sourceMap.get(sourceId)!.bytes += bytes;
    targetMap.get(targetId)!.bytes += bytes;
    totalAccountedBytes += bytes;
  }

  // Ordena diretórios internos por tamanho decrescente para o drill-down
  for (const source of sourceMap.values()) {
    source.directories.sort((a, b) => b.sizeBytes - a.sizeBytes);
    source.categories.sort((a, b) => b.availableBytes - a.availableBytes);
  }
  for (const target of targetMap.values()) {
    target.directories.sort((a, b) => b.sizeBytes - a.sizeBytes);
    target.categories.sort((a, b) => b.availableBytes - a.availableBytes);
  }

  return {
    sources: SOURCE_META.map(meta => sourceMap.get(meta.id)!),
    targets: TARGET_META.map(meta => targetMap.get(meta.id)!),
    links,
    totalAccountedBytes,
    reclaimableBytes,
    hasDiskScan,
  };
}

/** Resume capacidade usada/total da unidade selecionada (ou fallback do overview). */
export function resolveDriveUsage(params: {
  drives: DriveInfo[];
  selectedPath: string;
  overviewDiskUsedGb?: number | null;
  overviewDiskTotalGb?: number | null;
}): { usedBytes: number | null; totalBytes: number | null; label: string } {
  const { drives, selectedPath, overviewDiskUsedGb, overviewDiskTotalGb } = params;
  const normalize = (value: string) => value.replace(/[\\/]+$/, "").toLowerCase();
  const drive = drives.find(item => normalize(item.path) === normalize(selectedPath)) ?? drives[0];

  if (
    drive &&
    drive.totalBytes != null &&
    drive.freeBytes != null &&
    Number.isFinite(drive.totalBytes) &&
    Number.isFinite(drive.freeBytes) &&
    drive.totalBytes > 0
  ) {
    return {
      usedBytes: Math.max(0, drive.totalBytes - drive.freeBytes),
      totalBytes: drive.totalBytes,
      label: drive.label || drive.path,
    };
  }

  if (
    overviewDiskUsedGb != null &&
    overviewDiskTotalGb != null &&
    Number.isFinite(overviewDiskUsedGb) &&
    Number.isFinite(overviewDiskTotalGb) &&
    overviewDiskTotalGb > 0
  ) {
    return {
      usedBytes: overviewDiskUsedGb * 1024 ** 3,
      totalBytes: overviewDiskTotalGb * 1024 ** 3,
      label: drive?.label || selectedPath,
    };
  }

  return {
    usedBytes: null,
    totalBytes: null,
    label: drive?.label || selectedPath,
  };
}
