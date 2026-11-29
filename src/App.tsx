import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Search } from "lucide-react";
import "./App.css";
import "./identity.css";
import "./DataTable.css";
import { ActivityProcessTable } from "./ActivityProcessTable";
import { PulseMemoryTicker } from "./PulseMemoryTicker";
import { PulseMark, ModuleIcon, PulseLoading } from "./Identity";
import { MiniCapacityBar, SparklineChart } from "./Charts";
import { PerformanceModule } from "./PerformanceModule";
import {
  DEFAULT_TELEMETRY_PREFERENCES,
  buildUnifiedMetrics,
  sanitizeTelemetryPreferences,
  type HardwareTelemetrySnapshot,
  type PerformanceGroup,
  type TelemetryPreferences,
} from "./telemetry";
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
const AssistantHub = lazy(() => import("./assistant/AssistantHub").then(module => ({ default: module.AssistantHub })));
const AssistantFab = lazy(() => import("./assistant/AssistantFab").then(module => ({ default: module.AssistantFab })));
const AssistantOverlay = lazy(() => import("./assistant/AssistantOverlay").then(module => ({ default: module.AssistantOverlay })));
import { currentPlatformCopy, usePlatformCopy } from "./platform";
import { ALL_NAVIGATION_ITEMS, type NavigationItem } from "./appShared";
import { DEFAULT_BETA_FEATURES, type BetaFeaturesConfig } from "./betaFeatures";
import { Moon, Sun } from "lucide-react";
import { PrivilegeIndicator } from "./PrivilegeIndicator";

const STARTUP_SORT_COLUMNS: { id: "name" | "slowest" | "status"; label: string; hint: string; start?: boolean }[] = [
  { id: "name", label: "Programa", hint: "Ordenar por nome (A-Z)", start: true },
  { id: "slowest", label: "Impacto", hint: "Mais lentos primeiro" },
  { id: "status", label: "Estado", hint: "Ativados primeiro" },
];

import {
  moduleCopyFor,
  formatByteRate,
  formatCapacity,
  diskHealthTagClass,
  debugCategoryLabel,
  debugOperationLabel,
  groupConsecutiveDebugEntries,
  getDiskCapacityHealth,
  diskCapacityColor,
  processSortColumnLabel,
  sortProcesses,
  INITIAL_BOOT_MINIMUM_MS,
  INITIAL_CHART_SKELETON_MS,
  INITIAL_CHART_SAMPLE_DELAY_MS,
  MIN_CHART_HISTORY_SAMPLES,
  TELEMETRY_POLL_INTERVAL_MS,
  TOP_PROCESS_LIMIT,
  isWslHostProcess,
  metric,
  selectCpuSensor,
  selectGpuSensor,
} from "./appShared";
import type {
  TopProcess,
  ProcessSortColumn,
  ProcessSortDirection,
  SystemOverview,
  RecentFile,
  ThermalSensor,
  Performance,
  PerformanceDevices,
  StartupItem,
  DebugEntry,
  DebugAuditInfo,
  StartupRegistration,
  SelfUpdateStatus,
} from "./appShared";
import {
  CrashBoundary,
  DiskHealthBadge,
  FileList,
  ProcessList,
  ScanFoldersBar,
  ToastNotification,
  formatStartupDuration,
  type ToastStatus,
} from "./appComponents";
import { TrayFlyout } from "./TrayFlyout";
import { useNeumorphicTheme, useWindowForeground } from "./appHooks";

// Superfície pública preservada: testes e módulos importam do "./App".
export * from "./appShared";
export * from "./appComponents";
export { TrayFlyout } from "./TrayFlyout";
export { useNeumorphicTheme } from "./appHooks";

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

                <div className="storage-subview" hidden={storageSubTab !== "analyzer"}>
                  <Suspense fallback={<PulseLoading compact />}>
                    <DiskAnalyzer
                      overviewDiskUsedGb={overview?.diskUsedGb}
                      overviewDiskTotalGb={overview?.diskTotalGb}
                    />
                  </Suspense>
                </div>

                <div className="storage-subview" hidden={storageSubTab !== "recent"}>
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

                <div className="storage-subview" hidden={storageSubTab !== "cleanup"}>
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
