import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { ensureUninstallScan, loadInstalledApps, measureAppFully, useUninstallScan } from "./uninstallScan";
import {
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  RefreshCw,
  Search,
  ShieldAlert,
  Trash2,
  Undo2,
} from "lucide-react";

import "./DataTable.css";
import "./UninstallHub.css";
import { quantia } from "./appShared";
import { usePlatformCopy } from "./platform";
import { StatePanel } from "./ui/StatePanel";
import { DialogA11y } from "./ui/dialogA11y";

export type InstalledApp = {
  id: string;
  hive: string;
  view: string;
  registryPath: string;
  displayName: string;
  publisher?: string | null;
  version?: string | null;
  installDate?: string | null;
  installLocation?: string | null;
  estimatedSizeKb?: number | null;
  uninstallString?: string | null;
  isMsi: boolean;
  icon?: string | null;
};

export type InstalledAppsSnapshot = {
  apps: InstalledApp[];
  totalCount: number;
  partialReason?: string | null;
  scannedRoots: number;
  collectedAtUnixMs: number;
};

export type RegistryKeyRef = {
  id: string;
  hive: string;
  view: string;
  path: string;
  reason: string;
  confidence: string;
  exists: boolean;
};

export type FolderNode = {
  id: string;
  name: string;
  kind: "folder" | "file";
  path: string;
  sizeBytes?: number | null;
  childCount?: number | null;
  children?: FolderNode[] | null;
  blockedReason?: string | null;
  truncated?: string | null;
};

export type UninstallTargets = {
  appId: string;
  displayName: string;
  publisher?: string | null;
  version?: string | null;
  uninstallString?: string | null;
  installLocation?: string | null;
  isMsi: boolean;
  registryKeys: RegistryKeyRef[];
  folders: FolderNode[];
  skippedReason?: string | null;
};

export type UninstallCapabilities = {
  elevated: boolean;
  restorePointSupported: boolean;
  restorePointUnavailableReason?: string | null;
  verificationAvailable: boolean;
};

export type UninstallLaunchPreview = {
  method: string;
  methodLabel: string;
  program?: string | null;
  args: string[];
  detail?: string | null;
};

export type UninstallSession = {
  token: string;
  targets: UninstallTargets;
  launch: UninstallLaunchPreview;
  elevated: boolean;
  restorePointSupported: boolean;
  restorePointUnavailableReason?: string | null;
  startedAtUnixMs: number;
};

export type RestorePointOutcome = {
  created: boolean;
  verified: boolean;
  sequenceNumber: number;
  description: string;
  unavailableReason?: string | null;
};

export type UninstallerOutcome = {
  started: boolean;
  exitCode?: number | null;
  timedOut: boolean;
  entryRemoved: boolean;
  detectionNote?: string | null;
  messages: string[];
  restorePoint?: RestorePointOutcome | null;
  targets: UninstallTargets;
  finishedAtUnixMs: number;
};

export type CleanupItemResult = {
  id: string;
  path: string;
  removed: boolean;
  freedBytes?: number | null;
  message: string;
};

export type CleanupReport = {
  registrySelected: number;
  registryRemoved: number;
  folderSelected: number;
  folderRemoved: number;
  freedBytes: number;
  items: CleanupItemResult[];
  finishedAtUnixMs: number;
};

/** Pegada medida pelo backend na pasta de instalação (`measure_installed_app_sizes`). */
export type AppFootprint = {
  appId: string;
  measuredBytes?: number | null;
  /** `false` = orçamento/prazo esgotado: `measuredBytes` é um mínimo. */
  complete: boolean;
  fileCount: number;
  installLocation?: string | null;
  /** `deduced` = pasta inferida pelo Pulse (o instalador não informou). */
  locationSource?: "declared" | "deduced" | null;
  /** Pastas de dados com o nome exato do app (AppData/ProgramData), à parte. */
  dataBytes?: number | null;
  dataComplete?: boolean;
  dataFolders?: string[];
  /** Veio da medição completa pedida pelo usuário. */
  fullScan?: boolean;
  unavailableReason?: string | null;
};

export type AppSortColumn = "name" | "installed" | "size";
export type AppSortDirection = "asc" | "desc";

/** Tamanho que a tela usa: medido no disco > estimativa do instalador. */
export type EffectiveSize = {
  bytes: number;
  source: "measured" | "partial" | "registry";
};

type ModalPhase = "idle" | "running" | "after";
type ModalTab = "overview" | "registry" | "files" | "result";

const UNAVAILABLE = "Indisponível";

const SORT_COLUMNS: { id: AppSortColumn; label: string; name: string; hint: string; start?: boolean }[] = [
  { id: "name", label: "Programa", name: "nome", hint: "", start: true },
  { id: "installed", label: "Instalado em", name: "data de instalação", hint: "Data gravada pelo instalador (InstallDate)." },
  {
    id: "size",
    label: "Tamanho",
    name: "tamanho",
    hint: "Programa + dados (AppData/ProgramData) medidos pelo Pulse; sem pasta, usa a estimativa do instalador. Sem tamanho vai para o fim.",
  },
];

