import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  BatteryMedium,
  FlaskConical,
  GripVertical,
  MessageCircle,
  PanelBottom,
  Pin,
  PinOff,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  X,
  type LucideIcon,
} from "lucide-react";
import { type KeyboardEvent, useCallback, useEffect, useMemo, useState } from "react";
import { PeripheralBattery } from "./PeripheralBattery";
import {
  DEFAULT_BETA_FEATURES,
  TOP_BAR_WIDGET_CATALOG,
  type BetaFeaturesConfig,
  type DockAppCandidate,
  type DockStatus,
  type TopBarWidgetId,
  type WinKeyAdminState,
  type WinKeyAdminStatus,
} from "./betaFeatures";
import {
  quotaCreditsKey,
  quotaProviderAutoKey,
  quotaWindowKey,
  quotaWindowOptionLabel,
  quotaWindowOptionValue,
  type QuotaSelectionWindow,
} from "./quotaSelection";
import { formatUsd, planLabel } from "./subscriptionHelpers";
import { usePlatform } from "./platform";
import { isTopBarWidgetAvailable } from "./shellTopBarModel";
import { quantia } from "./appShared";
import "./BetaHub.css";

export {
  DEFAULT_BETA_FEATURES,
  TOP_BAR_WIDGET_CATALOG,
  type BetaFeaturesConfig,
  type DockAppCandidate,
  type DockStatus,
  type TopBarWidgetId,
} from "./betaFeatures";

type QuotaProviderPayload = {
  id: string;
  provider: string;
  plan?: string | null;
  status?: string;
  disabled?: boolean;
  windows?: QuotaSelectionWindow[];
  creditsRemaining?: number | null;
};

type QuotaProviderOption = {
  id: string;
  provider: string;
  plan: string | null;
  windows: QuotaSelectionWindow[];
  creditsRemaining: number | null;
};

function quotaOptionsFromPayload(
  payload: { providers?: QuotaProviderPayload[] } | null | undefined,
): QuotaProviderOption[] {
  const providers = Array.isArray(payload?.providers) ? payload.providers : [];
  return providers
    .filter(
      provider =>
        provider &&
        typeof provider.id === "string" &&
        typeof provider.provider === "string" &&
        provider.disabled !== true &&
        provider.status === "available",
    )
    .map(provider => ({
      id: provider.id,
      provider: provider.provider,
      plan: typeof provider.plan === "string" ? provider.plan : null,
      creditsRemaining:
        typeof provider.creditsRemaining === "number" && Number.isFinite(provider.creditsRemaining)
          ? provider.creditsRemaining
          : null,
      windows: (Array.isArray(provider.windows) ? provider.windows : [])
        .filter(window => window && (typeof window.id === "string" || typeof window.label === "string"))
        .map(window => ({
          id: typeof window.id === "string" ? window.id : "",
          label: typeof window.label === "string" ? window.label : "",
          windowMinutes:
            typeof window.windowMinutes === "number" && Number.isFinite(window.windowMinutes)
              ? window.windowMinutes
              : null,
          remainingPercent:
            typeof window.remainingPercent === "number" && Number.isFinite(window.remainingPercent)
              ? window.remainingPercent
              : null,
          resetsAtUnixSeconds:
            typeof window.resetsAtUnixSeconds === "number" &&
            Number.isFinite(window.resetsAtUnixSeconds)
              ? window.resetsAtUnixSeconds
              : null,
          unavailableReason:
            typeof window.unavailableReason === "string" ? window.unavailableReason : null,
        })),
    }))
    .filter(provider => provider.windows.length > 0 || provider.creditsRemaining != null);
}

function describeSelectedQuotaKey(
  key: string,
  providers: QuotaProviderOption[],
): { label: string; detail: string | null } {
  const sepIndex = key.indexOf("::");
  if (sepIndex <= 0) return { label: key, detail: null };
  const providerId = key.slice(0, sepIndex).trim();
  const selector = key.slice(sepIndex + 2).trim();
  const provider = providers.find(item => item.id.toLowerCase() === providerId.toLowerCase());
  const providerName = provider?.provider ?? providerId;

  if (selector === "auto" || selector === "*") {
    return {
      label: `${providerName} · Menor cota do provedor`,
      detail: planLabel(provider?.plan ?? null),
    };
  }
  if (selector === "credits") {
    return {
      label: `${providerName} · Saldo em dólares`,
      detail: provider?.creditsRemaining != null ? formatUsd(provider.creditsRemaining) : null,
    };
  }
  if (selector.startsWith("window::")) {
    const rawWindow = selector.slice("window::".length).trim();
    const wanted = rawWindow.toLowerCase();
    const win =
      provider?.windows.find(item => item.label.trim().toLowerCase() === wanted) ??
      provider?.windows.find(item => item.id.trim().toLowerCase() === wanted);
    if (win) {
      return {
        label: `${providerName} · ${quotaWindowOptionLabel(win)}`,
        detail: quotaWindowOptionValue(win),
      };
    }
    return {
      label: `${providerName} · ${rawWindow || "Janela"}`,
      detail: null,
    };
  }
  return { label: key, detail: null };
}

function reorderItems<T>(items: T[], fromIndex: number, toIndex: number): T[] {
  if (
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= items.length ||
    toIndex >= items.length ||
    fromIndex === toIndex
  ) {
    return items;
  }
  const next = [...items];
  const [moved] = next.splice(fromIndex, 1);
  next.splice(toIndex, 0, moved);
  return next;
}

