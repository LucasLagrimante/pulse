/** Flyout do tray: janela própria (`tray-flyout`), recolhida e redimensionável.
 *  Extraído de App.tsx para manter o shell legível; o contrato público é
 *  `TrayFlyout({ onOpenMain, isForeground })`.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Moon, SlidersHorizontal, Sun } from "lucide-react";
import { PulseLoading, PulseMark } from "./Identity";
import { ProcessFallbackIcon } from "./Identity";
import { computeQuotaPace, formatCompactDuration } from "./quotaPace";
import {
  formatCountdown,
  formatUsd,
  hasMeasuredQuota,
  quotaSampleAgeMs,
  safePercent,
  selectFlyoutQuotaWindows,
  shortQuotaWindowLabel,
  type ProviderUsage,
} from "./subscriptionHelpers";
import { ProviderIcon } from "./ProviderIcon";
import { currentPlatformCopy, usePlatform, usePlatformCopy } from "./platform";
import type { PeripheralBatterySnapshot, PeripheralKind } from "./PeripheralBattery";
import type { BetaFeaturesConfig } from "./betaFeatures";
import { useNeumorphicTheme } from "./appHooks";
import { useAudioDevices, useDevPortsPanel, useMixerPanel } from "./flyoutMedia";
import { FlyoutAudioSection } from "./FlyoutAudioSection";
import { DiskHealthBadge } from "./appComponents";
import {
  FLYOUT_PROCESS_LIMIT,
  OVERVIEW_FAILURE_THRESHOLD,
  TELEMETRY_POLL_INTERVAL_MS,
  THERMAL_INITIAL_DELAY_MS,
  THERMAL_POLL_INTERVAL_MS,
  diskCapacityColor,
  getDiskCapacityHealth,
  isWslHostProcess,
  metric,
  resourceProcessToTopProcess,
  selectCpuSensor,
  selectGpuSensor,
  type Performance,
  type PerformanceDevices,
  type SystemOverview,
  type ThermalSensor,
  type TopProcess,
} from "./appShared";
import { MiniUsageBar, MiniCapacityBar, SparklineChart } from "./Charts";
import { type HardwareTelemetrySnapshot, DEFAULT_TRAY_METRICS, type TelemetryPreferences, DEFAULT_TELEMETRY_PREFERENCES, isDefaultTraySelection, sanitizeTelemetryPreferences, formatTelemetryNumber, telemetryMetricColor, MAX_TRAY_METRICS, buildUnifiedMetrics } from "./telemetry";
import type { KeyboardEvent as ReactKeyboardEvent, RefObject } from "react";
import { type ResourceKind, ResourceProcessPanel } from "./ResourceProcessPanel";
import { ShellBrightnessPanel, ShellNetworkPanel } from "./ShellSystemPanels";
import { ShellMediaPanel } from "./ShellMediaPanel";
import { ShellTranscriptsPanel } from "./ShellTranscriptsPanel";
import { ShellGithubPanel } from "./ShellGithubPanel";
import { type NavigationItem } from "./appShared";
import { useProcessIcons } from "./processIcons";
import { useDialogA11y, type DialogA11yOptions } from "./ui/dialogA11y";

const PeripheralBattery = lazy(() => import("./PeripheralBattery").then(module => ({ default: module.PeripheralBattery })));
const ShellClockPopup = lazy(() => import("./ShellClockPopup").then(module => ({ default: module.ShellClockPopup })));

/**
 * Monta o hook só enquanto a confirmação existe; fora dela o foco inicial
 * dispararia no render do flyout, com o diálogo fechado.
 */