function sizeTitle(item: InstalledApp, size: EffectiveSize | null, footprint?: AppFootprint): string {
  const registry =
    typeof item.estimatedSizeKb === "number" && item.estimatedSizeKb > 0
      ? `O instalador declarou ${formatEstimatedSize(item.estimatedSizeKb)}.`
      : "O instalador não declarou tamanho.";
  const data = dataSize(footprint);
  const dataText = data
    ? ` Dados${data.partial ? " (mínimo)" : ""}: ${formatBytes(data.bytes)} em ${(footprint?.dataFolders ?? []).join("; ")}.`
    : "";
  if (!size) return `${footprint?.unavailableReason ?? "Pasta de instalação não informada"}. ${registry}${dataText}`;
  const where = footprint?.installLocation ? ` em ${footprint.installLocation}` : "";
  const files = footprint?.fileCount ? ` (${footprint.fileCount.toLocaleString("pt-BR")} arquivos)` : "";
  const deduced =
    footprint?.locationSource === "deduced" ? " Pasta deduzida pelo Pulse: o instalador não a informou." : "";
  if (size.source === "measured") return `Medido pelo Pulse${where}${files}.${deduced} ${registry}${dataText}`;
  if (size.source === "partial")
    return `Pasta grande demais para a medição rápida${where}: o valor é um mínimo. Use "medir completo".${deduced} ${registry}${dataText}`;
  return `Estimativa do instalador (EstimatedSize), não medida no disco. ${footprint?.unavailableReason ?? ""}${dataText}`.trim();
}

/** Selo exibido ao lado do tamanho. */
export function sizeBadge(size: EffectiveSize, footprint?: AppFootprint): { label: string; tone: string } {
  if (size.source === "partial") return { label: "parcial", tone: "partial" };
  if (size.source === "registry") return { label: "estimado", tone: "registry" };
  return footprint?.locationSource === "deduced"
    ? { label: "deduzido", tone: "deduced" }
    : { label: "medido", tone: "measured" };
}

/** Pastas de dados medidas à parte; `null` quando nenhuma foi encontrada. */
export function dataSize(footprint?: AppFootprint): { bytes: number; partial: boolean } | null {
  const bytes = footprint?.dataBytes;
  if (typeof bytes !== "number" || !Number.isFinite(bytes) || bytes < 0) return null;
  return { bytes, partial: footprint?.dataComplete === false };
}

/** Espaço total que o app ocupa: programa (medido ou estimado) + dados. */
export function totalFootprint(app: InstalledApp, footprint?: AppFootprint): number | null {
  const program = effectiveSize(app, footprint)?.bytes ?? null;
  const data = dataSize(footprint)?.bytes ?? null;
  if (program == null && data == null) return null;
  return (program ?? 0) + (data ?? 0);
}

