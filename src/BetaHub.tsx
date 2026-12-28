import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  AppWindow,
  BatteryMedium,
  FlaskConical,
  MessageCircle,
  PanelBottom,
  ShieldCheck,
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
  type DockWidgetId,
  type TopBarWidgetId,
  type WinKeyAdminState,
  type WinKeyAdminStatus,
} from "./betaFeatures";
import {
  quotaProviderAutoKey,
  quotaWindowOptionLabel,
  quotaWindowOptionValue,
  type QuotaSelectionWindow,
} from "./quotaSelection";
import { formatUsd, planLabel } from "./subscriptionHelpers";
import { type PlatformOs, usePlatform } from "./platform";
import { isTopBarWidgetAvailable } from "./shellTopBarModel";
import { BetaHubDockTab } from "./BetaHubDockTab";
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

export type QuotaProviderOption = {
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

/** Estado do Pulse Alt+Tab (`window_switcher_status`). */
type WindowSwitcherStatus = {
  supported: boolean;
  unsupportedReason: string | null;
  active: boolean;
  shortcutLabel: string | null;
  kde: boolean;
  kdeReleased: boolean;
  error: string | null;
};

export function windowSwitcherDescription(
  status: WindowSwitcherStatus | null,
  enabled: boolean,
  os: PlatformOs = "linux",
): string {
  if (status && !status.supported) {
    return status.unsupportedReason ?? "Indisponível nesta sessão.";
  }
  if (!enabled) {
    if (status?.kde) {
      return "Desligado: o Alt+Tab continua o do KDE. Ao ligar, o Pulse libera o atalho do KWin e o devolve ao desligar ou ao sair.";
    }
    return os === "windows"
      ? "Desligado: o Alt+Tab continua o do Windows. Ao ligar, o Pulse passa a responder pelo atalho enquanto estiver aberto."
      : "Desligado: o Alt+Tab continua o do gerenciador de janelas.";
  }
  if (status?.active) {
    return status.kdeReleased
      ? "Ativo no Alt+Tab. O atalho do KWin está liberado e volta ao KDE quando você desligar ou fechar o Pulse."
      : "Ativo no Alt+Tab.";
  }
  if (status?.error) return `Não foi possível ativar: ${status.error}`;
  return "Ativando…";
}

type BetaTabId = "peripheral" | "dock" | "runner" | "switcher" | "assistant";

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
    id: "switcher",
    label: "ALT+TAB",
    fullLabel: "Pulse Alt+Tab (alternador de janelas)",
    Icon: AppWindow,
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
  isForeground = null,
}: {
  config: BetaFeaturesConfig;
  onConfigChange: (next: BetaFeaturesConfig) => void;
  /** Repassado ao `PeripheralBattery`: a aba segue montada quando a janela vai para a bandeja. */
  isForeground?: boolean | null;
}) {
  const [activeTab, setActiveTab] = useState<BetaTabId>("peripheral");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [dockStatus, setDockStatus] = useState<DockStatus | null>(null);
  const [winKeyAdmin, setWinKeyAdmin] = useState<WinKeyAdminState>("unsupported");
  const [candidates, setCandidates] = useState<DockAppCandidate[]>([]);
  const [candidatesError, setCandidatesError] = useState<string | null>(null);
  const [loadingCandidates, setLoadingCandidates] = useState(false);
  const [quotaOptions, setQuotaOptions] = useState<QuotaProviderOption[]>([]);
  const [peripheralOptions, setPeripheralOptions] = useState<{ id: string; name: string }[]>([]);

  const platform = usePlatform();
  // Linux: Barra Superior + Dock em webview; "barra nativa" é o painel do KDE Plasma.
  // Fora do Windows e do Linux o Shell não existe (`topBarOnly` só cobre esse resto).
  const isLinux = platform.os === "linux";
  const topBarOnly = platform.os !== "windows" && !isLinux;
  const nativeBarName = isLinux ? "painel do KDE Plasma" : "barra do Windows";
  // Linux: o Runner abre por atalho global (XGrabKey), não pela tecla Windows.
  const [runnerTrigger, setRunnerTrigger] = useState<RunnerTriggerStatus | null>(null);
  const [switcherStatus, setSwitcherStatus] = useState<WindowSwitcherStatus | null>(null);

  const loadSwitcherStatus = useCallback(async () => {
    try {
      setSwitcherStatus(await invoke<WindowSwitcherStatus>("window_switcher_status"));
    } catch {
      setSwitcherStatus(null);
    }
  }, []);

  useEffect(() => {
    void loadSwitcherStatus();
  }, [loadSwitcherStatus]);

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
      setCandidatesError(null);
    } catch (cause) {
      // Falha de varredura não é lista vazia: a aba mostra o motivo em vez de
      // "nenhuma janela elegível". Plataforma sem Dock devolve Ok([]) no backend.
      setCandidatesError(String(cause));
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
    feature:
      | "peripheralBattery"
      | "customDock"
      | "pulseRunner"
      | "pulseRunnerWinKey"
      | "pulseAssistant"
      | "windowSwitcher",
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
      } else if (feature === "windowSwitcher") {
        setStatusMessage(
          enabled
            ? "Pulse Alt+Tab ativado. Segure Alt e aperte Tab para alternar entre as janelas."
            : "Pulse Alt+Tab desativado e Alt+Tab do sistema restaurado.",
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
      if (feature === "windowSwitcher") {
        // A falha ao ligar desliga a flag no backend: reflete na tela.
        onConfigChange({ ...config, windowSwitcher: false });
      }
    } finally {
      if (feature === "windowSwitcher") await loadSwitcherStatus();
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
      dockWidgets: DockWidgetId[];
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
    switcher: config.windowSwitcher === true,
    assistant: config.pulseAssistant,
  };

  // O Pulse Alt+Tab existe no Linux (X11) e no Windows; no macOS o alternador é o do sistema.
  const visibleTabs =
    isLinux || platform.os === "windows" ? BETA_TABS : BETA_TABS.filter(tab => tab.id !== "switcher");

  const handleTabKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const currentIndex = visibleTabs.findIndex(tab => tab.id === activeTab);
    let nextIndex: number | null = null;
    if (event.key === "ArrowRight") nextIndex = (currentIndex + 1) % visibleTabs.length;
    else if (event.key === "ArrowLeft")
      nextIndex = (currentIndex - 1 + visibleTabs.length) % visibleTabs.length;
    else if (event.key === "Home") nextIndex = 0;
    else if (event.key === "End") nextIndex = visibleTabs.length - 1;
    if (nextIndex == null) return;
    event.preventDefault();
    const nextId = visibleTabs[nextIndex].id;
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
        {visibleTabs.map(tab => {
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
                <PeripheralBattery isForeground={isForeground} />
              </div>
            )}
          </article>
        </div>
      )}

      {/* ---------------- Módulo Beta 2: Pulse Shell (Barra Superior + Dock estilo macOS) ---------------- */}
      {activeTab === "dock" && (
        <BetaHubDockTab
          config={config}
          busyKey={busyKey}
          candidates={candidates}
          candidatesError={candidatesError}
          displayedWidgets={displayedWidgets}
          inactiveWidgets={inactiveWidgets}
          activeWidgetIds={activeWidgetIds}
          dockAvailable={dockAvailable}
          dockSupported={dockSupported}
          dockStatus={dockStatus}
          isLinux={isLinux}
          topBarOnly={topBarOnly}
          loadingCandidates={loadingCandidates}
          loadCandidates={loadCandidates}
          peripheralOptions={peripheralOptions}
          pinnedEntries={pinnedEntries}
          quotaOptions={quotaOptions}
          selectedPeripheralEntries={selectedPeripheralEntries}
          selectedPeripheralIds={selectedPeripheralIds}
          selectedQuotaEntries={selectedQuotaEntries}
          selectedQuotaKeys={selectedQuotaKeys}
          unpinnedCandidates={unpinnedCandidates}
          handleDockPatch={handleDockPatch}
          handleMoveDisplayedWidget={handleMoveDisplayedWidget}
          handleMovePinned={handleMovePinned}
          handleMoveTopBarPeripheral={handleMoveTopBarPeripheral}
          handleMoveTopBarQuota={handleMoveTopBarQuota}
          handleMoveWidget={handleMoveWidget}
          handleRestoreTaskbar={handleRestoreTaskbar}
          handleToggleFeature={handleToggleFeature}
          handleTogglePin={handleTogglePin}
          handleToggleTopBarPeripheral={handleToggleTopBarPeripheral}
          handleToggleTopBarQuota={handleToggleTopBarQuota}
          handleToggleWidget={handleToggleWidget}
        />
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

      {/* ---------------- Módulo Beta: Pulse Alt+Tab ---------------- */}
      {activeTab === "switcher" && (
        <div
          role="tabpanel"
          id="beta-panel-switcher"
          aria-labelledby="beta-tab-switcher"
          className="beta-panel"
        >
          <article className="beta-card" aria-labelledby="beta-switcher-title">
            <header className="beta-card-header">
              <div className="beta-card-identity">
                <span className="beta-card-icon">
                  <AppWindow size={18} aria-hidden="true" />
                </span>
                <div>
                  <div className="beta-title-row">
                    <h3 id="beta-switcher-title">Pulse Alt+Tab</h3>
                    <span className="beta-badge">{isLinux ? "BETA · LINUX X11" : "BETA · WINDOWS"}</span>
                  </div>
                  <p>
                    Troca o alternador de janelas do sistema por um painel do Pulse: miniatura de cada janela, ícone,
                    CPU e memória do app, área de trabalho e janelas minimizadas. Q fecha a janela selecionada e Espaço
                    abre a busca por nome, sem soltar o Alt.
                  </p>
                </div>
              </div>
              <label className="beta-switch">
                <input
                  type="checkbox"
                  aria-label="Ativar Pulse Alt+Tab"
                  checked={config.windowSwitcher === true}
                  disabled={busyKey === "windowSwitcher" || (switcherStatus != null && !switcherStatus.supported)}
                  onChange={e => void handleToggleFeature("windowSwitcher", e.target.checked)}
                />
                <span>{config.windowSwitcher ? "ATIVADO" : "DESATIVADO"}</span>
              </label>
            </header>
            <div className="beta-card-body">
              <p className="beta-card-note">
                {windowSwitcherDescription(switcherStatus, config.windowSwitcher === true, platform.os)}
              </p>
              {switcherStatus?.supported && (
                <p className="beta-dock-hint" role="note">
                  {isLinux
                    ? "Se o Pulse for encerrado à força com a função ligada, o Alt+Tab do sistema volta na próxima vez que o Pulse abrir (ou ao desligar aqui)."
                    : "Se o Pulse fechar ou travar, o Alt+Tab do Windows volta na hora. Com uma janela de administrador em foco, o Windows não entrega as teclas ao Pulse e o alternador dele aparece no lugar."}
                </p>
              )}
              {switcherStatus?.supported && (
                <div className="beta-dock-actions">
                  <button
                    type="button"
                    className="beta-btn-small"
                    onClick={() =>
                      void invoke("window_switcher_open").catch(err =>
                        setError(typeof err === "string" ? err : "Não foi possível abrir o Pulse Alt+Tab."),
                      )
                    }
                  >
                    Abrir na busca agora
                  </button>
                </div>
              )}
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