function DialogKeyboard({ target, ...options }: { target: RefObject<HTMLElement | null> } & DialogA11yOptions) {
  useDialogA11y(target, options);
  return null;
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
  // Painel de rede/Wi-Fi na Barra Superior existe no Windows e no Linux.
  const platformOs = usePlatform().os;
  const hasShellNetworkPanel = platformOs === "linux" || platformOs === "windows";
  const [overview, setOverview] = useState<SystemOverview>();
  // Telemetria local pode falhar em silêncio (backend travado/panic): sem estado
  // visível o flyout fica em "CONECTANDO" para sempre. Conta falhas consecutivas
  // e guarda o horário da última leitura boa para marcar os valores como antigos.
  const [overviewFailures, setOverviewFailures] = useState(0);
  const [overviewUpdatedAt, setOverviewUpdatedAt] = useState<number>();
  const overviewProcesses = useProcessIcons(overview?.topProcesses ?? []);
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
  // Última consulta de cotas voltou sem nenhuma medida (token expirado, 401,
  // scan parcial): os cards retidos passam a levar o selo de idade da amostra.
  const [quotaRefreshMissed, setQuotaRefreshMissed] = useState(false);
  const [legacyAudioError, setLegacyAudioError] = useState("");
  // Volume Mixer: sempre recolhido por padrão; expande sob demanda e mostra
  // os apps com sessão ativa na saída padrão atual.
  const [mixerOpen, setMixerOpen] = useState(false);
  // Portas & Projetos Dev: recolhido por padrão; abre sob demanda e alterna com
  // o Volume Mixer para manter o flyout sempre compacto dentro dos 740 px.
  const [devPortsOpen, setDevPortsOpen] = useState(false);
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
  const [flyoutMode, setFlyoutMode] = useState<"full" | "audio" | "media" | "quotas" | "clock" | "peripherals" | "brightness" | "transcripts" | "github" | ResourceKind>("full");
  const [resourceRefreshToken, setResourceRefreshToken] = useState(0);
  const [peripheralSnapshot, setPeripheralSnapshot] = useState<PeripheralBatterySnapshot | null>(null);
  const flyoutContainerRef = useRef<HTMLElement | null>(null);
  const processConfirmRef = useRef<HTMLDivElement | null>(null);
  const processCancelRef = useRef<HTMLButtonElement | null>(null);

  const { audioDevices, audioBusy, audioError, changeAudioDevice } = useAudioDevices({ isForeground });
  const mixerOutputId = audioDevices?.outputDefaultId ?? null;
  const {
    mixer,
    mixerLoading,
    mixerError,
    mixerBusy,
    loadMixer,
    toggleMixer,
    handleAppVolumeSlider,
    handleAppMuteToggle,
    handleMasterVolumeSlider,
    handleMasterMuteToggle,
    masterLevel,
    mixerAppCount,
  } = useMixerPanel({
    open: mixerOpen,
    setOpen: setMixerOpen,
    setPortsOpen: setDevPortsOpen,
    isForeground,
    openOnAudioMode: flyoutMode === "audio",
    outputDeviceId: mixerOutputId,
  });
  const {
    devPorts,
    devPortsLoading,
    devPortsError,
    killingPortId,
    copiedPortId,
    devPortCount,
    loadDevPorts,
    toggleDevPorts,
    handleCopyPortUrl,
    handleOpenPortUrl,
    handleKillDevPort,
  } = useDevPortsPanel({
    open: devPortsOpen,
    setOpen: setDevPortsOpen,
    setMixerOpen,
    isForeground,
  });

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

  const applyFlyoutMode = useCallback((mode: unknown) => {
    if (
      mode === "audio" ||
      mode === "media" ||
      mode === "quotas" ||
      mode === "clock" ||
      mode === "peripherals" ||
      mode === "cpu" ||
      mode === "ram" ||
      mode === "gpu" ||
      mode === "network" ||
      mode === "brightness" ||
      mode === "transcripts" ||
      mode === "github" ||
      mode === "full"
    ) {
      setFlyoutMode(mode);
      if (mode === "audio") {
        setMixerOpen(true);
        setDevPortsOpen(false);
      }
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlistenMode: (() => void) | undefined;
    listen<string>("pulse://flyout-mode", event => {
      if (disposed) return;
      applyFlyoutMode(event.payload);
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
  }, [applyFlyoutMode]);

  // O evento `pulse://flyout-mode` é emitido antes do `show()`: na primeira
  // abertura (WebView2 ainda subindo) ou ao voltar do `TrySuspend`, o listener
  // pode não existir/estar congelado e o painel abria no modo padrão (Painel
  // rápido). Reler o modo no backend ao montar, ao voltar a ficar visível
  // (`visibilitychange`, sem depender de IPC) e ao ganhar primeiro plano fecha
  // esse buraco.
  useEffect(() => {
    let disposed = false;
    const syncPopupMode = () => {
      void Promise.resolve(invoke<string>("get_shell_popup_mode"))
        .then(mode => {
          if (!disposed) applyFlyoutMode(mode);
        })
        .catch(() => undefined);
    };
    if (isForeground !== false) syncPopupMode();
    const handleVisibility = () => {
      if (document.visibilityState === "visible") syncPopupMode();
    };
    document.addEventListener("visibilitychange", handleVisibility);
    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", handleVisibility);
    };
  }, [isForeground, applyFlyoutMode]);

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
      const hasMeasured = newProviders.some(hasMeasuredQuota);
      setSubscriptionProviders(prev => {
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
      setQuotaRefreshMissed(!hasMeasured);
    }
    if (scanStatus) {
      setSubscriptionScanStatus(scanStatus);
    }
  };

  const loadData = async () => {
    try {
      const result = await invoke<SystemOverview>("get_system_overview", {
        topProcesses: FLYOUT_PROCESS_LIMIT,
        includeIcons: false,
      });
      if (result && Array.isArray(result.topProcesses)) {
        setOverview(previous => ({
          ...result,
          topProcesses: result.topProcesses.length > 0 ? result.topProcesses : (previous?.topProcesses ?? []),
        }));
        setOverviewFailures(0);
        setOverviewUpdatedAt(Date.now());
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
      // Falha do overview não apaga os valores anteriores nem a tela: o poll
      // continua e, após OVERVIEW_FAILURE_THRESHOLD ciclos, o painel declara a
      // telemetria indisponível com horário da última leitura boa e retry.
      setOverviewFailures(failures => failures + 1);
    }
  };

  useEffect(() => {
    if (isForeground !== true) return;

    void loadData();
    const timer = window.setInterval(() => void loadData(), TELEMETRY_POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [isForeground]);

  // Retry manual limpa o contador: se falhar de novo, volta a "conectando" e
  // só declara indisponível depois de outro ciclo completo de 3 falhas.
  const retryOverview = () => {
    setOverviewFailures(0);
    void loadData();
  };

  // Temperaturas em streaming adiado: a primeira leitura só parte 1,2 s após
  // abrir (caminho crítico limpo: overview + áudio), depois a cada 15 s.
  useEffect(() => {
    if (isForeground !== true) return;
    let disposed = false;
    let thermalInFlight = false;
    const timers: number[] = [];
    const loadThermal = async () => {
      if (thermalInFlight) return;
      thermalInFlight = true;
      try {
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
        if (disposed) return;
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
        if (disposed) return;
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
      } finally {
        thermalInFlight = false;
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
  const telemetryOffline = overviewFailures >= OVERVIEW_FAILURE_THRESHOLD;
  const overviewLastReadLabel = overviewUpdatedAt
    ? new Date(overviewUpdatedAt).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })
    : "";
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
  // Cards retidos de uma consulta que não mediu nada: o número na tela é da
  // amostra anterior, então leva a idade dela em vez de passar por atual.
  const quotaStale = quotaRefreshMissed && hasQuotaResult;
  const quotaStaleAgeMs = quotaStale ? quotaSampleAgeMs(visibleQuotaProviders) : null;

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
                    ? "REDE · CONEXÕES E APLICATIVOS"
                    : flyoutMode === "brightness"
                      ? "BRILHO DA TELA"
                      : flyoutMode === "media"
                        ? "TOCADOR DE MÍDIA"
                        : flyoutMode === "transcripts"
                          ? "TRANSCRIÇÕES RECENTES"
                          : flyoutMode === "github"
                            ? "GITHUB"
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
              aria-label={telemetryOffline ? "Telemetria local indisponível" : !overview ? "Conectando à telemetria local" : isQuotaRefreshing ? "Atualizando cotas de IA" : undefined}
              title={telemetryOffline ? "Telemetria local indisponível" : !overview ? "Conectando à telemetria local…" : isQuotaRefreshing ? "Atualizando cotas de IA…" : undefined}
            >
              <PulseMark animated={(!overview && !telemetryOffline) || isQuotaRefreshing} />
            </span>
            <div>
              <h2>Pulse</h2>
              <div className="flyout-brand-sub">
                <p>{flyoutSubtitle}</p>
                {!overview && !telemetryOffline && flyoutMode === "full" && <span className="flyout-loading-tag">CONECTANDO</span>}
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

        {telemetryOffline && flyoutMode === "full" && (
          <div className="flyout-telemetry-offline" role="status">
            <span className="flyout-telemetry-offline-text">
              Telemetria local indisponível
              {overviewLastReadLabel ? ` · última leitura às ${overviewLastReadLabel}` : ""}
            </span>
            <button type="button" className="flyout-telemetry-retry" onClick={retryOverview}>
              Tentar novamente
            </button>
          </div>
        )}

        {flyoutMode === "clock" && (
          <Suspense fallback={<PulseLoading />}>
            <ShellClockPopup />
          </Suspense>
        )}

        {flyoutMode === "network" && hasShellNetworkPanel && <ShellNetworkPanel isForeground={isForeground} />}

        {flyoutMode === "brightness" && <ShellBrightnessPanel isForeground={isForeground} />}

        {flyoutMode === "media" && <ShellMediaPanel isForeground={isForeground} />}

        {flyoutMode === "transcripts" && <ShellTranscriptsPanel isForeground={isForeground} />}

        {flyoutMode === "github" && <ShellGithubPanel isForeground={isForeground} />}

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
          <FlyoutAudioSection
            pc={pc}
            showDevPortsSub={showDevPortsSub}
            mixerOutputId={mixerOutputId}
            audioDevices={audioDevices}
            audioBusy={audioBusy}
            audioError={audioError}
            changeAudioDevice={changeAudioDevice}
            mixer={mixer}
            mixerLoading={mixerLoading}
            mixerError={mixerError}
            mixerBusy={mixerBusy}
            masterLevel={masterLevel}
            mixerAppCount={mixerAppCount}
            loadMixer={loadMixer}
            toggleMixer={toggleMixer}
            handleAppVolumeSlider={handleAppVolumeSlider}
            handleAppMuteToggle={handleAppMuteToggle}
            handleMasterVolumeSlider={handleMasterVolumeSlider}
            handleMasterMuteToggle={handleMasterMuteToggle}
            mixerOpen={mixerOpen}
            legacyAudioError={legacyAudioError}
            setLegacyAudioError={setLegacyAudioError}
            devPorts={devPorts}
            devPortsLoading={devPortsLoading}
            devPortsError={devPortsError}
            devPortsOpen={devPortsOpen}
            devPortCount={devPortCount}
            killingPortId={killingPortId}
            copiedPortId={copiedPortId}
            loadDevPorts={loadDevPorts}
            toggleDevPorts={toggleDevPorts}
            handleCopyPortUrl={handleCopyPortUrl}
            handleOpenPortUrl={handleOpenPortUrl}
            handleKillDevPort={handleKillDevPort}
          />
        )}

        {showPeripheralsSection && flyoutMode === "peripherals" && (
          <section className="flyout-peripherals flyout-peripherals-dedicated" aria-label="Periféricos">
            <Suspense fallback={<PulseLoading />}>
              <PeripheralBattery compact isForeground={isForeground} />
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
              {quotaStale && (
                <span
                  className="flyout-quota-stale"
                  role="status"
                  title="A última consulta não trouxe cota medida; o número exibido é da amostra anterior"
                >
                  {quotaStaleAgeMs != null ? `desatualizado há ${formatCompactDuration(quotaStaleAgeMs)}` : "desatualizado"}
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
            ) : overviewProcesses.length ? (
              overviewProcesses.slice(0, FLYOUT_PROCESS_LIMIT).map((p, i) => (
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

        {!isResourcePanel && flyoutMode !== "brightness" && flyoutMode !== "media" && flyoutMode !== "github" && (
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
          <div
            ref={processConfirmRef}
            className="process-confirmation"
            role="dialog"
            aria-modal="true"
            aria-label="Confirmar encerramento do processo"
          >
            <DialogKeyboard
              target={processConfirmRef}
              onClose={() => {
                setProcessError("");
                setProcessToClose(null);
              }}
              busy={terminatingId != null}
              initialFocus={processCancelRef}
            />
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
              <button ref={processCancelRef} type="button" onClick={() => setProcessToClose(null)} disabled={terminatingId != null}>CANCELAR</button>
            </div>
          </div>
        )}
      </aside>
    </div>
  );
}