/** Algo ficou limitado pelo orçamento rápido e vale oferecer a medição completa. */
export function canMeasureFully(footprint?: AppFootprint): boolean {
  if (!footprint || footprint.fullScan) return false;
  const programPartial = typeof footprint.measuredBytes === "number" && !footprint.complete;
  return programPartial || dataSize(footprint)?.partial === true;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || typeof bytes !== "number" || !Number.isFinite(bytes) || bytes < 0) {
    return UNAVAILABLE;
  }
  if (bytes === 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1).replace(".", ",")} MB`;
  return `${(bytes / 1024 ** 3).toFixed(2).replace(".", ",")} GB`;
}

export function formatEstimatedSize(kilobytes: number | null | undefined): string {
  if (kilobytes == null || typeof kilobytes !== "number" || !Number.isFinite(kilobytes) || kilobytes <= 0) {
    return `Tamanho ${UNAVAILABLE.toLowerCase()}`;
  }
  return formatBytes(kilobytes * 1024);
}

export function monogram(app: InstalledApp): string {
  const words = app.displayName.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return `${words[0][0]}${words[1][0]}`.toUpperCase();
}

export function matchesQuery(app: InstalledApp, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return (
    app.displayName.toLowerCase().includes(needle) ||
    (app.publisher ?? "").toLowerCase().includes(needle)
  );
}

export function filterApps(apps: InstalledApp[], query: string): InstalledApp[] {
  return apps.filter(app => matchesQuery(app, query));
}

/** `InstallDate` do registro vem como `AAAAMMDD`; qualquer outra coisa é desconhecida. */
export function parseInstallDate(raw: string | null | undefined): Date | null {
  const match = /^(\d{4})(\d{2})(\d{2})$/.exec((raw ?? "").trim());
  if (!match) return null;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = new Date(year, month - 1, day);
  const valid =
    year >= 1990 && date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day;
  return valid ? date : null;
}

export function formatInstallDate(raw: string | null | undefined): string {
  const date = parseInstallDate(raw);
  return date ? date.toLocaleDateString("pt-BR") : "—";
}

export function effectiveSize(app: InstalledApp, footprint?: AppFootprint): EffectiveSize | null {
  const measured = footprint?.measuredBytes;
  const estimated =
    typeof app.estimatedSizeKb === "number" && Number.isFinite(app.estimatedSizeKb) && app.estimatedSizeKb > 0
      ? app.estimatedSizeKb * 1024
      : null;
  if (typeof measured === "number" && Number.isFinite(measured) && measured >= 0) {
    if (footprint?.complete) return { bytes: measured, source: "measured" };
    // Medição parcial é um mínimo: se o registro declara mais, o maior dos dois é o mais próximo do real.
    return { bytes: Math.max(measured, estimated ?? 0), source: "partial" };
  }
  return estimated != null ? { bytes: estimated, source: "registry" } : null;
}

const byName = (left: InstalledApp, right: InstalledApp) =>
  left.displayName.localeCompare(right.displayName, "pt-BR", { sensitivity: "base" });

/**
 * Ordena sem fingir dado: itens sem tamanho/data vão sempre para o fim,
 * independentemente da direção; empates caem na ordem alfabética.
 */
export function sortApps(
  apps: InstalledApp[],
  column: AppSortColumn = "name",
  direction: AppSortDirection = "asc",
  footprints: Map<string, AppFootprint> = new Map(),
): InstalledApp[] {
  if (column === "name") {
    const sorted = [...apps].sort(byName);
    return direction === "asc" ? sorted : sorted.reverse();
  }
  const keyOf = (app: InstalledApp): number | null =>
    column === "size"
      ? totalFootprint(app, footprints.get(app.id))
      : parseInstallDate(app.installDate)?.getTime() ?? null;
  const sign = direction === "asc" ? 1 : -1;
  return [...apps].sort((left, right) => {
    const a = keyOf(left);
    const b = keyOf(right);
    if (a == null && b == null) return byName(left, right);
    if (a == null) return 1;
    if (b == null) return -1;
    return a === b ? byName(left, right) : (a - b) * sign;
  });
}

export function existingRegistryKeys(keys: RegistryKeyRef[]): RegistryKeyRef[] {
  return keys.filter(key => key.exists);
}

/** Todas as pastas e descendentes de um nó — a remoção é recursiva, então a
 *  seleção precisa acompanhar a árvore inteira. */
export function descendantsOf(node: FolderNode): string[] {
  return [node.path, ...(node.children ?? []).flatMap(descendantsOf)];
}

export function toggleNode(selected: Set<string>, node: FolderNode): Set<string> {
  const next = new Set(selected);
  const ids = descendantsOf(node);
  const remove = ids.some(id => next.has(id));
  for (const id of ids) {
    if (remove) next.delete(id);
    else next.add(id);
  }
  return next;
}

/** `true`, `false` ou `null` (parcial) — o tri-state do checkbox de pasta. */
export function nodeCheckState(node: FolderNode, selected: Set<string>): boolean | null {
  const ids = descendantsOf(node);
  const hits = ids.filter(id => selected.has(id)).length;
  if (hits === 0) return false;
  if (hits === ids.length) return true;
  return null;
}

/**
 * Soma sem duplicar: quando um nó está marcado, toda a subárvore abaixo dele já
 * está incluída — descer de novo contaria o mesmo arquivo duas vezes.
 */
export function selectedFoldersSize(folders: FolderNode[], selected: Set<string>): number {
  const sumBelow = (node: FolderNode): number => {
    if (selected.has(node.path)) return node.sizeBytes ?? 0;
    if (node.kind === "file") return 0;
    return (node.children ?? []).reduce((total, child) => total + sumBelow(child), 0);
  };
  return folders.reduce((total, root) => total + sumBelow(root), 0);
}

export function collectAllFolderPaths(folders: FolderNode[]): string[] {
  return folders.flatMap(descendantsOf);
}

export function canCleanRegistry(keys: RegistryKeyRef[], selected: Set<string>): boolean {
  return existingRegistryKeys(keys).some(key => selected.has(key.id));
}

/**
 * Liga `Esc`/foco/`Tab` ao modal de desinstalação sem reescrever o JSX dele: o
 * hook age no momento em que monta, e o modal só existe quando há sessão, então
 * `DialogA11y` é montado dentro do diálogo e recebe a `ref` do root.
 */

export function UninstallHub() {
  const pc = usePlatformCopy();
  // Inventário e medição vivem fora do componente: seguem ao trocar de módulo e vêm do cache na reabertura.
  const { snapshot, loadState, error, measureError, footprints, measuring, fullMeasuringId, cachedAt, settledCount } =
    useUninstallScan();
  // Erro local (abrir sessão) é separado do erro da varredura, que pertence ao store.
  const [actionError, setActionError] = useState("");
  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState<AppSortColumn>("size");
  const [sortDirection, setSortDirection] = useState<AppSortDirection>("desc");

  const [capabilities, setCapabilities] = useState<UninstallCapabilities>();
  const [app, setApp] = useState<InstalledApp>();
  const [session, setSession] = useState<UninstallSession>();
  const [tab, setTab] = useState<ModalTab>("overview");
  const [phase, setPhase] = useState<ModalPhase>("idle");
  const [restoreRequested, setRestoreRequested] = useState(true);
  const [runningMessages, setRunningMessages] = useState<string[]>([]);
  const [outcome, setOutcome] = useState<UninstallerOutcome>();
  const [selectedRegistry, setSelectedRegistry] = useState<Set<string>>(new Set());
  const [selectedFolders, setSelectedFolders] = useState<Set<string>>(new Set());
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<CleanupReport>();
  const [stageError, setStageError] = useState("");

  // Refs do modal de desinstalação: o hook de acessibilidade precisa do root e,
  // por padrão, do foco inicial — aqui sempre a saída não destrutiva (Cancelar).
  const uninstallDialogRef = useRef<HTMLDivElement | null>(null);
  const uninstallCancelRef = useRef<HTMLButtonElement | null>(null);

  const loadApps = loadInstalledApps;

  useEffect(() => {
    ensureUninstallScan();
    invoke<UninstallCapabilities>("get_uninstall_capabilities")
      .then(setCapabilities)
      .catch(() => setCapabilities(undefined));
  }, []);

  const apps = useMemo(
    () => sortApps(filterApps(snapshot?.apps ?? [], query), sortBy, sortDirection, footprints),
    [snapshot, query, sortBy, sortDirection, footprints],
  );

  const sizes = useMemo(() => {
    const map = new Map<string, EffectiveSize | null>();
    for (const item of apps) map.set(item.id, effectiveSize(item, footprints.get(item.id)));
    return map;
  }, [apps, footprints]);
  const totals = useMemo(() => {
    const map = new Map<string, number | null>();
    for (const item of apps) map.set(item.id, totalFootprint(item, footprints.get(item.id)));
    return map;
  }, [apps, footprints]);
  const knownTotals = [...totals.values()].filter((value): value is number => value != null);
  const largestSize = Math.max(0, ...knownTotals);
  const totalKnownBytes = knownTotals.reduce((sum, value) => sum + value, 0);
  const measuredCount = [...sizes.values()].filter(size => size != null && size.source !== "registry").length;

  // Medição sem teto de um único app, pedida pelo usuário; uma por vez no backend.
  const measureFully = (target: InstalledApp) => void measureAppFully(target.id);

  const handleSort = (column: AppSortColumn) => {
    if (column === sortBy) {
      setSortDirection(current => (current === "asc" ? "desc" : "asc"));
      return;
    }
    setSortBy(column);
    // Nome começa em A→Z; tamanho e data começam pelo maior/mais recente.
    setSortDirection(column === "name" ? "asc" : "desc");
  };

  const registryCandidates = useMemo(
    () => existingRegistryKeys(session?.targets.registryKeys ?? []),
    [session],
  );
  const folderCandidates = useMemo(() => session?.targets.folders ?? [], [session]);
  const selectedFolderBytes = useMemo(
    () => selectedFoldersSize(folderCandidates, selectedFolders),
    [folderCandidates, selectedFolders],
  );
  const canRestore = capabilities?.restorePointSupported === true;
  const restoreBlockedReason = capabilities?.restorePointUnavailableReason ?? null;

  const closeModal = useCallback(async () => {
    if (session) {
      try {
        await invoke("cancel_uninstall_session", { sessionToken: session.token });
      } catch {
        // Cancelar sessão é best-effort: ela expira sozinha em 30 minutos.
      }
    }
    setApp(undefined);
    setSession(undefined);
    setOutcome(undefined);
    setReport(undefined);
    setTab("overview");
    setPhase("idle");
    setStageError("");
    setSelectedRegistry(new Set());
    setSelectedFolders(new Set());
    setExpanded(new Set());
    setRunningMessages([]);
    setRestoreRequested(true);
  }, [session]);

  const openApp = async (target: InstalledApp) => {
    setStageError("");
    setActionError("");
    setSession(undefined);
    setOutcome(undefined);
    setReport(undefined);
    setTab("overview");
    setPhase("idle");
    try {
      const next = await invoke<UninstallSession>("start_uninstall_session", { appId: target.id });
      setSession(next);
      setApp(target);
    } catch (cause) {
      setActionError(String(cause));
    }
  };

  const runUninstaller = async () => {
    if (!session) return;
    setPhase("running");
    setTab("overview");
    setStageError("");
    setRunningMessages(["Abrindo o desinstalador do fabricante…"]);
    try {
      const result = await invoke<UninstallerOutcome>("run_app_uninstaller", {
        sessionToken: session.token,
        createRestorePoint: canRestore && restoreRequested,
      });
      setOutcome(result);
      setSession(current => (current ? { ...current, targets: result.targets } : current));
      setRunningMessages(result.messages);
      setPhase("after");
      const hasResidue = result.targets.registryKeys.length > 0 || result.targets.folders.length > 0;
      setTab(hasResidue ? "registry" : "result");
    } catch (cause) {
      setRunningMessages([]);
      setPhase("after");
      setStageError(String(cause));
    }
  };

  const cleanRegistry = async () => {
    if (!session) return;
    setCleaning(true);
    setStageError("");
    try {
      const next = await invoke<CleanupReport>("cleanup_uninstall_residue", {
        sessionToken: session.token,
        registryIds: [...selectedRegistry],
        folderPaths: [],
      });
      setReport(next);
      setSelectedRegistry(new Set());
    } catch (cause) {
      setStageError(String(cause));
    } finally {
      setCleaning(false);
    }
  };

  const cleanFolders = async () => {
    if (!session) return;
    setCleaning(true);
    setStageError("");
    try {
      const roots = new Set(folderCandidates.map(folder => folder.path));
      // Só a raiz selecionada é enviada: o backend remove a subárvore inteira e
      // receber cada descendente duplicaria a operação.
      const paths = [...selectedFolders].filter(path => roots.has(path));
      const next = await invoke<CleanupReport>("cleanup_uninstall_residue", {
        sessionToken: session.token,
        registryIds: [],
        folderPaths: paths,
      });
      setReport(next);
      setSelectedFolders(new Set());
      setTab("result");
      void loadApps(true);
    } catch (cause) {
      setStageError(String(cause));
    } finally {
      setCleaning(false);
    }
  };

  const busy = phase === "running" || cleaning;
  const launch = session?.launch;
  const launchReady = launch != null && launch.method !== "unknown";
  const removedTotal = (report?.registryRemoved ?? 0) + (report?.folderRemoved ?? 0);
  const statusTone =
    phase === "running" ? "running" : phase === "idle" ? "idle" : stageError ? "warn" : outcome?.entryRemoved ? "ok" : "warn";
  const statusLabel =
    phase === "running"
      ? "Desinstalando"
      : phase === "idle"
        ? "Pronto"
        : stageError
          ? "Atenção"
          : outcome?.entryRemoved
            ? "Concluído"
            : "Verificar";
  const tabs: { id: ModalTab; label: string; count?: number }[] = [
    { id: "overview", label: "Resumo" },
    { id: "registry", label: pc.uninstallRegistryStage, count: registryCandidates.length },
    { id: "files", label: "Arquivos", count: folderCandidates.length },
    { id: "result", label: "Resultado", count: report ? removedTotal : undefined },
  ];

  const renderTree = (node: FolderNode, depth: number) => {
    const state = nodeCheckState(node, selectedFolders);
    const isFolder = node.kind === "folder";
    const isOpen = expanded.has(node.path);
    const children = node.children ?? [];
    const blocked = node.blockedReason;
    return (
      <li key={node.path} className="un-tree-item">
        <div className="un-tree-row" style={{ paddingLeft: `${depth * 16 + 8}px` }}>
          {isFolder && children.length > 0 ? (
            <button
              type="button"
              className="un-tree-toggle"
              aria-label={isOpen ? `Recolher ${node.name}` : `Expandir ${node.name}`}
              aria-expanded={isOpen}
              onClick={() =>
                setExpanded(current => {
                  const next = new Set(current);
                  if (next.has(node.path)) next.delete(node.path);
                  else next.add(node.path);
                  return next;
                })
              }
            >
              {isOpen ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
            </button>
          ) : (
            <span className="un-tree-toggle" aria-hidden="true" />
          )}
          {isFolder ? <FolderOpen size={15} aria-hidden="true" className="un-tree-icon" /> : <Folder size={15} aria-hidden="true" className="un-tree-icon" />}
          <label className="un-tree-label">
            <input
              type="checkbox"
              checked={state === true}
              disabled={!isFolder || Boolean(blocked)}
              onChange={() => setSelectedFolders(current => toggleNode(current, node))}
            />
            <span className="un-tree-name">{node.name}</span>
          </label>
          <span className="un-tree-size">{isFolder ? `${node.childCount ?? 0} itens` : formatBytes(node.sizeBytes)}</span>
        </div>
        {blocked && <p className="un-tree-blocked">{blocked}</p>}
        {node.truncated && <p className="un-tree-truncated">{node.truncated}</p>}
        {isOpen && children.length > 0 && (
          <ul className="un-tree-children">
            {children.map(child => renderTree(child, depth + 1))}
          </ul>
        )}
      </li>
    );
  };

  return (
    <section className="un-hub" aria-label="Desinstalar programas">
      <div className="dt dt--uninstall">
        <div className="dt-toolbar">
          <div className="dt-toolbar-start">
            <label className="dt-search">
              <Search size={15} aria-hidden="true" />
              <input
                type="search"
                placeholder="Filtrar por nome ou fabricante"
                aria-label="Filtrar programas"
                value={query}
                onChange={event => setQuery(event.target.value)}
              />
            </label>
            <button
              type="button"
              className="un-btn un-refresh"
              onClick={() => void loadApps(true)}
              disabled={loadState === "loading"}
            >
              <RefreshCw size={13} aria-hidden="true" />
              {loadState === "loading" ? "CARREGANDO…" : "ATUALIZAR"}
            </button>
          </div>
          <dl className="dt-summary" aria-label="Resumo dos programas exibidos">
            <div>
              <dt>Programas</dt>
              <dd>
                {apps.length}
                {snapshot && apps.length !== snapshot.totalCount ? ` / ${snapshot.totalCount}` : ""}
              </dd>
            </div>
            <div>
              <dt>Espaço somado</dt>
              <dd title={`Programa + dados dos ${knownTotals.length} itens com tamanho conhecido`}>
                {knownTotals.length ? formatBytes(totalKnownBytes) : "—"}
              </dd>
            </div>
            {(measuring || measuredCount > 0) && (
              <div>
                <dt>Medidos no disco</dt>
                <dd title="Programa + dados (AppData/ProgramData) medidos pelo Pulse; sem pasta, vale a estimativa do instalador. As linhas mostram a origem do número.">
                  {measuring ? `${measuredCount}…` : `${measuredCount} de ${apps.length}`}
                </dd>
              </div>
            )}
          </dl>
        </div>
        {snapshot?.partialReason && (
          <p className="dt-note">Leitura parcial: {snapshot.partialReason}</p>
        )}
        {cachedAt != null && (
          <p className="dt-note un-cache-note" role="status">
            {`Exibindo a última varredura (${formatScanTime(cachedAt)}); conferindo no disco em segundo plano`}
            {snapshot?.apps.length ? ` — ${settledCount} de ${snapshot.apps.length} atualizados.` : "."}
          </p>
        )}

        {(actionError || error || measureError) && (
          <p className="un-alert" role="alert">{actionError || error || measureError}</p>
        )}

        <div className="dt-table">
          <div className="dt-head">
            {SORT_COLUMNS.map(({ id, label, name, hint, start }) => {
              const isActive = sortBy === id;
              return (
                <button
                  key={id}
                  type="button"
                  className={`dt-sort${start ? " is-start" : ""}${isActive ? " is-active" : ""}`}
                  aria-label={`Ordenar por ${name}${isActive ? (sortDirection === "desc" ? ", decrescente" : ", crescente") : ""}`}
                  aria-pressed={isActive}
                  title={id === "name" ? pc.uninstallSortHint : hint}
                  onClick={() => handleSort(id)}
                >
                  {label}
                  {isActive && (
                    <span className="dt-sort-arrow" aria-hidden="true">
                      {sortDirection === "desc" ? "↓" : "↑"}
                    </span>
                  )}
                </button>
              );
            })}
            <span className="dt-center" aria-hidden="true">Ação</span>
          </div>

          {loadState === "loading" && !snapshot ? (
            <StatePanel kind="loading" className="dt-empty" description={pc.uninstallReading} />
          ) : apps.length === 0 ? (
            <StatePanel
              kind="empty"
              className="dt-empty"
              title={
                query.trim()
                  ? `Nenhum programa corresponde a “${query.trim()}”.`
                  : "Nenhum programa instalado foi encontrado neste computador."
              }
              actions={
                query.trim() ? (
                  <button type="button" className="dt-empty-reset" onClick={() => setQuery("")}>
                    Limpar filtro
                  </button>
                ) : undefined
              }
            />
          ) : (
            <ul className="dt-list" role="list">
              {apps.map(item => {
                const size = sizes.get(item.id) ?? null;
                const footprint = footprints.get(item.id);
                const total = totals.get(item.id) ?? null;
                const percent = total != null && largestSize > 0 ? Math.max((total / largestSize) * 100, 1.5) : null;
                const data = dataSize(footprint);
                const badge = size ? sizeBadge(size, footprint) : null;
                const fullBusy = fullMeasuringId === item.id;
                const details = [
                  item.publisher,
                  item.version ? `v${item.version}` : null,
                  item.isMsi ? "Windows Installer" : null,
                ]
                  .filter(Boolean)
                  .join(" · ");
                const opening = app?.id === item.id;
                return (
                  <li key={item.id} className={`dt-row row-hl${opening ? " is-busy" : ""}`}>
                    <div className="dt-identity" title={[item.displayName, item.installLocation].filter(Boolean).join(" · ")}>
                      <span className="dt-icon" aria-hidden="true">
                        {item.icon ? <img src={item.icon} alt="" /> : monogram(item)}
                      </span>
                      <span className="dt-name">
                        <strong>{item.displayName}</strong>
                        {details && <small>{details}</small>}
                      </span>
                    </div>
                    <span
                      className={`dt-cell is-numeric${parseInstallDate(item.installDate) ? "" : " is-missing"}`}
                      title={parseInstallDate(item.installDate) ? "Data gravada pelo instalador" : "O instalador não gravou a data"}
                    >
                      {formatInstallDate(item.installDate)}
                    </span>
                    <span
                      className={`dt-usage dt-usage--size${size ? "" : " is-missing"}`}
                      title={sizeTitle(item, size, footprint)}
                    >
                      <span className="dt-usage-value">
                        {size ? `${size.source === "partial" ? "≥ " : ""}${formatBytes(size.bytes)}` : UNAVAILABLE}
                      </span>
                      {badge && <span className={`un-size-source is-${badge.tone}`}>{badge.label}</span>}
                      {canMeasureFully(footprint) && (
                        <button
                          type="button"
                          className="un-measure-full"
                          aria-label={`Medir ${item.displayName} por completo`}
                          title="Medir por completo (sem o limite da medição rápida; pode levar alguns segundos)"
                          disabled={fullMeasuringId != null}
                          onClick={() => void measureFully(item)}
                        >
                          {fullBusy ? "medindo…" : "medir completo"}
                        </button>
                      )}
                      {data && (
                        <span className="un-size-data">
                          + {data.partial ? "≥ " : ""}
                          {formatBytes(data.bytes)} de dados
                        </span>
                      )}
                      {percent != null && (
                        <span className="dt-usage-track" aria-hidden="true">
                          <span className="dt-usage-fill" style={{ width: `${percent}%` }} />
                        </span>
                      )}
                    </span>
                    <span className="dt-action">
                      <button
                        type="button"
                        className="row-action row-hl-danger"
                        aria-label={`Desinstalar ${item.displayName}`}
                        title={`Desinstalar ${item.displayName} com o desinstalador do fabricante`}
                        disabled={opening}
                        onClick={() => void openApp(item)}
                      >
                        <Trash2 size={14} strokeWidth={2.1} aria-hidden="true" />
                        <span>Desinstalar</span>
                      </button>
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </div>

      {app && session && (
        <div className="un-modal-backdrop">
          <div
            className="un-modal un-modal--wide"
            role="dialog"
            aria-modal="true"
            aria-labelledby="un-modal-title"
            ref={uninstallDialogRef}
          >
            <DialogA11y
              target={uninstallDialogRef}
              onClose={() => void closeModal()}
              busy={busy}
              initialFocus={uninstallCancelRef}
            />
            <header className="un-modal-header">
              <div className="un-modal-header-info">
                {app.icon ? (
                  <img src={app.icon} alt="" className="un-modal-app-icon" aria-hidden="true" />
                ) : (
                  <span className="un-modal-app-icon un-modal-monogram" aria-hidden="true">
                    {monogram(app)}
                  </span>
                )}
                <div className="un-modal-identity">
                  <h3 id="un-modal-title">Desinstalar {app.displayName}</h3>
                  <p className="un-modal-subtitle">
                    {[app.publisher, app.version ? `versão ${app.version}` : null]
                      .filter(Boolean)
                      .join(" · ") || "Fabricante não informado"}
                  </p>
                </div>
              </div>
              <div className="un-modal-header-side">
                <span className={`un-status un-status--${statusTone}`}>{statusLabel}</span>
                <button
                  type="button"
                  className="un-icon-btn"
                  aria-label="Fechar"
                  disabled={busy}
                  onClick={() => void closeModal()}
                >
                  ×
                </button>
              </div>
            </header>

            {(phase !== "idle" || runningMessages.length > 0) && (
              <div className="un-run-status" role="status">
                {phase === "running" ? (
                  <>
                    <div className="un-spinner" aria-hidden="true" />
                    <div>
                      <strong>Desinstalador aberto</strong>
                      <p>{pc.uninstallWaitHint}</p>
                    </div>
                  </>
                ) : (
                  <div className="un-run-status-text">
                    <strong>
                      {stageError
                        ? "O desinstalador não foi executado"
                        : outcome?.entryRemoved
                          ? "Desinstalação concluída"
                          : "Desinstalação sem confirmação do Windows"}
                    </strong>
                    {runningMessages.length > 0 && (
                      <ul className="un-messages">
                        {runningMessages.map(message => (
                          <li key={message}>{message}</li>
                        ))}
                      </ul>
                    )}
                    {outcome?.restorePoint && (
                      <p className="un-hint">
                        {outcome.restorePoint.created
                          ? outcome.restorePoint.verified
                            ? `Ponto de restauração confirmado: ${outcome.restorePoint.description}`
                            : `Ponto de restauração criado, sem confirmação no log: ${outcome.restorePoint.description}`
                          : (outcome.restorePoint.unavailableReason ??
                            `Ponto de restauração ${UNAVAILABLE.toLowerCase()}`)}
                      </p>
                    )}
                  </div>
                )}
              </div>
            )}

            {stageError && (
              <p className="un-alert" role="alert">
                {stageError}
              </p>
            )}
            {outcome && !outcome.entryRemoved && !outcome.timedOut && (
              <p className="un-alert" role="alert">
                {outcome.detectionNote ?? pc.uninstallStillListed}
              </p>
            )}

            <nav className="un-tabs" role="tablist" aria-label="Desinstalação">
              {tabs.map(item => (
                <button
                  key={item.id}
                  type="button"
                  role="tab"
                  id={`un-tab-${item.id}`}
                  aria-selected={tab === item.id}
                  aria-controls={`un-panel-${item.id}`}
                  className={`un-tab${tab === item.id ? " is-active" : ""}`}
                  disabled={phase === "running" && item.id !== "overview"}
                  onClick={() => setTab(item.id)}
                >
                  {item.label}
                  {typeof item.count === "number" && (
                    <span className="un-tab-count">{item.count}</span>
                  )}
                </button>
              ))}
            </nav>

            <div className="un-modal-body">
              {tab === "overview" && (
                <div
                  className="un-panel"
                  role="tabpanel"
                  id="un-panel-overview"
                  aria-labelledby="un-tab-overview"
                >
                  <div className="un-method">
                    <div className="un-method-info">
                      <span className="un-method-label">Método de desinstalação</span>
                      <strong>{launch?.methodLabel ?? "Detectando…"}</strong>
                    </div>
                    {launch?.program && (
                      <code className="un-command" title={launch.program}>
                        {launch.program}
                        {launch.args.length > 0 ? ` ${launch.args.join(" ")}` : ""}
                      </code>
                    )}
                  </div>
                  {launch && !launchReady && (
                    <p className="un-alert" role="alert">
                      {launch.detail ?? "O Pulse não conseguiu resolver o desinstalador deste programa."}
                    </p>
                  )}
                  {launch && launchReady && launch.detail && (
                    <p className="un-hint">
                      <ShieldAlert size={14} aria-hidden="true" /> {launch.detail}
                    </p>
                  )}
                  <ol className="un-flow">
                    <li>
                      <strong>Desinstalador oficial</strong>
                      <span>
                        {app.isMsi
                          ? "O Windows Installer remove o produto e o Pulse aguarda o serviço terminar."
                          : "O Pulse abre o desinstalador do fabricante e aguarda ele terminar."}
                      </span>
                    </li>
                    <li>
                      <strong>Resíduos</strong>
                      <span>
                        O Pulse relê o registro e as pastas de dados para saber exatamente o que sobrou.
                      </span>
                    </li>
                    <li>
                      <strong>Limpeza</strong>
                      <span>Você marca o que remover; nada é apagado por semelhança ou adivinhação.</span>
                    </li>
                  </ol>
                  <label className="un-check un-restore">
                    <input
                      type="checkbox"
                      checked={canRestore && restoreRequested}
                      disabled={!canRestore || phase === "running"}
                      onChange={event => setRestoreRequested(event.target.checked)}
                    />
                    <span>
                      <strong>Gravar ponto de restauração antes de desinstalar</strong>
                      <small>
                        {canRestore
                          ? capabilities?.elevated
                            ? "Um ponto será criado e confirmado no log do System Restore."
                            : "O Pulse será elevado para esta etapa."
                          : (restoreBlockedReason ?? `Ponto de restauração ${UNAVAILABLE.toLowerCase()}`)}
                      </small>
                    </span>
                  </label>
                  <footer className="un-modal-actions">
                    <button
                      type="button"
                      className="un-btn-primary"
                      disabled={busy || !launchReady}
                      onClick={() => void runUninstaller()}
                    >
                      {phase === "after" ? "EXECUTAR NOVAMENTE" : "DESINSTALAR AGORA"}
                    </button>
                    {phase === "after" && (
                      <button type="button" className="un-btn" onClick={() => setTab("registry")}>
                        REVISAR RESÍDUOS
                      </button>
                    )}
                    <button
                      type="button"
                      className="un-btn"
                      onClick={() => void closeModal()}
                      ref={uninstallCancelRef}
                    >
                      {phase === "after" ? "Fechar" : "Cancelar"}
                    </button>
                  </footer>
                </div>
              )}

              {tab === "registry" && (
                <div
                  className="un-panel"
                  role="tabpanel"
                  id="un-panel-registry"
                  aria-labelledby="un-tab-registry"
                >
                  <div className="un-panel-head">
                    <h4>{pc.uninstallRegistryTitle}</h4>
                    <span className="un-panel-count">
                      {quantia(registryCandidates.length, "entrada encontrada", "entradas encontradas")}
                    </span>
                  </div>
                  {registryCandidates.length === 0 ? (
                    <p className="un-hint">{pc.uninstallRegistryEmpty}</p>
                  ) : (
                    <>
                      <div className="un-bulk">
                        <button
                          type="button"
                          className="un-btn-ghost"
                          onClick={() => setSelectedRegistry(new Set(registryCandidates.map(key => key.id)))}
                        >
                          MARCAR TODAS
                        </button>
                        <button
                          type="button"
                          className="un-btn-ghost"
                          onClick={() => setSelectedRegistry(new Set())}
                        >
                          DESMARCAR TODAS
                        </button>
                      </div>
                      <ul className="un-keys" role="list">
                        {registryCandidates.map(key => (
                          <li key={key.id}>
                            <label className="un-check">
                              <input
                                type="checkbox"
                                checked={selectedRegistry.has(key.id)}
                                onChange={() =>
                                  setSelectedRegistry(current => {
                                    const next = new Set(current);
                                    if (next.has(key.id)) next.delete(key.id);
                                    else next.add(key.id);
                                    return next;
                                  })
                                }
                              />
                              <span>
                                <strong>{key.path}</strong>
                                <small>
                                  {key.reason} · confiança{" "}
                                  {key.confidence === "high" ? "alta" : "média"}
                                </small>
                              </span>
                            </label>
                          </li>
                        ))}
                      </ul>
                    </>
                  )}
                  <footer className="un-modal-actions">
                    <button
                      type="button"
                      className="un-btn-primary"
                      disabled={cleaning || selectedRegistry.size === 0}
                      onClick={() => void cleanRegistry()}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                      {cleaning
                        ? "REMOVENDO…"
                        : selectedRegistry.size === 1
                          ? "REMOVER 1 CHAVE"
                          : `REMOVER ${selectedRegistry.size} CHAVES`}
                    </button>
                    <button type="button" className="un-btn" onClick={() => setTab("files")}>
                      IR PARA OS ARQUIVOS
                    </button>
                  </footer>
                  {report && <CleanupSummary report={report} />}
                </div>
              )}

              {tab === "files" && (
                <div
                  className="un-panel"
                  role="tabpanel"
                  id="un-panel-files"
                  aria-labelledby="un-tab-files"
                >
                  <div className="un-panel-head">
                    <div className="un-selection-summary">
                      <strong>{formatBytes(selectedFolderBytes)}</strong>
                      <small>{selectedFolders.size} itens marcados</small>
                    </div>
                    <div className="un-bulk">
                      <button
                        type="button"
                        className="un-btn-ghost"
                        onClick={() => setSelectedFolders(new Set(collectAllFolderPaths(folderCandidates)))}
                      >
                        MARCAR TODOS
                      </button>
                      <button type="button" className="un-btn-ghost" onClick={() => setSelectedFolders(new Set())}>
                        DESMARCAR TODOS
                      </button>
                    </div>
                  </div>
                  {folderCandidates.length === 0 ? (
                    <p className="un-hint">Nenhuma pasta sobrou para este programa.</p>
                  ) : (
                    <ul className="un-tree" role="tree">
                      {folderCandidates.map(folder => renderTree(folder, 0))}
                    </ul>
                  )}
                  <footer className="un-modal-actions">
                    <button
                      type="button"
                      className="un-btn-primary"
                      disabled={cleaning || selectedFolders.size === 0}
                      onClick={() => void cleanFolders()}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                      {cleaning ? "REMOVENDO…" : "REMOVER PASTAS MARCADAS"}
                    </button>
                    <button type="button" className="un-btn" onClick={() => setTab("result")}>
                      CONCLUIR SEM REMOVER
                    </button>
                  </footer>
                  {report && <CleanupSummary report={report} />}
                </div>
              )}

              {tab === "result" && (
                <div
                  className="un-panel"
                  role="tabpanel"
                  id="un-panel-result"
                  aria-labelledby="un-tab-result"
                >
                  <p className="un-result-head">
                    <Undo2 size={15} aria-hidden="true" /> A desinstalação foi concluída.
                    {app.isMsi
                      ? " Produtos MSI podem deixar componentes registrados no Windows Installer; a lista abaixo mostra o que o Pulse removeu."
                      : ""}
                  </p>
                  {report ? (
                    <CleanupSummary report={report} />
                  ) : (
                    <p className="un-hint">Nada foi removido além do desinstalador do fabricante.</p>
                  )}
                  <footer className="un-modal-actions">
                    <button type="button" className="un-btn-primary" onClick={() => void closeModal()}>
                      FECHAR
                    </button>
                    <button type="button" className="un-btn" onClick={() => void loadApps(true)}>
                      ATUALIZAR LISTA
                    </button>
                  </footer>
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

/** Data/hora da varredura em cache, ex.: "13/11 14:05". */
export function formatScanTime(timestamp: number): string {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return "data indisponível";
  return date.toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
}

export function CleanupSummary({ report }: { report: CleanupReport }) {
  return (
    <div className="un-summary" role="status">
      <strong>
        {report.registryRemoved + report.folderRemoved} itens removidos · {formatBytes(report.freedBytes)}
      </strong>
      <ul>
        {report.items.map(item => (
          <li key={item.id} className={item.removed ? "ok" : "fail"}>
            {item.removed ? "✓" : "✕"} {item.path} — {item.message}
          </li>
        ))}
      </ul>
    </div>
  );
}