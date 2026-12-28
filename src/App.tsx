import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";

import "./App.css";
import "./identity.css";
import "./DataTable.css";

import { PulseMemoryTicker } from "./PulseMemoryTicker";
import { PulseMark, PulseLoading } from "./Identity";

import {
  DEFAULT_TELEMETRY_PREFERENCES,
  buildUnifiedMetrics,
  sanitizeTelemetryPreferences,
  type HardwareTelemetrySnapshot,
  type PerformanceGroup,
  type TelemetryPreferences,
} from "./telemetry";
import { currentPlatformCopy, usePlatformCopy } from "./platform";
import { FileExplorer, SubscriptionUsage, ServicesHub, UninstallHub, NetworkSecurity, SecurityHub, BetaHub, LauncherWindow, WindowSwitcher, TrayFlyout, ShellTopBar, ShellDock, AssistantHub, AssistantOverlay } from "./lazyModules";
import { OverviewView } from "./views/OverviewView";
import { ActivityView } from "./views/ActivityView";
import { PerformanceView } from "./views/PerformanceView";
import { StorageView } from "./views/StorageView";
import type { StorageSubTab } from "./views/viewTypes";
import { StartupView } from "./views/StartupView";
import { DebugView } from "./views/DebugView";
import { InfoView } from "./views/InfoView";
import { ShellSidebar } from "./views/ShellSidebar";
import { ShellCommandBar } from "./views/ShellCommandBar";
import { ShellHeading } from "./views/ShellHeading";
import { ShellDialogs } from "./views/ShellDialogs";
import { ALL_NAVIGATION_ITEMS, adminAreasForModule } from "./appShared";
import { DEFAULT_BETA_FEATURES, type BetaFeaturesConfig } from "./betaFeatures";
import { Moon, Sun } from "lucide-react";

import { bootCall, bootMark, exposeBootTimeline, scheduleBootTasks } from "./bootTimeline";
import { useProcessIcons } from "./processIcons";
import { AdminNotice } from "./AdminNotice";
import { usePrivilegeStatus, type PrivilegeLimitation } from "./PrivilegeIndicator";