function appDisplayNameFromPath(exePath: string): string {
  const trimmed = exePath.trim();
  if (trimmed.toLowerCase().startsWith("shell:appsfolder\\")) {
    const rawId = trimmed.slice("shell:appsfolder\\".length);
    const tail = rawId.split("!").pop() ?? rawId;
    return tail.split("_")[0] || rawId;
  }
  const normalized = trimmed.replace(/\//g, "\\");
  const file = normalized.split("\\").pop() ?? trimmed;
  return file.replace(/\.(exe|lnk|desktop)$/i, "") || trimmed;
}

/** Estado do atalho global do Runner no Linux (`launcher_trigger_status`). */
type RunnerTriggerStatus = {
  activeLabel: string | null;
  usingFallback: boolean;
  error: string | null;
  toggleCommand: string;
  platformNote: string | null;
};

export function runnerShortcutDescription(
  status: RunnerTriggerStatus | null,
  wanted: boolean,
): string {
  if (!wanted) return "Atalho padrão: Super+Espaço. Ative para registrá-lo.";
  if (status?.activeLabel) {
    return status.usingFallback
      ? `Super+Espaço já está em uso por outro programa; o Runner abre com ${status.activeLabel}.`
      : `Abre e fecha o Runner com ${status.activeLabel}. O toque isolado da tecla Super não é interceptado.`;
  }
  if (status?.error) {
    return `Não foi possível registrar o atalho global (${status.error}). Use o comando abaixo.`;
  }
  return "Atalho global (Super+Espaço): aguardando registro.";
}

type BetaTabId = "peripheral" | "dock" | "runner" | "assistant";

const BETA_TABS: { id: BetaTabId; label: string; fullLabel: string; Icon: LucideIcon }[] = [
  {
    id: "peripheral",
    label: "PERIFÉRICOS",
    fullLabel: "Bateria de Periféricos Conectados",
    Icon: BatteryMedium,
  },
  {
    id: "dock",
    label: "PULSE SHELL",
    fullLabel: "Pulse Shell: Barra Superior + Dock estilo macOS",
    Icon: PanelBottom,
  },
  {
    id: "runner",
    label: "PULSE RUNNER",
    fullLabel: "Pulse Runner (Launcher Rápido)",
    Icon: FlaskConical,
  },
  {
    id: "assistant",
    label: "ASSISTENTE",
    fullLabel: "Pulse Assistente (voz + OpenRouter + Obsidian)",
    Icon: MessageCircle,
  },
];

export function BetaHub({
  config,
  onConfigChange,
}: {
  config: BetaFeaturesConfig;
  onConfigChange: (next: BetaFeaturesConfig) => void;
}) {
  const [activeTab, setActiveTab] = useState<BetaTabId>("peripheral");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [dockStatus, setDockStatus] = useState<DockStatus | null>(null);
  const [winKeyAdmin, setWinKeyAdmin] = useState<WinKeyAdminState>("unsupported");
  const [candidates, setCandidates] = useState<DockAppCandidate[]>([]);
  const [loadingCandidates, setLoadingCandidates] = useState(false);
  const [quotaOptions, setQuotaOptions] = useState<QuotaProviderOption[]>([]);
  const [peripheralOptions, setPeripheralOptions] = useState<{ id: string; name: string }[]>([]);

  const [dragWidget, setDragWidget] = useState<TopBarWidgetId | null>(null);
  const [dragOverWidget, setDragOverWidget] = useState<TopBarWidgetId | null>(null);
  const [dragPinned, setDragPinned] = useState<string | null>(null);
  const [dragOverPinned, setDragOverPinned] = useState<string | null>(null);
  const [dragQuota, setDragQuota] = useState<string | null>(null);
  const [dragOverQuota, setDragOverQuota] = useState<string | null>(null);
  const [dragPeripheral, setDragPeripheral] = useState<string | null>(null);
  const [dragOverPeripheral, setDragOverPeripheral] = useState<string | null>(null);
  const platform = usePlatform();
  // Linux: Barra Superior + Dock em webview; "barra nativa" é o painel do KDE Plasma.
  // Fora do Windows e do Linux o Shell não existe (`topBarOnly` só cobre esse resto).
  const isLinux = platform.os === "linux";
  const topBarOnly = platform.os !== "windows" && !isLinux;
  const nativeBarName = isLinux ? "painel do KDE Plasma" : "barra do Windows";
  // Linux: o Runner abre por atalho global (XGrabKey), não pela tecla Windows.
  const [runnerTrigger, setRunnerTrigger] = useState<RunnerTriggerStatus | null>(null);

  const loadRunnerTrigger = useCallback(async () => {
    if (!isLinux) return;
    try {
      setRunnerTrigger(await invoke<RunnerTriggerStatus | null>("launcher_trigger_status"));
    } catch {
      setRunnerTrigger(null);
    }
  }, [isLinux]);

  useEffect(() => {
    void loadRunnerTrigger();
  }, [loadRunnerTrigger]);

  const loadWinKeyAdmin = useCallback(async (): Promise<WinKeyAdminState> => {
    if (isLinux) {
      setWinKeyAdmin("unsupported");
      return "unsupported";
    }
    try {
      const status = await invoke<WinKeyAdminStatus>("win_key_admin_status");
      setWinKeyAdmin(status.state);
      return status.state;
    } catch {
      setWinKeyAdmin("unsupported");
      return "unsupported";
    }
  }, [isLinux]);

  useEffect(() => {
    void loadWinKeyAdmin();
  }, [loadWinKeyAdmin]);

  // Instala/atualiza (um aviso do UAC) ou remove o processo da tecla elevado.
  const handleWinKeyAdmin = async (enable: boolean) => {
    setBusyKey("winKeyAdmin");
    setError(null);
    setStatusMessage(null);
    try {
      const status = await invoke<WinKeyAdminStatus>(
        enable ? "win_key_admin_enable" : "win_key_admin_disable",
      );
      setWinKeyAdmin(status.state);
      setStatusMessage(
        enable
          ? "Tecla Windows ativa também sobre janelas abertas como administrador."
          : "Modo administrador removido; janelas elevadas voltam a abrir o Iniciar.",
      );
    } catch (err) {
      setError(
        typeof err === "string" ? err : "Não foi possível alterar o modo administrador da tecla Windows.",
      );
      void loadWinKeyAdmin();
    } finally {
      setBusyKey(null);
    }
  };

  const loadDockStatus = useCallback(async () => {
    try {
      const status = await invoke<DockStatus>("get_dock_status");
      if (status && typeof status.supported === "boolean") {
        setDockStatus(status);
      }
    } catch {
      // Backend antigo ou indisponível nos testes
    }
  }, []);

  const loadCandidates = useCallback(async () => {
    setLoadingCandidates(true);
    try {
      const list = await invoke<DockAppCandidate[]>("list_dock_candidates");
      if (Array.isArray(list)) setCandidates(list);
    } catch {
      // Ignora em plataformas não suportadas
    } finally {
      setLoadingCandidates(false);
    }
  }, []);

  useEffect(() => {
    void loadDockStatus();
  }, [loadDockStatus, config.customDock]);

  useEffect(() => {
    if (config.customDock) {
      void loadCandidates();
    }
  }, [config.customDock, config.dockPinnedApps, loadCandidates]);

  useEffect(() => {
    let disposed = false;
    void Promise.resolve(
      invoke<{ providers?: QuotaProviderPayload[] }>("get_subscription_usage", {
        forceRefresh: false,
      }),
    )
      .then(res => {
        if (disposed) return;
        setQuotaOptions(quotaOptionsFromPayload(res));
      })
      .catch(() => undefined);

    if (config.peripheralBattery) {
      void Promise.resolve(
        invoke<{ devices?: { id: string; name: string; connected?: boolean }[] }>(
          "get_peripheral_batteries",
        ),
      )
        .then(snap => {
          if (disposed || !snap || !Array.isArray(snap.devices)) return;
          setPeripheralOptions(
            snap.devices
              .filter(d => d && typeof d.id === "string" && typeof d.name === "string")
              .map(d => ({ id: d.id, name: d.name })),
          );
        })
        .catch(() => undefined);
    } else {
      setPeripheralOptions([]);
    }
    return () => {
      disposed = true;
    };
  }, [config.peripheralBattery, config.customDock]);

  // Mantém as janelas disponíveis atualizadas sem exigir reabrir o BetaHub.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<{ providers?: QuotaProviderPayload[] }>(
      "pulse://subscription-usage-updated",
      event => {
        if (!disposed && event.payload) {
          setQuotaOptions(quotaOptionsFromPayload(event.payload));
        }
      },
    )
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
    listen<BetaFeaturesConfig>("pulse://beta-features-changed", event => {
      if (!disposed && event.payload) {
        onConfigChange(event.payload);
        void loadDockStatus();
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
  }, [loadDockStatus, onConfigChange]);

  const activeWidgetIds = useMemo(() => {
    const validIds = new Set(TOP_BAR_WIDGET_CATALOG.map(item => item.id));
    const source = Array.isArray(config.topBarWidgets)
      ? config.topBarWidgets
      : DEFAULT_BETA_FEATURES.topBarWidgets;
    const seen = new Set<TopBarWidgetId>();
    const ordered: TopBarWidgetId[] = [];
    for (const raw of source) {
      if (validIds.has(raw) && !seen.has(raw)) {
        seen.add(raw);
        ordered.push(raw);
      }
    }
    // Invariante: "tray" ("Ícones de outros apps") é sempre presente e reordenável.
    if (!seen.has("tray")) {
      const insertAt = ordered.findIndex(id => id === "volume" || id === "clock");
      if (insertAt >= 0) ordered.splice(insertAt, 0, "tray");
      else ordered.push("tray");
    }
    return ordered;
  }, [config.topBarWidgets]);

  const activeWidgets = useMemo(() => {
    const byId = new Map(TOP_BAR_WIDGET_CATALOG.map(item => [item.id, item]));
    return activeWidgetIds
      .map(id => byId.get(id))
      .filter((item): item is (typeof TOP_BAR_WIDGET_CATALOG)[number] => Boolean(item));
  }, [activeWidgetIds]);

  const inactiveWidgets = useMemo(() => {
    const activeSet = new Set(activeWidgetIds);
    return TOP_BAR_WIDGET_CATALOG.filter(
      item => !activeSet.has(item.id) && isTopBarWidgetAvailable(item.id, platform.os),
    );
  }, [activeWidgetIds, platform.os]);

  // Widgets exibidos na lista ordenável: no Linux some o `tray`, que continua
  // salvo na configuração (invariante do backend) mas não é desenhado.
  const displayedWidgets = useMemo(
    () => activeWidgets.filter(item => isTopBarWidgetAvailable(item.id, platform.os)),
    [activeWidgets, platform.os],
  );

  const pinnedEntries = useMemo(() => {
    const byLower = new Map(candidates.map(item => [item.exePath.toLowerCase(), item]));
    return config.dockPinnedApps.map(exePath => {
      const match = byLower.get(exePath.toLowerCase());
      return {
        exePath,
        name: match?.name ?? appDisplayNameFromPath(exePath),
        isRunning: match?.isRunning ?? false,
      };
    });
  }, [candidates, config.dockPinnedApps]);

  const unpinnedCandidates = useMemo(
    () => candidates.filter(app => !app.isPinned),
    [candidates],
  );

  const handleToggleFeature = async (
    feature: "peripheralBattery" | "customDock" | "pulseRunner" | "pulseRunnerWinKey" | "pulseAssistant",
    enabled: boolean,
  ) => {
    setBusyKey(feature);
    setError(null);
    setStatusMessage(null);
    try {
      const updated = await invoke<BetaFeaturesConfig>("set_beta_feature_enabled", {
        feature,
        enabled,
      });
      onConfigChange(updated);
      await loadDockStatus();
      if (feature === "customDock") {
        setStatusMessage(
          topBarOnly
            ? enabled
              ? "Barra Superior do Pulse Shell iniciada."
              : "Barra Superior do Pulse Shell encerrada e área do topo liberada."
            : isLinux
              ? enabled
                ? "Pulse Shell (Barra Superior + Dock) iniciado; o painel do KDE Plasma é ocultado quando houver Plasma."
                : "Pulse Shell encerrado e painel do KDE Plasma restaurado."
              : enabled
                ? "Pulse Shell (Barra Superior + Dock) iniciado e área útil reservada."
                : "Pulse Shell encerrado e barra de tarefas nativa do Windows restaurada.",
        );
      } else if (feature === "pulseAssistant") {
        setStatusMessage(
          enabled
            ? "Pulse Assistente ativado. Configure voz, modelo e privacidade no módulo Assistente do menu."
            : "Pulse Assistente desativado: atalho liberado e processo de voz encerrado.",
        );
      } else if (feature === "pulseRunner") {
        setStatusMessage(
          enabled
            ? isLinux
              ? "Pulse Runner ativado. Use o atalho global para abrir a busca rápida."
              : "Pulse Runner ativado. Pressione a tecla Windows para abrir a busca rápida."
            : isLinux
              ? "Pulse Runner desativado e atalho global liberado."
              : "Pulse Runner desativado e comportamento padrão da tecla Windows restaurado.",
        );
      }
      // Ao ligar a tecla Windows, pede uma única vez o administrador para que
      // ela funcione também sobre janelas elevadas (ex.: VS Code como admin).
      const winKeyOn = updated.pulseRunner && updated.pulseRunnerWinKey;
      if (feature === "pulseRunner" || feature === "pulseRunnerWinKey") {
        await loadRunnerTrigger();
      }
      if (!isLinux && enabled && winKeyOn && (feature === "pulseRunner" || feature === "pulseRunnerWinKey")) {
        const adminState = await loadWinKeyAdmin();
        if (adminState === "off") {
          await handleWinKeyAdmin(true);
        }
      }
    } catch (err) {
      setError(typeof err === "string" ? err : "Não foi possível alterar este recurso Beta.");
    } finally {
      setBusyKey(null);
    }
  };

  const handleDockPatch = async (
    key: string,
    patch: Partial<{
      dockAutoHide: boolean;
      dockHideNativeTaskbar: boolean;
      dockMagnification: boolean;
      dockIconSize: number;
      dockPinnedApps: string[];
      topBarWidgets: TopBarWidgetId[];
      topBarQuotaProviders: string[];
      topBarQuotaWindows: string[];
      topBarPeripheralDevices: string[];
    }>,
  ) => {
    setBusyKey(key);
    setError(null);
    setStatusMessage(null);
    try {
      const updated = await invoke<BetaFeaturesConfig>("update_dock_settings", { patch });
      onConfigChange(updated);
      await loadDockStatus();
    } catch (err) {
      setError(typeof err === "string" ? err : "Não foi possível atualizar a configuração da Dock.");
    } finally {
      setBusyKey(null);
    }
  };

  const handleTogglePin = async (exePath: string, currentlyPinned: boolean) => {
    const nextPinned = currentlyPinned
      ? config.dockPinnedApps.filter(p => p.toLowerCase() !== exePath.toLowerCase())
      : [...config.dockPinnedApps, exePath];
    await handleDockPatch(`pin:${exePath}`, { dockPinnedApps: nextPinned });
  };

  const handleMovePinned = async (fromIndex: number, toIndex: number) => {
    const nextPinned = reorderItems(config.dockPinnedApps, fromIndex, toIndex);
    if (nextPinned === config.dockPinnedApps) return;
    await handleDockPatch("reorder:pinned", { dockPinnedApps: nextPinned });
  };

  const handleToggleWidget = async (id: TopBarWidgetId, enabled: boolean) => {
    if (id === "tray") return;
    const nextWidgets = enabled
      ? activeWidgetIds.includes(id)
        ? activeWidgetIds
        : [...activeWidgetIds, id]
      : activeWidgetIds.filter(item => item !== id);
    await handleDockPatch(`widget:${id}`, { topBarWidgets: nextWidgets });
  };

  const handleMoveWidget = async (fromIndex: number, toIndex: number) => {
    const nextWidgets = reorderItems(activeWidgetIds, fromIndex, toIndex);
    if (nextWidgets === activeWidgetIds) return;
    await handleDockPatch("reorder:widgets", { topBarWidgets: nextWidgets });
  };

  /** Reordena pela lista exibida, que pode omitir widgets ocultos na plataforma. */
  const handleMoveDisplayedWidget = async (fromId: TopBarWidgetId, toId: TopBarWidgetId | undefined) => {
    if (!toId) return;
    await handleMoveWidget(activeWidgetIds.indexOf(fromId), activeWidgetIds.indexOf(toId));
  };

  // `topBarQuotaWindows` é a seleção granular atual. Quando ele ainda está
  // vazio, a seleção antiga por provedor é convertida em `provedor::auto`
  // para aparecer como "Menor cota do provedor" no seletor.
  const selectedQuotaKeys = useMemo(() => {
    const configured = config.topBarQuotaWindows ?? [];
    if (configured.length > 0) return configured;
    return (config.topBarQuotaProviders ?? []).map(quotaProviderAutoKey);
  }, [config.topBarQuotaWindows, config.topBarQuotaProviders]);
  const selectedPeripheralIds = useMemo(
    () => config.topBarPeripheralDevices ?? [],
    [config.topBarPeripheralDevices],
  );

  const selectedQuotaEntries = useMemo(
    () =>
      selectedQuotaKeys.map(key => ({
        key,
        ...describeSelectedQuotaKey(key, quotaOptions),
      })),
    [selectedQuotaKeys, quotaOptions],
  );

  const selectedPeripheralEntries = useMemo(() => {
    const byId = new Map(peripheralOptions.map(dev => [dev.id, dev.name]));
    return selectedPeripheralIds.map(id => ({
      id,
      name: byId.get(id) ?? id,
    }));
  }, [selectedPeripheralIds, peripheralOptions]);

  const handleToggleTopBarQuota = async (key: string) => {
    const exists = selectedQuotaKeys.includes(key);
    const next = exists
      ? selectedQuotaKeys.filter(item => item !== key)
      : [...selectedQuotaKeys, key];
    await handleDockPatch(`topbar-quota:${key}`, {
      topBarQuotaWindows: next,
      // A partir da primeira escolha granular, a seleção antiga por provedor
      // deixa de existir para não ressuscitar chips removidos.
      topBarQuotaProviders: [],
    });
  };

  const handleMoveTopBarQuota = async (fromIndex: number, toIndex: number) => {
    const next = reorderItems(selectedQuotaKeys, fromIndex, toIndex);
    if (next === selectedQuotaKeys) return;
    await handleDockPatch("reorder:topbar-quotas", {
      topBarQuotaWindows: next,
      topBarQuotaProviders: [],
    });
  };

  const handleToggleTopBarPeripheral = async (deviceId: string) => {
    const exists = selectedPeripheralIds.includes(deviceId);
    const next = exists
      ? selectedPeripheralIds.filter(id => id !== deviceId)
      : [...selectedPeripheralIds, deviceId];
    await handleDockPatch(`topbar-periph:${deviceId}`, { topBarPeripheralDevices: next });
  };

  const handleMoveTopBarPeripheral = async (fromIndex: number, toIndex: number) => {
    const next = reorderItems(selectedPeripheralIds, fromIndex, toIndex);
    if (next === selectedPeripheralIds) return;
    await handleDockPatch("reorder:topbar-peripherals", { topBarPeripheralDevices: next });
  };

  const handleRestoreTaskbar = async () => {
    setBusyKey("restore");
    setError(null);
    try {
      const status = await invoke<DockStatus>("restore_windows_taskbar");
      setDockStatus(status);
      onConfigChange({
        ...config,
        customDock: false,
        dockHideNativeTaskbar: false,
      });
      setStatusMessage(
        isLinux
          ? "Painel do KDE Plasma restaurado e Pulse Shell desativado."
          : "Barra de tarefas nativa do Windows restaurada e Pulse Shell desativado.",
      );
    } catch (err) {
      setError(typeof err === "string" ? err : `Falha ao restaurar a ${nativeBarName}.`);
    } finally {
      setBusyKey(null);
    }
  };

  const dockSupported = dockStatus?.supported ?? true;
  const dockAvailable = !topBarOnly && dockStatus?.dockAvailable !== false;

  const tabEnabled: Record<BetaTabId, boolean> = {
    peripheral: config.peripheralBattery,
    dock: config.customDock,
    runner: config.pulseRunner,
    assistant: config.pulseAssistant,
  };

  const handleTabKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const currentIndex = BETA_TABS.findIndex(tab => tab.id === activeTab);
    let nextIndex: number | null = null;
    if (event.key === "ArrowRight") nextIndex = (currentIndex + 1) % BETA_TABS.length;
    else if (event.key === "ArrowLeft")
      nextIndex = (currentIndex - 1 + BETA_TABS.length) % BETA_TABS.length;
    else if (event.key === "Home") nextIndex = 0;
    else if (event.key === "End") nextIndex = BETA_TABS.length - 1;
    if (nextIndex == null) return;
    event.preventDefault();
    const nextId = BETA_TABS[nextIndex].id;
    setActiveTab(nextId);
    document.getElementById(`beta-tab-${nextId}`)?.focus();
  };

  return (
    <section className="beta-hub" aria-label="Central de Recursos Beta">
      <div className="beta-intro-banner">
        <FlaskConical size={16} aria-hidden="true" />
        <div>
          <strong>Módulos experimentais (opt-in)</strong>
          <p>
            Cada recurso abaixo nasce desligado e consome zero CPU/memória enquanto inativo. Você
            pode ativar ou desligar a qualquer momento sem alterar arquivos do sistema.
          </p>
        </div>
      </div>

      {error && (
        <div className="beta-alert beta-alert-error" role="alert">
          <AlertTriangle size={15} aria-hidden="true" />
          <span>{error}</span>
        </div>
      )}
      {statusMessage && (
        <div className="beta-alert beta-alert-ok" role="status">
          <ShieldCheck size={15} aria-hidden="true" />
          <span>{statusMessage}</span>
        </div>
      )}

      <nav
        className="storage-tabs-bar beta-tabs-bar"
        role="tablist"
        aria-label="Módulos de Recursos Beta"
        onKeyDown={handleTabKeyDown}
      >
        {BETA_TABS.map(tab => {
          const active = activeTab === tab.id;
          const enabled = tabEnabled[tab.id];
          return (
            <button
              key={tab.id}
              id={`beta-tab-${tab.id}`}
              type="button"
              role="tab"
              aria-selected={active}
              aria-controls={`beta-panel-${tab.id}`}
              tabIndex={active ? 0 : -1}
              title={tab.id === "dock" && topBarOnly ? "Pulse Shell: Barra Superior estilo macOS" : tab.fullLabel}
              className={`storage-tab-btn beta-tab-btn ${active ? "active" : ""}`}
              onClick={() => setActiveTab(tab.id)}
            >
              <tab.Icon size={14} aria-hidden="true" />
              <span>{tab.label}</span>
              <span className={`beta-tab-state ${enabled ? "is-on" : ""}`}>
                {enabled ? "ATIVO" : "INATIVO"}
              </span>
            </button>
          );
        })}
      </nav>

      {/* ---------------- Módulo Beta 1: Bateria de Periféricos ---------------- */}
      {activeTab === "peripheral" && (
        <div
          role="tabpanel"
          id="beta-panel-peripheral"
          aria-labelledby="beta-tab-peripheral"
          className="beta-panel"
        >
          <article className="beta-card" aria-labelledby="beta-peripheral-title">
            <header className="beta-card-header">
              <div className="beta-card-identity">
                <span className="beta-card-icon">
                  <BatteryMedium size={18} aria-hidden="true" />
                </span>
                <div>
                  <div className="beta-title-row">
                    <h3 id="beta-peripheral-title">Bateria de Periféricos Conectados</h3>
                    <span className="beta-badge">BETA · FASE 1</span>
                  </div>
                  <p>
                    Lê o percentual real de mouse, teclado, fones Bluetooth/BLE e controles Xbox sem
                    softwares pesados de fabricante — também aparece no Painel Rápido do Tray.
                  </p>
                </div>
              </div>
              <label className="beta-switch">
                <input
                  type="checkbox"
                  aria-label="Ativar monitor de bateria de periféricos"
                  checked={config.peripheralBattery}
                  disabled={busyKey === "peripheralBattery"}
                  onChange={e => void handleToggleFeature("peripheralBattery", e.target.checked)}
                />
                <span>{config.peripheralBattery ? "ATIVADO" : "DESATIVADO"}</span>
              </label>
            </header>

            {config.peripheralBattery && (
              <div className="beta-card-body">
                <PeripheralBattery />
              </div>
            )}
          </article>
        </div>
      )}

      {/* ---------------- Módulo Beta 2: Pulse Shell (Barra Superior + Dock estilo macOS) ---------------- */}
      {activeTab === "dock" && (
        <div
          role="tabpanel"
          id="beta-panel-dock"
          aria-labelledby="beta-tab-dock"
          className="beta-panel"
        >
          <article className="beta-card" aria-labelledby="beta-dock-title">
            <header className="beta-card-header">
              <div className="beta-card-identity">
                <span className="beta-card-icon">
                  <PanelBottom size={18} aria-hidden="true" />
                </span>
                <div>
                  <div className="beta-title-row">
                    <h3 id="beta-dock-title">
                      {topBarOnly
                        ? "Pulse Shell: Barra Superior estilo macOS"
                        : "Pulse Shell: Barra Superior + Dock estilo macOS"}
                    </h3>
                    <span className="beta-badge">{isLinux ? "BETA · LINUX" : "BETA · WINDOWS"}</span>
                  </div>
                  {isLinux ? (
                    <p>
                      Adiciona uma Barra Superior com a marca do Pulse e widgets fixados (CPU, RAM,
                      GPU, rede, periféricos, cotas de IA, volume e relógio) e uma Dock inferior com
                      apps fixados e janelas abertas, no monitor principal. No X11 as duas reservam a
                      área da tela; no KDE Plasma o painel nativo é ocultado e restaurado ao desligar.
                    </p>
                  ) : topBarOnly ? (
                    <p>
                      Adiciona uma Barra Superior com a marca do Pulse e widgets fixados no topo do
                      monitor principal.
                    </p>
                  ) : (
                    <p>
                      Substitui a barra de tarefas do Windows automaticamente por uma Barra Superior com
                      bandeja e widgets fixados + Dock flutuante em Rust + Direct2D, reservando a área
                      útil da tela e mantendo watchdog reversível de restauração.
                    </p>
                  )}
                </div>
              </div>
              <label className="beta-switch">
                <input
                  type="checkbox"
                  aria-label={
                    isLinux
                      ? "Ativar Pulse Shell (Barra Superior + Dock)"
                      : topBarOnly
                        ? "Ativar Barra Superior do Pulse Shell"
                        : "Ativar Dock estilo macOS"
                  }
                  checked={config.customDock}
                  disabled={!dockSupported || busyKey === "customDock"}
                  onChange={e => void handleToggleFeature("customDock", e.target.checked)}
                />
                <span>{config.customDock ? "ATIVADA" : "DESATIVADA"}</span>
              </label>
            </header>

            <div className="beta-card-body">
              {!dockSupported ? (
                <p className="beta-unavailable" role="status">
                  {dockStatus?.unavailableReason ??
                    "A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11."}
                </p>
              ) : (
                <>
                  <div className="beta-dock-telemetry">
                    <span className={`beta-status-chip ${dockStatus?.running ? "is-on" : ""}`}>
                      {dockStatus?.running ? (dockAvailable ? "DOCK ATIVA" : "BARRA ATIVA") : "INATIVA"}
                    </span>
                    <span className="beta-status-chip">MOTOR: {dockStatus?.engine ?? "Win32 + Direct2D"}</span>
                    {dockStatus?.running && dockAvailable && (
                      <span className="beta-status-chip">
                        {dockStatus.itemCount} {dockStatus.itemCount === 1 ? "ITEM" : "ITENS"}
                      </span>
                    )}
                    {dockStatus?.watchdogActive && (
                      <span className="beta-status-chip is-on">WATCHDOG ATIVO</span>
                    )}
                    {dockStatus?.nativeTaskbarHidden && (
                      <span className="beta-status-chip is-warn">
                        {isLinux ? "PAINEL DO PLASMA OCULTO" : "TASKBAR NATIVA OCULTA"}
                      </span>
                    )}
                  </div>

                  {dockStatus?.lastError && (
                    <p className="beta-alert beta-alert-error" role="alert">
                      <AlertTriangle size={14} aria-hidden="true" />
                      <span>{dockStatus.lastError}</span>
                    </p>
                  )}

                  {dockStatus?.platformNote && (
                    <p className="beta-dock-hint" role="note">
                      {dockStatus.platformNote}
                    </p>
                  )}

                  {/* Opções da Dock e da barra nativa: só no Windows. */}
                  {dockAvailable && (<>
                  <div className="beta-dock-controls">
                    <label className="beta-option-row">
                      <div>
                        <strong>Auto-ocultar Dock</strong>
                        <span>
                          Recolhe a Dock quando não estiver em uso e libera a área inferior da tela;
                          revela ao encostar na borda inferior.
                        </span>
                      </div>
                      <input
                        type="checkbox"
                        aria-label="Auto-ocultar Dock"
                        checked={config.dockAutoHide}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockAutoHide", { dockAutoHide: e.target.checked })
                        }
                      />
                    </label>

                    {isLinux && (
                      <label className="beta-option-row">
                        <div>
                          <strong>Ocultar os painéis do KDE Plasma</strong>
                          <span>
                            Ligado por padrão com o Shell. Encolhe todos os painéis do Plasma para a
                            espessura mínima (~10 px) enquanto o Shell está ativo, liberando a área da tela.
                            Se algo não funcionar no seu ambiente, desmarque esta opção, use &quot;Restaurar
                            painel do Plasma agora&quot; ou feche o Pulse (o painel volta sozinho, inclusive
                            após uma queda).
                          </span>
                        </div>
                        <input
                          type="checkbox"
                          aria-label="Ocultar o painel do KDE Plasma"
                          checked={config.dockHideNativeTaskbar}
                          disabled={!config.customDock || busyKey != null}
                          onChange={e =>
                            void handleDockPatch("dockHideNativeTaskbar", {
                              dockHideNativeTaskbar: e.target.checked,
                            })
                          }
                        />
                      </label>
                    )}

                    <label className="beta-option-row">
                      <div>
                        <strong>Ampliação de ícones (efeito macOS)</strong>
                        <span>Aumenta suavemente os ícones próximos ao cursor.</span>
                      </div>
                      <input
                        type="checkbox"
                        aria-label="Ampliação de ícones na Dock"
                        checked={config.dockMagnification}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockMagnification", {
                            dockMagnification: e.target.checked,
                          })
                        }
                      />
                    </label>

                    <div className="beta-slider-row">
                      <div className="beta-slider-label">
                        <strong>Tamanho base dos ícones</strong>
                        <span>{config.dockIconSize} px</span>
                      </div>
                      <input
                        type="range"
                        min={32}
                        max={64}
                        step={2}
                        aria-label="Tamanho base dos ícones da Dock"
                        value={config.dockIconSize}
                        disabled={!config.customDock || busyKey != null}
                        onChange={e =>
                          void handleDockPatch("dockIconSize", {
                            dockIconSize: Number(e.target.value),
                          })
                        }
                      />
                    </div>
                  </div>

                  <div className="beta-dock-actions">
                    <button
                      type="button"
                      className="beta-btn-emergency"
                      disabled={busyKey === "restore"}
                      onClick={() => void handleRestoreTaskbar()}
                    >
                      <RotateCcw size={14} aria-hidden="true" />
                      {isLinux ? "Restaurar painel do Plasma agora" : "Restaurar barra do Windows agora"}
                    </button>
                    <span className="beta-dock-hint">
                      {isLinux
                        ? "Ativar o Pulse Shell oculta os painéis do KDE Plasma (desmarque a opção acima para mantê-los); ao desmarcá-la, ao sair do Pulse ou em caso de queda o painel original é restaurado."
                        : "Ativar o Pulse Shell oculta a barra do Windows automaticamente; ao desligar ou em caso de queda, o watchdog restaura a barra e a área útil."}
                    </span>
                  </div>
                  </>)}

                  {/* ---------------- Widgets fixados da Barra Superior ---------------- */}
                  <div className="beta-pinned-section">
                    <div className="beta-pinned-head">
                      <h4>Barra Superior — Widgets Fixados</h4>
                      <span className="beta-section-meta">Arraste ou use ↑ / ↓ para ordenar</span>
                    </div>

                    {displayedWidgets.length === 0 ? (
                      <p className="beta-unavailable">
                        Nenhum widget fixado na Barra Superior. Marque qualquer item abaixo para fixar.
                      </p>
                    ) : (
                      <ul className="beta-order-list" aria-label="Widgets ativos na Barra Superior">
                        {displayedWidgets.map((widget, index) => (
                          <li
                            key={widget.id}
                            draggable={busyKey == null}
                            onDragStart={() => setDragWidget(widget.id)}
                            onDragOver={e => {
                              e.preventDefault();
                              if (dragWidget && dragWidget !== widget.id) {
                                setDragOverWidget(widget.id);
                              }
                            }}
                            onDragLeave={() => {
                              if (dragOverWidget === widget.id) setDragOverWidget(null);
                            }}
                            onDrop={e => {
                              e.preventDefault();
                              const fromIdx = dragWidget ? activeWidgetIds.indexOf(dragWidget) : -1;
                              const toIdx = activeWidgetIds.indexOf(widget.id);
                              setDragWidget(null);
                              setDragOverWidget(null);
                              if (fromIdx >= 0 && fromIdx !== toIdx) {
                                void handleMoveWidget(fromIdx, toIdx);
                              }
                            }}
                            onDragEnd={() => {
                              setDragWidget(null);
                              setDragOverWidget(null);
                            }}
                            className={`beta-order-row ${
                              dragWidget === widget.id ? "is-dragging" : ""
                            } ${dragOverWidget === widget.id ? "is-drag-over" : ""}`}
                          >
                            <div className="beta-order-main">
                              <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                              {widget.locked ? (
                                <span
                                  className="beta-status-chip"
                                  title="Sempre presente na Barra Superior; arraste ou use ↑ / ↓ para posicionar."
                                >
                                  FIXO
                                </span>
                              ) : (
                                <input
                                  type="checkbox"
                                  className="beta-row-check"
                                  aria-label={`Exibir widget ${widget.label} na Barra Superior`}
                                  checked
                                  disabled={busyKey != null}
                                  onChange={e => void handleToggleWidget(widget.id, e.target.checked)}
                                />
                              )}
                              <div className="beta-candidate-info">
                                <strong>{widget.label}</strong>
                                <span>{widget.description}</span>
                              </div>
                            </div>
                            <div className="beta-order-actions">
                              <button
                                type="button"
                                className="beta-move-btn"
                                aria-label={`Mover widget ${widget.label} para cima`}
                                disabled={index === 0 || busyKey != null}
                                onClick={() =>
                                  void handleMoveDisplayedWidget(widget.id, displayedWidgets[index - 1]?.id)
                                }
                              >
                                <ArrowUp size={13} aria-hidden="true" />
                              </button>
                              <button
                                type="button"
                                className="beta-move-btn"
                                aria-label={`Mover widget ${widget.label} para baixo`}
                                disabled={index === displayedWidgets.length - 1 || busyKey != null}
                                onClick={() =>
                                  void handleMoveDisplayedWidget(widget.id, displayedWidgets[index + 1]?.id)
                                }
                              >
                                <ArrowDown size={13} aria-hidden="true" />
                              </button>
                            </div>
                          </li>
                        ))}
                      </ul>
                    )}

                    {inactiveWidgets.length > 0 && (
                      <ul className="beta-order-list beta-order-list-inactive" aria-label="Widgets disponíveis para a Barra Superior">
                        {inactiveWidgets.map(widget => (
                          <li key={widget.id} className="beta-order-row is-inactive">
                            <div className="beta-order-main">
                              <input
                                type="checkbox"
                                className="beta-row-check"
                                aria-label={`Exibir widget ${widget.label} na Barra Superior`}
                                checked={false}
                                disabled={busyKey != null}
                                onChange={e => void handleToggleWidget(widget.id, e.target.checked)}
                              />
                              <div className="beta-candidate-info">
                                <strong>{widget.label}</strong>
                                <span>{widget.description}</span>
                              </div>
                            </div>
                          </li>
                        ))}
                      </ul>
                    )}

                    {activeWidgetIds.includes("quotas") &&
                      (quotaOptions.length > 0 || selectedQuotaEntries.length > 0) && (
                      <div className="beta-subpicker" role="group" aria-label="Cotas de IA exibidas na Barra Superior">
                        <div className="beta-subpicker-head">
                          <strong>Cotas de IA fixas na Barra Superior</strong>
                          <span>
                            {selectedQuotaKeys.length === 0
                              ? "Automático (menor cota restante)"
                              : quantia(selectedQuotaKeys.length, "cota fixada", "cotas fixadas")}
                          </span>
                        </div>
                        <p className="beta-subpicker-hint">
                          Marque uma ou mais janelas. Cada seleção vira um chip com provedor,
                          duração da janela e percentual restante.
                        </p>
                        {selectedQuotaEntries.length > 0 && (
                          <div className="beta-suborder">
                            <div className="beta-suborder-head">
                              <span>Ordem na Barra Superior</span>
                              <span className="beta-section-meta">Arraste ou use ↑ / ↓ para ordenar</span>
                            </div>
                            <ul
                              className="beta-order-list beta-suborder-list"
                              aria-label="Ordem das cotas de IA na Barra Superior"
                            >
                              {selectedQuotaEntries.map((entry, index) => (
                                <li
                                  key={entry.key}
                                  draggable={busyKey == null}
                                  onDragStart={() => setDragQuota(entry.key)}
                                  onDragOver={e => {
                                    e.preventDefault();
                                    if (dragQuota && dragQuota !== entry.key) {
                                      setDragOverQuota(entry.key);
                                    }
                                  }}
                                  onDragLeave={() => {
                                    if (dragOverQuota === entry.key) setDragOverQuota(null);
                                  }}
                                  onDrop={e => {
                                    e.preventDefault();
                                    const fromIdx = dragQuota ? selectedQuotaKeys.indexOf(dragQuota) : -1;
                                    const toIdx = index;
                                    setDragQuota(null);
                                    setDragOverQuota(null);
                                    if (fromIdx >= 0 && fromIdx !== toIdx) {
                                      void handleMoveTopBarQuota(fromIdx, toIdx);
                                    }
                                  }}
                                  onDragEnd={() => {
                                    setDragQuota(null);
                                    setDragOverQuota(null);
                                  }}
                                  className={`beta-order-row beta-suborder-row ${
                                    dragQuota === entry.key ? "is-dragging" : ""
                                  } ${dragOverQuota === entry.key ? "is-drag-over" : ""}`}
                                >
                                  <div className="beta-order-main">
                                    <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                                    <span className="beta-suborder-index">{index + 1}</span>
                                    <div className="beta-suborder-label">
                                      <strong>{entry.label}</strong>
                                      {entry.detail && <span>{entry.detail}</span>}
                                    </div>
                                  </div>
                                  <div className="beta-order-actions">
                                    <button
                                      type="button"
                                      className="beta-move-btn"
                                      aria-label={`Mover cota ${entry.label} para cima`}
                                      disabled={index === 0 || busyKey != null}
                                      onClick={() => void handleMoveTopBarQuota(index, index - 1)}
                                    >
                                      <ArrowUp size={13} aria-hidden="true" />
                                    </button>
                                    <button
                                      type="button"
                                      className="beta-move-btn"
                                      aria-label={`Mover cota ${entry.label} para baixo`}
                                      disabled={index === selectedQuotaEntries.length - 1 || busyKey != null}
                                      onClick={() => void handleMoveTopBarQuota(index, index + 1)}
                                    >
                                      <ArrowDown size={13} aria-hidden="true" />
                                    </button>
                                    <button
                                      type="button"
                                      className="beta-move-btn is-remove"
                                      aria-label={`Remover cota ${entry.label} da Barra Superior`}
                                      disabled={busyKey != null}
                                      onClick={() => void handleToggleTopBarQuota(entry.key)}
                                    >
                                      <X size={13} aria-hidden="true" />
                                    </button>
                                  </div>
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                        {quotaOptions.map(provider => {
                          const plan = planLabel(provider.plan);
                          const autoKey = quotaProviderAutoKey(provider.id);
                          const autoActive = selectedQuotaKeys.includes(autoKey);
                          return (
                            <div className="beta-quota-group" key={provider.id}>
                              <div className="beta-quota-group-head">
                                <strong>{provider.provider}</strong>
                                {plan && <span>{plan}</span>}
                              </div>
                              <div className="beta-chip-list">
                                {provider.windows.length > 0 && (
                                  <button
                                    type="button"
                                    className={`beta-chip-toggle${autoActive ? " is-active" : ""}`}
                                    aria-pressed={autoActive}
                                    aria-label={`Fixar a menor cota de ${provider.provider} na Barra Superior`}
                                    title="Mostra a janela com a menor cota restante deste provedor."
                                    disabled={busyKey != null}
                                    onClick={() => void handleToggleTopBarQuota(autoKey)}
                                  >
                                    Menor cota do provedor
                                  </button>
                                )}
                                {provider.windows.map(window => {
                                  const key = quotaWindowKey(provider.id, window);
                                  const active = selectedQuotaKeys.includes(key);
                                  const value = quotaWindowOptionValue(window);
                                  return (
                                    <button
                                      key={key}
                                      type="button"
                                      className={`beta-chip-toggle${active ? " is-active" : ""}`}
                                      aria-pressed={active}
                                      aria-label={`Fixar ${provider.provider} · ${window.label} na Barra Superior`}
                                      title={`${provider.provider} · ${window.label} — ${value}${
                                        window.unavailableReason ? `\n${window.unavailableReason}` : ""
                                      }`}
                                      disabled={busyKey != null}
                                      onClick={() => void handleToggleTopBarQuota(key)}
                                    >
                                      {quotaWindowOptionLabel(window)} · {value}
                                    </button>
                                  );
                                })}
                                {provider.creditsRemaining != null && (
                                  <button
                                    type="button"
                                    className={`beta-chip-toggle${
                                      selectedQuotaKeys.includes(quotaCreditsKey(provider.id))
                                        ? " is-active"
                                        : ""
                                    }`}
                                    aria-pressed={selectedQuotaKeys.includes(quotaCreditsKey(provider.id))}
                                    aria-label={`Fixar saldo de ${provider.provider} na Barra Superior`}
                                    disabled={busyKey != null}
                                    onClick={() => void handleToggleTopBarQuota(quotaCreditsKey(provider.id))}
                                  >
                                    Saldo em dólares · {formatUsd(provider.creditsRemaining)}
                                  </button>
                                )}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}

                    {config.peripheralBattery &&
                      activeWidgetIds.includes("peripherals") &&
                      (peripheralOptions.length > 0 || selectedPeripheralEntries.length > 0) && (
                        <div className="beta-subpicker" role="group" aria-label="Periféricos exibidos na Barra Superior">
                          <div className="beta-subpicker-head">
                            <strong>Baterias de periféricos fixas na Barra Superior</strong>
                            <span>
                              {selectedPeripheralIds.length === 0
                                ? "Automático (menor bateria)"
                                : quantia(selectedPeripheralIds.length, "selecionado", "selecionados")}
                            </span>
                          </div>
                          {selectedPeripheralEntries.length > 0 && (
                            <div className="beta-suborder">
                              <div className="beta-suborder-head">
                                <span>Ordem na Barra Superior</span>
                                <span className="beta-section-meta">Arraste ou use ↑ / ↓ para ordenar</span>
                              </div>
                              <ul
                                className="beta-order-list beta-suborder-list"
                                aria-label="Ordem dos periféricos na Barra Superior"
                              >
                                {selectedPeripheralEntries.map((dev, index) => (
                                  <li
                                    key={dev.id}
                                    draggable={busyKey == null}
                                    onDragStart={() => setDragPeripheral(dev.id)}
                                    onDragOver={e => {
                                      e.preventDefault();
                                      if (dragPeripheral && dragPeripheral !== dev.id) {
                                        setDragOverPeripheral(dev.id);
                                      }
                                    }}
                                    onDragLeave={() => {
                                      if (dragOverPeripheral === dev.id) setDragOverPeripheral(null);
                                    }}
                                    onDrop={e => {
                                      e.preventDefault();
                                      const fromIdx = dragPeripheral
                                        ? selectedPeripheralIds.indexOf(dragPeripheral)
                                        : -1;
                                      const toIdx = index;
                                      setDragPeripheral(null);
                                      setDragOverPeripheral(null);
                                      if (fromIdx >= 0 && fromIdx !== toIdx) {
                                        void handleMoveTopBarPeripheral(fromIdx, toIdx);
                                      }
                                    }}
                                    onDragEnd={() => {
                                      setDragPeripheral(null);
                                      setDragOverPeripheral(null);
                                    }}
                                    className={`beta-order-row beta-suborder-row ${
                                      dragPeripheral === dev.id ? "is-dragging" : ""
                                    } ${dragOverPeripheral === dev.id ? "is-drag-over" : ""}`}
                                  >
                                    <div className="beta-order-main">
                                      <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                                      <span className="beta-suborder-index">{index + 1}</span>
                                      <div className="beta-suborder-label">
                                        <strong>{dev.name}</strong>
                                      </div>
                                    </div>
                                    <div className="beta-order-actions">
                                      <button
                                        type="button"
                                        className="beta-move-btn"
                                        aria-label={`Mover periférico ${dev.name} para cima`}
                                        disabled={index === 0 || busyKey != null}
                                        onClick={() => void handleMoveTopBarPeripheral(index, index - 1)}
                                      >
                                        <ArrowUp size={13} aria-hidden="true" />
                                      </button>
                                      <button
                                        type="button"
                                        className="beta-move-btn"
                                        aria-label={`Mover periférico ${dev.name} para baixo`}
                                        disabled={index === selectedPeripheralEntries.length - 1 || busyKey != null}
                                        onClick={() => void handleMoveTopBarPeripheral(index, index + 1)}
                                      >
                                        <ArrowDown size={13} aria-hidden="true" />
                                      </button>
                                      <button
                                        type="button"
                                        className="beta-move-btn is-remove"
                                        aria-label={`Remover periférico ${dev.name} da Barra Superior`}
                                        disabled={busyKey != null}
                                        onClick={() => void handleToggleTopBarPeripheral(dev.id)}
                                      >
                                        <X size={13} aria-hidden="true" />
                                      </button>
                                    </div>
                                  </li>
                                ))}
                              </ul>
                            </div>
                          )}
                          {peripheralOptions.length > 0 && (
                            <div className="beta-chip-list">
                              {peripheralOptions.map(dev => {
                                const active = selectedPeripheralIds.includes(dev.id);
                                return (
                                  <button
                                    key={dev.id}
                                    type="button"
                                    className={`beta-chip-toggle${active ? " is-active" : ""}`}
                                    aria-pressed={active}
                                    disabled={busyKey != null}
                                    onClick={() => void handleToggleTopBarPeripheral(dev.id)}
                                  >
                                    {dev.name}
                                  </button>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      )}
                  </div>

                  {/* ---------------- Aplicativos fixados (ordenáveis) + Janelas abertas ---------------- */}
                  {dockAvailable && (config.customDock || pinnedEntries.length > 0) && (
                    <div className="beta-pinned-section">
                      <div className="beta-pinned-head">
                        <h4>Aplicativos fixados na Dock (ordem de exibição)</h4>
                        {config.customDock && (
                          <button
                            type="button"
                            className="beta-btn-small"
                            disabled={loadingCandidates}
                            onClick={() => void loadCandidates()}
                          >
                            <RefreshCw size={12} aria-hidden="true" />
                            Atualizar lista
                          </button>
                        )}
                      </div>

                      {pinnedEntries.length === 0 ? (
                        <p className="beta-unavailable">
                          Nenhum aplicativo fixado ainda. Fixe um app abaixo ou pelo menu de contexto
                          na Dock.
                        </p>
                      ) : (
                        <ul className="beta-order-list" aria-label="Aplicativos fixados na Dock">
                          {pinnedEntries.map((app, index) => (
                            <li
                              key={app.exePath}
                              draggable={busyKey == null}
                              onDragStart={() => setDragPinned(app.exePath)}
                              onDragOver={e => {
                                e.preventDefault();
                                if (dragPinned && dragPinned !== app.exePath) {
                                  setDragOverPinned(app.exePath);
                                }
                              }}
                              onDragLeave={() => {
                                if (dragOverPinned === app.exePath) setDragOverPinned(null);
                              }}
                              onDrop={e => {
                                e.preventDefault();
                                const fromIdx = dragPinned
                                  ? pinnedEntries.findIndex(item => item.exePath === dragPinned)
                                  : -1;
                                const toIdx = index;
                                setDragPinned(null);
                                setDragOverPinned(null);
                                if (fromIdx >= 0 && fromIdx !== toIdx) {
                                  void handleMovePinned(fromIdx, toIdx);
                                }
                              }}
                              onDragEnd={() => {
                                setDragPinned(null);
                                setDragOverPinned(null);
                              }}
                              className={`beta-order-row ${
                                dragPinned === app.exePath ? "is-dragging" : ""
                              } ${dragOverPinned === app.exePath ? "is-drag-over" : ""}`}
                            >
                              <div className="beta-order-main">
                                <GripVertical size={14} className="beta-drag-handle" aria-hidden="true" />
                                <div className="beta-candidate-info">
                                  <strong>{app.name}</strong>
                                  <span title={app.exePath}>
                                    {app.isRunning ? "Em execução" : "Fixado"} · {app.exePath}
                                  </span>
                                </div>
                              </div>
                              <div className="beta-order-actions">
                                <button
                                  type="button"
                                  className="beta-move-btn"
                                  aria-label={`Mover aplicativo ${app.name} para cima`}
                                  disabled={index === 0 || busyKey != null}
                                  onClick={() => void handleMovePinned(index, index - 1)}
                                >
                                  <ArrowUp size={13} aria-hidden="true" />
                                </button>
                                <button
                                  type="button"
                                  className="beta-move-btn"
                                  aria-label={`Mover aplicativo ${app.name} para baixo`}
                                  disabled={index === pinnedEntries.length - 1 || busyKey != null}
                                  onClick={() => void handleMovePinned(index, index + 1)}
                                >
                                  <ArrowDown size={13} aria-hidden="true" />
                                </button>
                                <button
                                  type="button"
                                  className="beta-pin-btn is-pinned"
                                  disabled={busyKey != null}
                                  onClick={() => void handleTogglePin(app.exePath, true)}
                                >
                                  <PinOff size={13} aria-hidden="true" />
                                  Desafixar
                                </button>
                              </div>
                            </li>
                          ))}
                        </ul>
                      )}

                      {config.customDock && (
                        <>
                          <div className="beta-pinned-head beta-subhead">
                            <h4>
                              {isLinux ? "Aplicativos disponíveis para fixar" : "Janelas abertas disponíveis para fixar"}
                            </h4>
                          </div>
                          {unpinnedCandidates.length === 0 ? (
                            <p className="beta-unavailable">
                              {candidates.length === 0
                                ? "Nenhuma janela elegível encontrada agora. Abra um aplicativo ou clique em Atualizar lista."
                                : "Todos os aplicativos abertos no momento já estão fixados na Dock."}
                            </p>
                          ) : (
                            <ul className="beta-candidate-list">
                              {unpinnedCandidates.map(app => (
                                <li key={app.exePath} className="beta-candidate-row">
                                  <div className="beta-candidate-info">
                                    <strong>{app.name}</strong>
                                    <span title={app.exePath}>
                                      {app.isRunning ? "Em execução" : "Disponível"} · {app.exePath}
                                    </span>
                                  </div>
                                  <button
                                    type="button"
                                    className="beta-pin-btn"
                                    disabled={busyKey != null}
                                    onClick={() => void handleTogglePin(app.exePath, false)}
                                  >
                                    <Pin size={13} aria-hidden="true" />
                                    Fixar
                                  </button>
                                </li>
                              ))}
                            </ul>
                          )}
                        </>
                      )}
                    </div>
                  )}
                </>
              )}
            </div>
          </article>
        </div>
      )}

      {/* ---------------- Módulo Beta 3: Pulse Runner (Launcher tecla Windows) ---------------- */}
      {activeTab === "runner" && (
        <div
          role="tabpanel"
          id="beta-panel-runner"
          aria-labelledby="beta-tab-runner"
          className="beta-panel"
        >
          <article className="beta-card" aria-labelledby="beta-runner-title">
            <header className="beta-card-header">
              <div className="beta-card-identity">
                <span className="beta-card-icon">
                  <FlaskConical size={18} aria-hidden="true" />
                </span>
                <div>
                  <div className="beta-title-row">
                    <h3 id="beta-runner-title">Pulse Runner (Launcher Rápido)</h3>
                    <span className="beta-badge">BETA · RUST</span>
                  </div>
                  <p>
                    Buscador instantâneo em Rust para aplicativos recentes, programas do Windows,
                    arquivos, módulos do Pulse, ações de sistema e calculadora embutida.
                  </p>
                </div>
              </div>
              <label className="beta-switch">
                <input
                  type="checkbox"
                  aria-label="Ativar Pulse Runner"
                  checked={config.pulseRunner}
                  disabled={busyKey === "pulseRunner"}
                  onChange={e => void handleToggleFeature("pulseRunner", e.target.checked)}
                />
                <span>{config.pulseRunner ? "ATIVADO" : "DESATIVADO"}</span>
              </label>
            </header>

            <div className="beta-card-body">
              <div className="beta-dock-controls">
                <label className="beta-option-row">
                  <div>
                    <strong>
                      {isLinux ? "Abrir pelo atalho global" : "Abrir ao apertar a tecla Windows"}
                    </strong>
                    <span>
                      {isLinux
                        ? runnerShortcutDescription(runnerTrigger, config.pulseRunner && config.pulseRunnerWinKey)
                        : "Intercepta apenas o toque isolado na tecla Windows; combinações como Win+E, Win+R, Win+V, Win+L, Win+D e Win+Shift+S continuam funcionando normalmente."}
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    aria-label={
                      isLinux
                        ? "Abrir Pulse Runner com o atalho global"
                        : "Abrir Pulse Runner com a tecla Windows"
                    }
                    checked={config.pulseRunnerWinKey}
                    disabled={!config.pulseRunner || busyKey != null}
                    onChange={e => void handleToggleFeature("pulseRunnerWinKey", e.target.checked)}
                  />
                </label>
                {isLinux && runnerTrigger?.platformNote && (
                  <p className="beta-dock-hint" role="note">{runnerTrigger.platformNote}</p>
                )}
                {isLinux && runnerTrigger && (
                  <p className="beta-dock-hint" role="note">
                    Alternativa que funciona em qualquer sessão: ligue um atalho do sistema ao comando{" "}
                    <code>{runnerTrigger.toggleCommand}</code>.
                  </p>
                )}
                {!isLinux && winKeyAdmin !== "unsupported" && (
                  <div className="beta-option-row">
                    <div>
                      <strong>Funcionar sobre janelas de administrador</strong>
                      <span>
                        {winKeyAdmin === "ready"
                          ? "Ativo. O processo da tecla roda como administrador por uma tarefa agendada, sem aviso ao abrir o Pulse."
                          : winKeyAdmin === "outdated"
                            ? "O Pulse foi atualizado e a cópia protegida ficou antiga; até atualizar, janelas elevadas abrem o Iniciar."
                            : "Sem isso, o Windows não entrega a tecla ao Pulse quando a janela em foco foi aberta como administrador, e o Iniciar abre. Pede permissão de administrador uma vez."}
                      </span>
                    </div>
                    <div className="beta-dock-actions">
                      {winKeyAdmin !== "ready" && (
                        <button
                          type="button"
                          className="beta-btn-small"
                          disabled={busyKey != null}
                          onClick={() => void handleWinKeyAdmin(true)}
                        >
                          {winKeyAdmin === "outdated" ? "Atualizar" : "Ativar"}
                        </button>
                      )}
                      {winKeyAdmin !== "off" && (
                        <button
                          type="button"
                          className="beta-btn-small"
                          disabled={busyKey != null}
                          onClick={() => void handleWinKeyAdmin(false)}
                        >
                          Desativar
                        </button>
                      )}
                    </div>
                  </div>
                )}
              </div>
              <div className="beta-dock-actions">
                <button
                  type="button"
                  className="beta-btn-small"
                  onClick={() => void invoke("launcher_toggle").catch(() => undefined)}
                >
                  Abrir Pulse Runner agora
                </button>
                <button
                  type="button"
                  className="beta-btn-small"
                  onClick={() => void invoke("show_files_window", { initialPath: null }).catch(() => undefined)}
                >
                  Abrir Pulse Arquivos (janela independente)
                </button>
              </div>
            </div>
          </article>
        </div>
      )}

      {/* ---------------- Módulo Beta 4: Pulse Assistente ---------------- */}
      {activeTab === "assistant" && (
        <div
          role="tabpanel"
          id="beta-panel-assistant"
          aria-labelledby="beta-tab-assistant"
          className="beta-panel"
        >
          <article className="beta-card" aria-labelledby="beta-assistant-title">
            <header className="beta-card-header">
              <div className="beta-card-identity">
                <span className="beta-card-icon">
                  <MessageCircle size={18} aria-hidden="true" />
                </span>
                <div>
                  <div className="beta-title-row">
                    <h3 id="beta-assistant-title">Pulse Assistente</h3>
                    <span className="beta-badge">{isLinux ? "BETA · LINUX" : "BETA · WINDOWS"}</span>
                  </div>
                  <p>
                    Assistente de voz chamado por atalho, sem tirar o foco do jogo ou da janela atual. Pesquisa na
                    web, abre programas, olha a tela quando você pede e escreve no seu vault do Obsidian. Voz e índice
                    rodam localmente; o raciocínio usa o OpenRouter com a sua chave e as suas regras de privacidade.
                  </p>
                </div>
              </div>
              <label className="beta-switch">
                <input
                  type="checkbox"
                  aria-label="Ativar Pulse Assistente"
                  checked={config.pulseAssistant}
                  disabled={busyKey === "pulseAssistant"}
                  onChange={e => void handleToggleFeature("pulseAssistant", e.target.checked)}
                />
                <span>{config.pulseAssistant ? "ATIVADO" : "DESATIVADO"}</span>
              </label>
            </header>
            <div className="beta-card-body">
              <p className="beta-card-note">
                Desligado, não há processo, atalho nem microfone. Ligado, o módulo <strong>Assistente</strong> aparece no
                menu para baixar os modelos de voz e escolher o modelo, a privacidade e o orçamento.
              </p>
            </div>
          </article>
        </div>
      )}
    </section>
  );
}