import {
  moduleCopyFor,
  groupConsecutiveDebugEntries,
  getDiskCapacityHealth,
  sortProcesses,
  INITIAL_BOOT_MINIMUM_MS,
  INITIAL_CHART_SKELETON_MS,
  INITIAL_CHART_SAMPLE_DELAY_MS,
  MIN_CHART_HISTORY_SAMPLES,
  TELEMETRY_POLL_INTERVAL_MS,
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
import { CrashBoundary } from "./appComponents";
import { LinuxSplash } from "./LinuxSplash";
import { useNeumorphicTheme, useWindowForeground } from "./appHooks";
import { useToast } from "./ui/useToast";

// Superfície pública preservada: testes e módulos importam do "./App".
// `TrayFlyout` saiu daqui: um `export {…} from` estático coloca o módulo (39 KB
// minificados) no chunk de entrada de todas as janelas. Ele é lazy em
// `lazyModules` e os testes importam direto de "./TrayFlyout".
export * from "./appShared";
export * from "./appComponents";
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
  const { toast, showToast, dismissToast } = useToast();
  const [error, setError] = useState("");

  const [debugEnabled, setDebugEnabled] = useState(false);
  const [debugLog, setDebugLog] = useState<DebugEntry[]>([]);
  const [debugAuditInfo, setDebugAuditInfo] = useState<DebugAuditInfo>();
  const [debugQuery, setDebugQuery] = useState("");
  const [debugOutcome, setDebugOutcome] = useState<"all" | "ok" | "error">("all");
  const [debugCategory, setDebugCategory] = useState("all");
  const [debugLoading, setDebugLoading] = useState(false);
  const debugLoadingRef = useRef(false);
  const [showCloseDialog, setShowCloseDialog] = useState(false);
  const [storageSubTab, setStorageSubTab] = useState<StorageSubTab>("flow");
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
  // Aba ativa lida de dentro de timers: um ref mantém o interval estável (sem
  // reiniciar a cada navegação) e deixa o poll decidir o que vale pedir.
  const activeAreaRef = useRef(activeArea);
  useEffect(() => {
    activeAreaRef.current = activeArea;
  }, [activeArea]);

  // Aviso de modo padrão: só aparece quando a área do módulo tem limitação
  // real no backend e o usuário ainda não dispensou aquele módulo nesta sessão.
  const privilege = usePrivilegeStatus();
  const [adminNotice, setAdminNotice] = useState<{
    module: string;
    limitations: PrivilegeLimitation[];
  } | null>(null);
  const dismissedAdminModule = useRef<string | null>(null);
  // A dispensa vale enquanto o usuário permanece no módulo: ao sair e voltar
  // sem elevação, o aviso aparece de novo.
  useEffect(() => {
    dismissedAdminModule.current = null;
  }, [activeArea]);
  useEffect(() => {
    if (privilege.kind !== "ready" || privilege.status.elevated) return;
    const areas = adminAreasForModule(activeArea);
    if (areas.length === 0 || dismissedAdminModule.current === activeArea) return;
    const limitations = privilege.status.limitations.filter(item => areas.includes(item.area));
    if (limitations.length === 0) return;
    setAdminNotice({ module: activeArea, limitations });
  }, [activeArea, privilege]);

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
      bootMark("boot:complete");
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

  const performanceInFlightRef = useRef(false);

  const loadPerformance = async () => {
    if (performanceInFlightRef.current) return;
    performanceInFlightRef.current = true;
    try {
      const result = await invoke<Performance>("get_performance_details");
      if (result && typeof result === "object") {
        setPerformance(result);
      }
    } catch {
      // Continua seguro se falhar
    } finally {
      performanceInFlightRef.current = false;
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
      // Ícones saem do payload de polling: quem os desenha mantém cache por
      // caminho e pede `get_process_icons` só para executável novo.
      const result = await invoke<SystemOverview>("get_system_overview", { includeIcons: false });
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
    exposeBootTimeline();
    bootMark("boot:start");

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
    bootMark("overview:request");
    const initialCollection = collect().then(() => bootMark("overview:ready"));
    void Promise.allSettled([initialCollection, minimumChartSkeletonTime]).then(() => {
      if (!disposed) setOverviewLoading(false);
    });
    void Promise.allSettled([initialCollection, minimumBootTime]).then(() => {
      if (!disposed) setBooting(false);
    });

    // 2. Registro e itens de boot em série, uma tarefa por janela ociosa: não
    //    concorrem com a primeira amostra nem com a pintura do shell, e não têm
    //    cauda fixa (antes eram timeouts de 150/300/550/800/950 ms). GPU,
    //    dispositivos e térmica ficam fora da largada: a aba Desempenho os
    //    carrega ao abrir e o retorno ao primeiro plano refaz a coleta — pedi-los
    //    aqui só duplicava IPC nativo no caminho crítico.
    const cancelBootTasks = scheduleBootTasks([
      {
        name: "registration",
        run: () =>
          bootCall("get_startup_registration", () =>
            invoke<StartupRegistration>("get_startup_registration"),
          )
            .then(x => setStartupEnabled(x?.enabled === true))
            .catch(() => undefined),
      },
      {
        name: "self-update",
        run: () =>
          bootCall("get_self_update_status", () => invoke<SelfUpdateStatus>("get_self_update_status"))
            .then(status => {
              if (!disposed && !selfUpdateMutatedRef.current && status && typeof status === "object") {
                setSelfUpdateStatus(status);
                if (typeof status.enabled === "boolean") {
                  setAutoUpdateEnabled(status.enabled);
                }
              }
            })
            .catch(() => undefined),
      },
      {
        name: "startup-items",
        run: () => loadStartupItems(),
      },
      {
        name: "recent-files",
        run: () => loadFiles(true),
      },
    ]);

    return () => {
      disposed = true;
      if (bootTimer !== undefined) window.clearTimeout(bootTimer);
      if (chartSkeletonTimer !== undefined) window.clearTimeout(chartSkeletonTimer);
      cancelBootTasks();
    };
    // Carga inicial escalonada: roda só na largada, não quando as funções de carga são recriadas.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialLoadAllowed, windowLabel]);

  useEffect(() => {
    if (windowLabel !== "main" || isWindowForeground !== true) return;

    // Dispositivos e térmica só alimentam a aba Desempenho, que os busca ao abrir.
    // Pedi-los a cada amostra com outra aba ativa eram dois IPC nativos por ciclo
    // sem consumidor (o overview continua: o shell e o flyout o usam).
    const pollPerformanceSources = () => {
      if (activeAreaRef.current !== "Desempenho") return;
      void loadDevices();
      void loadHardwareTelemetry();
    };

    // Retoma imediatamente ao voltar ao primeiro plano, sem duplicar a coleta da abertura.
    if (Date.now() - lastOverviewCollectionAt.current > 500) {
      void collect();
      void loadPerformance();
      pollPerformanceSources();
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
      pollPerformanceSources();
      telemetryTimer = window.setInterval(
        () => {
          void collect();
          pollPerformanceSources();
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
  }, [showToast]);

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
    // `get_debug_log` devolve o buffer inteiro (até 500 entradas) a cada volta: em segundo
    // plano o poll de 2 s só mantém o WebView ocupado e atrapalha o `TrySuspend` (#136).
    if (activeArea !== "Debug" || !debugEnabled || isWindowForeground === false) return;
    const refreshTimer = window.setInterval(() => {
      void loadDebugAudit();
    }, 2000);
    return () => window.clearInterval(refreshTimer);
  }, [activeArea, debugEnabled, isWindowForeground, loadDebugAudit]);

  // Modo Debug é lido uma vez no arranque; a aba Debug relê no `loadDebugAudit`
  // ao abrir. Antes o efeito dependia de `activeArea` e repetia o IPC a cada
  // navegação (duas vezes ao entrar em Debug, junto com o próprio `loadDebugAudit`).
  useEffect(() => {
    invoke<boolean>("get_debug_mode")
      .then(enabled => setDebugEnabled(enabled === true))
      .catch(() => undefined);
  }, []);

  // Guarda de navegação: Debug desligado não deixa a aba aberta.
  useEffect(() => {
    if (activeArea === "Debug" && !debugEnabled) setActiveArea("Visão geral");
  }, [activeArea, debugEnabled]);

  useEffect(() => {
    if (activeArea === "Visão geral") {
      void loadCustomFolders();
    }
    if (activeArea === "Desempenho") {
      void loadPerformance();
      void loadDevices();
      // A largada não pede mais a telemetria expandida (só esta aba a consome),
      // então abrir Desempenho precisa buscá-la aqui em vez de esperar o poll.
      void loadHardwareTelemetry();
    }
    if (activeArea === "Inicialização e segurança") {
      void loadStartupItems();
    }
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

  const overviewProcesses = useMemo(() => overview?.topProcesses ?? [], [overview]);
  const processes = useProcessIcons(overviewProcesses);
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
        <ShellSidebar
          activeArea={activeArea}
          betaFeatures={betaFeatures}
          pc={pc}
          setActiveArea={setActiveArea}
          setShowCloseDialog={setShowCloseDialog}
          visibleNavigationItems={visibleNavigationItems}
        />

        <section className="content">
          <ShellCommandBar
            autoUpdateEnabled={autoUpdateEnabled}
          debugEnabled={debugEnabled}
          handleMinimizeToTray={handleMinimizeToTray}
          overview={overview}
          pc={pc}
          refresh={refresh}
          startupEnabled={startupEnabled}
          toggleAutoUpdate={toggleAutoUpdate}
          toggleDebug={toggleDebug}
            togglePulse={togglePulse}
            theme={theme}
            toggleTheme={toggleTheme}
          />

        <ShellHeading
          activeArea={activeArea}
          module={module}
        />

          <div className="workspace">
            <OverviewView
              activeArea={activeArea}
              busy={busy}
              cpuChartLoading={cpuChartLoading}
              cpuHistory={cpuHistory}
              customFolders={customFolders}
              diskHealth={diskHealth}
              diskPercent={diskPercent}
              fileCategory={fileCategory}
              fileQuery={fileQuery}
              fileSort={fileSort}
              filesLoading={filesLoading}
              filteredFiles={filteredFiles}
              folderActionLoading={folderActionLoading}
              handleAddCustomFolder={handleAddCustomFolder}
              handleRemoveCustomFolder={handleRemoveCustomFolder}
              newFolderPath={newFolderPath}
              openFile={openFile}
              overview={overview}
              overviewLoading={overviewLoading}
              pc={pc}
              processes={processes}
              ramChartLoading={ramChartLoading}
              ramHistory={ramHistory}
              refresh={refresh}
              startupItemsLoaded={startupItemsLoaded}
              startupStats={startupStats}
              setActiveArea={setActiveArea}
              setFileCategory={setFileCategory}
              setFileQuery={setFileQuery}
              setFileSort={setFileSort}
              setNewFolderPath={setNewFolderPath}
            />

            <ActivityView
              activeArea={activeArea}
              handleProcessSort={handleProcessSort}
              overview={overview}
              processSort={processSort}
              processSortDirection={processSortDirection}
              sortedProcesses={sortedProcesses}
              terminatingProcessId={terminatingProcessId}
              setProcessToClose={setProcessToClose}
            />

            <PerformanceView
              activeArea={activeArea}
              cpuChartLoading={cpuChartLoading}
              cpuHistory={cpuHistory}
              cpuSensor={cpuSensor}
              devices={devices}
              downloadHistory={downloadHistory}
              gpuChartLoading={gpuChartLoading}
              gpuHistory={gpuHistory}
              gpuSensor={gpuSensor}
              hardwareTelemetry={hardwareTelemetry}
              metricHistories={metricHistories}
              otherSensors={otherSensors}
              overview={overview}
              perfSelectedGroup={perfSelectedGroup}
              performance={performance}
              ramChartLoading={ramChartLoading}
              ramHistory={ramHistory}
              telemetryPrefs={telemetryPrefs}
              unifiedMetrics={unifiedMetrics}
              updateTelemetryPrefs={updateTelemetryPrefs}
              uploadHistory={uploadHistory}
              setPerfSelectedGroup={setPerfSelectedGroup}
            />

            <StorageView
              activeArea={activeArea}
              overview={overview}
              storageSubTab={storageSubTab}
              setStorageSubTab={setStorageSubTab}
              isForeground={isWindowForeground}
            />

            {activeArea === "Desinstalar programas" && (
              <Suspense fallback={<PulseLoading compact />}>
                <UninstallHub />
              </Suspense>
            )}

            <StartupView
              activeArea={activeArea}
              filteredStartupItems={filteredStartupItems}
              handleToggleStartup={handleToggleStartup}
              loadStartupItems={loadStartupItems}
              pc={pc}
              startupItemsLoaded={startupItemsLoaded}
              startupLoadError={startupLoadError}
              startupSearch={startupSearch}
              startupSort={startupSort}
              startupStats={startupStats}
              setStartupSearch={setStartupSearch}
              setStartupSort={setStartupSort}
            />

            {activeArea === "Segurança" && (
              <Suspense fallback={<PulseLoading compact />}>
                <SecurityHub onNavigate={setActiveArea} />
              </Suspense>
            )}

            {activeArea === "Rede e segurança" && (
              <Suspense fallback={<PulseLoading compact />}>
                <NetworkSecurity isForeground={isWindowForeground} />
              </Suspense>
            )}

            {activeArea === "Serviços e atualizações" && (
              <Suspense fallback={<PulseLoading compact />}>
                <ServicesHub isForeground={isWindowForeground} />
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
                <BetaHub config={betaFeatures} onConfigChange={setBetaFeatures} isForeground={isWindowForeground} />
              </Suspense>
            )}

            <DebugView
              activeArea={activeArea}
              clearDebugAudit={clearDebugAudit}
              copyDebugAudit={copyDebugAudit}
              debugAuditInfo={debugAuditInfo}
              debugCategories={debugCategories}
              debugCategory={debugCategory}
              debugEnabled={debugEnabled}
              debugLoading={debugLoading}
              debugLog={debugLog}
              debugOutcome={debugOutcome}
              debugQuery={debugQuery}
              debugStats={debugStats}
              exportDebugAudit={exportDebugAudit}
              filteredDebugLog={filteredDebugLog}
              groupedDebugLog={groupedDebugLog}
              loadDebugAudit={loadDebugAudit}
              toggleDebug={toggleDebug}
              setDebugCategory={setDebugCategory}
              setDebugOutcome={setDebugOutcome}
              setDebugQuery={setDebugQuery}
            />

            <InfoView
              activeArea={activeArea}
              debugAuditInfo={debugAuditInfo}
              handleCheckSelfUpdate={handleCheckSelfUpdate}
              pc={pc}
              selfUpdateBusy={selfUpdateBusy}
              selfUpdateStatus={selfUpdateStatus}
            />

            {error && (
              <p className="collection-error" role="status">
                {error}
              </p>
            )}
          </div>
          <PulseMemoryTicker />
        </section>
        {adminNotice && (
          <AdminNotice
            module={adminNotice.module}
            limitations={adminNotice.limitations}
            canRelaunch={pc.canRelaunchElevated}
            onClose={() => {
              dismissedAdminModule.current = adminNotice.module;
              setAdminNotice(null);
            }}
          />
        )}
        <ShellDialogs
          betaFeatures={betaFeatures}
          handleCancelClose={handleCancelClose}
          handleExitApp={handleExitApp}
          handleMinimizeToTray={handleMinimizeToTray}
          handleTerminateProcess={handleTerminateProcess}
          pc={pc}
          processToClose={processToClose}
          setProcessToClose={setProcessToClose}
          dismissToast={dismissToast}
          showCloseDialog={showCloseDialog}
          terminatingProcessId={terminatingProcessId}
          toast={toast}
        />
      </main>
    </CrashBoundary>
  );
}

function readInitialWindowLabel(): string {
  // Splash do Linux: a URL já identifica a janela, antes de o runtime Tauri responder.
  if (new URLSearchParams(window.location.search).get("window") === "splash") {
    return "splash";
  }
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
 * Roteador mínimo por janela: impede que `tray-flyout`, `launcher`, `files`,
 * `shell-topbar`, `shell-dock` e `assistant-overlay` aloquem estados, históricos de gráficos e efeitos do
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

  // Splash do Linux: só a marca, sem montar o painel nem disparar `frontend_ready`.
  if (windowLabel === "splash") {
    return <LinuxSplash />;
  }

  if (windowLabel === "tray-flyout") {
    // Lazy: o painel da bandeja é a janela mais sensível a tempo de abertura e
    // era o maior módulo do chunk de entrada. O chunk local carrega em <10 ms.
    return (
      <Suspense fallback={null}>
        <TrayFlyout isForeground={isWindowForeground} onOpenMain={handleOpenMain} />
      </Suspense>
    );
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
        <Suspense fallback={null}>
          <LauncherWindow />
        </Suspense>
      </CrashBoundary>
    );
  }

  if (windowLabel === "window-switcher") {
    // Pulse Alt+Tab (Linux): janela transparente, sem spinner de loading.
    return (
      <CrashBoundary onRecover={() => void invoke("window_switcher_cancel", { sessionId: 0 }).catch(() => undefined)}>
        <Suspense fallback={null}>
          <WindowSwitcher />
        </Suspense>
      </CrashBoundary>
    );
  }

  if (windowLabel === "shell-topbar") {
    // Barra Superior do Pulse Shell no Linux: sem fallback de loading para não
    // piscar o spinner dentro de uma faixa de 32px.
    return (
      <CrashBoundary onRecover={() => void invoke("show_main_window").catch(() => undefined)}>
        <Suspense fallback={null}>
          <ShellTopBar />
        </Suspense>
      </CrashBoundary>
    );
  }

  if (windowLabel === "shell-dock") {
    // Dock do Pulse Shell no Linux: janela transparente, sem spinner de loading.
    return (
      <CrashBoundary onRecover={() => void invoke("show_main_window").catch(() => undefined)}>
        <Suspense fallback={null}>
          <ShellDock />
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
