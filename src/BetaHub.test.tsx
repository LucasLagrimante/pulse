import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  BetaHub,
  DEFAULT_BETA_FEATURES,
  runnerShortcutDescription,
  type BetaFeaturesConfig,
} from "./BetaHub";
import { batteryLevelTone, PeripheralBattery, sanitizeBatteryPercent } from "./PeripheralBattery";
import { setPlatformForTests } from "./platform";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

describe("PeripheralBattery helpers & component", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("sanitizes percentages and rejects null, NaN and out-of-range values", () => {
    expect(sanitizeBatteryPercent(82.4)).toBe(82);
    expect(sanitizeBatteryPercent(0)).toBe(0);
    expect(sanitizeBatteryPercent(100)).toBe(100);
    expect(sanitizeBatteryPercent(null)).toBeNull();
    expect(sanitizeBatteryPercent(undefined)).toBeNull();
    expect(sanitizeBatteryPercent(Number.NaN)).toBeNull();
    expect(sanitizeBatteryPercent(-1)).toBeNull();
    expect(sanitizeBatteryPercent(105)).toBeNull();
  });

  it("assigns semantic battery tones", () => {
    expect(batteryLevelTone(12)).toBe("critical");
    expect(batteryLevelTone(35)).toBe("warning");
    expect(batteryLevelTone(88)).toBe("good");
    expect(batteryLevelTone(null)).toBe("unknown");
  });

  it("renders measured and unavailable devices honestly without fake zeros", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_peripheral_batteries") {
        return Promise.resolve({
          devices: [
            {
              id: "ble-1",
              name: "Logitech MX Master 3S",
              kind: "mouse",
              transport: "bluetooth_le",
              connected: true,
              charging: false,
              batteryPercent: { value: 18, unavailableReason: null },
              source: "Bluetooth LE (GATT 0x180F)",
            },
            {
              id: "xinput-0",
              name: "Controle Xbox #1",
              kind: "controller",
              transport: "xinput",
              connected: true,
              charging: null,
              batteryPercent: {
                value: null,
                unavailableReason: "Conectado via cabo USB (sem telemetria de bateria).",
              },
              source: "XInput (USB)",
            },
          ],
          unavailableReason: null,
          platformNote: "Fase 1 ativa",
          collectedAtUnixMs: Date.now(),
        }) as never;
      }
      return Promise.resolve("") as never;
    });

    render(<PeripheralBattery />);

    await waitFor(() => {
      expect(screen.getByText("Logitech MX Master 3S")).toBeInTheDocument();
    });
    expect(screen.getByText("18%")).toBeInTheDocument();
    expect(screen.getByText("Bateria baixa")).toBeInTheDocument();
    expect(screen.getByText("Controle Xbox #1")).toBeInTheDocument();
    expect(screen.getByText("Indisponível")).toBeInTheDocument();
    expect(screen.getByText("Conectado via cabo USB (sem telemetria de bateria).")).toBeInTheDocument();
  });
});

describe("BetaHub", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  const selectTab = (name: RegExp) => {
    fireEvent.click(screen.getByRole("tab", { name }));
  };

  it("organiza os cinco módulos em abas com estado visível e um painel por vez", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: false,
          nativeTaskbarHidden: false,
          watchdogActive: false,
          itemCount: 0,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      return Promise.resolve({}) as never;
    });

    const config: BetaFeaturesConfig = { ...DEFAULT_BETA_FEATURES, pulseRunner: true };
    await act(async () => {
      render(<BetaHub config={config} onConfigChange={vi.fn()} />);
    });

    const tabs = screen.getAllByRole("tab");
    expect(tabs).toHaveLength(5);
    expect(tabs[0]).toHaveAttribute("aria-selected", "true");
    expect(tabs[0].textContent).toContain("INATIVO");
    expect(tabs[2].textContent).toContain("ATIVO");
    expect(screen.getByText("Bateria de Periféricos Conectados")).toBeInTheDocument();
    expect(screen.queryByText("Pulse Runner (Launcher Rápido)")).not.toBeInTheDocument();

    selectTab(/PULSE RUNNER/i);

    expect(screen.getByRole("tab", { name: /PULSE RUNNER/i })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(screen.getByText("Pulse Runner (Launcher Rápido)")).toBeInTheDocument();
    expect(screen.queryByText("Bateria de Periféricos Conectados")).not.toBeInTheDocument();
  });

  it("omits redundant taskbar hide toggle, toggles custom dock, and supports emergency restore", async () => {
    let state: BetaFeaturesConfig = { ...DEFAULT_BETA_FEATURES };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: state.customDock,
          nativeTaskbarHidden: state.customDock,
          watchdogActive: state.customDock,
          itemCount: 3,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "set_beta_feature_enabled") {
        const { feature, enabled } = args as { feature: "peripheralBattery" | "customDock"; enabled: boolean };
        state = {
          ...state,
          [feature]: enabled,
          dockHideNativeTaskbar: feature === "customDock" ? enabled : state.dockHideNativeTaskbar,
        };
        return Promise.resolve(state) as never;
      }
      if (command === "restore_windows_taskbar") {
        state = { ...state, customDock: false, dockHideNativeTaskbar: false };
        return Promise.resolve({
          supported: true,
          running: false,
          nativeTaskbarHidden: false,
          watchdogActive: false,
          itemCount: 0,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.resolve([]) as never;
      }
      return Promise.resolve({}) as never;
    });

    const { rerender } = render(<BetaHub config={state} onConfigChange={onConfigChange} />);

    // Não deve existir checkbox separado para ocultar a barra do Windows
    expect(screen.queryByLabelText("Ocultar barra de tarefas nativa do Windows")).not.toBeInTheDocument();

    selectTab(/PULSE SHELL/i);
    const dockToggle = await screen.findByLabelText("Ativar Dock estilo macOS");
    expect(dockToggle).not.toBeChecked();

    fireEvent.click(dockToggle);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_beta_feature_enabled", {
        feature: "customDock",
        enabled: true,
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);

    const restoreBtn = screen.getByRole("button", { name: /Restaurar barra do Windows agora/i });
    fireEvent.click(restoreBtn);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("restore_windows_taskbar");
    });
  });

  it("avisa quando a lista de candidatos da Dock falha em vez de dizer que não há janelas", async () => {
    const state: BetaFeaturesConfig = { ...DEFAULT_BETA_FEATURES, customDock: true };
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: false,
          watchdogActive: false,
          itemCount: 0,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.reject("Não foi possível listar os aplicativos da Dock: panic na varredura") as never;
      }
      return Promise.resolve({}) as never;
    });

    render(<BetaHub config={state} onConfigChange={vi.fn()} />);
    selectTab(/PULSE SHELL/i);

    selectTab(/^Aplicativos/);
    const alert = await screen.findByText(/panic na varredura/);
    expect(alert).toHaveAttribute("role", "alert");
    expect(screen.queryByText(/Nenhuma janela elegível encontrada agora/)).not.toBeInTheDocument();
  });

  it("allows toggling and reordering topBarWidgets including quotas and network", async () => {
    let state: BetaFeaturesConfig = {
      ...DEFAULT_BETA_FEATURES,
      customDock: true,
      dockHideNativeTaskbar: true,
    };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: true,
          watchdogActive: true,
          itemCount: 2,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.resolve([]) as never;
      }
      if (command === "update_dock_settings") {
        const { patch } = args as { patch: Partial<BetaFeaturesConfig> };
        state = { ...state, ...patch };
        return Promise.resolve(state) as never;
      }
      return Promise.resolve({}) as never;
    });

    const { rerender } = render(<BetaHub config={state} onConfigChange={onConfigChange} />);

    selectTab(/PULSE SHELL/i);
    const networkCheckbox = await screen.findByLabelText("Exibir widget Rede na Barra Superior");
    expect(networkCheckbox).not.toBeChecked();
    expect(screen.getByText("Ícones de outros apps")).toBeInTheDocument();
    expect(screen.queryByLabelText("Exibir widget Ícones de outros apps na Barra Superior")).not.toBeInTheDocument();
    fireEvent.click(networkCheckbox);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: {
          topBarWidgets: ["cpu", "ram", "gpu", "peripherals", "quotas", "tray", "volume", "clock", "brightness", "battery", "network"],
        },
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);

    const moveRamUp = screen.getByRole("button", { name: "Mover widget RAM para cima" });
    fireEvent.click(moveRamUp);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: {
          topBarWidgets: ["ram", "cpu", "gpu", "peripherals", "quotas", "tray", "volume", "clock", "brightness", "battery", "network"],
        },
      });
    });

    // Widgets da Dock: desligar e religar mantém a ordem fixa.
    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    selectTab(/^Dock/);
    fireEvent.click(screen.getByLabelText("Widget Lixeira na Dock"));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: { dockWidgets: ["media", "system", "clock", "downloads"] },
      });
    });
    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    fireEvent.click(screen.getByLabelText("Widget CPU e RAM na Dock"));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: { dockWidgets: ["media", "clock", "downloads"] },
      });
    });
  });

  it("allows pinning individual quota windows with provider and duration", async () => {
    let state: BetaFeaturesConfig = {
      ...DEFAULT_BETA_FEATURES,
      customDock: true,
      dockHideNativeTaskbar: true,
      topBarQuotaWindows: [],
    };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: true,
          watchdogActive: true,
          itemCount: 2,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.resolve([]) as never;
      }
      if (command === "get_subscription_usage") {
        return Promise.resolve({
          providers: [
            {
              id: "claude",
              provider: "Claude Code",
              plan: "Max",
              status: "available",
              disabled: false,
              windows: [
                {
                  id: "session",
                  label: "Sessão",
                  windowMinutes: 300,
                  remainingPercent: 65,
                  resetsAtUnixSeconds: null,
                  unavailableReason: null,
                },
                {
                  id: "weekly",
                  label: "Semanal",
                  windowMinutes: 10080,
                  remainingPercent: 42,
                  resetsAtUnixSeconds: null,
                  unavailableReason: null,
                },
              ],
              creditsRemaining: null,
            },
            {
              id: "opencode-go",
              provider: "OpenCode Go",
              plan: "Go · $10/mês",
              status: "available",
              disabled: false,
              windows: [
                {
                  id: "rolling-0",
                  label: "Janela atual (5h)",
                  windowMinutes: 300,
                  remainingPercent: 82,
                  resetsAtUnixSeconds: null,
                  unavailableReason: null,
                },
                {
                  id: "monthly-2",
                  label: "Mensal",
                  windowMinutes: 43200,
                  remainingPercent: 30,
                  resetsAtUnixSeconds: null,
                  unavailableReason: null,
                },
              ],
              creditsRemaining: null,
            },
          ],
        }) as never;
      }
      if (command === "update_dock_settings") {
        const { patch } = args as { patch: Partial<BetaFeaturesConfig> };
        state = { ...state, ...patch };
        return Promise.resolve(state) as never;
      }
      return Promise.resolve({}) as never;
    });

    const { rerender } = render(<BetaHub config={state} onConfigChange={onConfigChange} />);

    selectTab(/PULSE SHELL/i);
    const weekly = await screen.findByRole("button", { name: /Fixar Claude Code · Semanal/i });
    const session = screen.getByRole("button", { name: /Fixar Claude Code · Sessão/i });
    expect(session).toHaveTextContent("Sessão (5h) · 65%");
    expect(weekly).toHaveTextContent("Semanal (7d) · 42%");

    fireEvent.click(weekly);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: {
          topBarQuotaWindows: ["claude::window::semanal"],
          topBarQuotaProviders: [],
        },
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    fireEvent.click(screen.getByRole("button", { name: /Fixar OpenCode Go · Mensal/i }));
    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("update_dock_settings", {
        patch: {
          topBarQuotaWindows: ["claude::window::semanal", "opencode-go::window::mensal"],
          topBarQuotaProviders: [],
        },
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    const moveOpenCodeUp = screen.getByRole("button", {
      name: /Mover cota OpenCode Go · Mensal \(30d\) para cima/i,
    });
    fireEvent.click(moveOpenCodeUp);
    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("update_dock_settings", {
        patch: {
          topBarQuotaWindows: ["opencode-go::window::mensal", "claude::window::semanal"],
          topBarQuotaProviders: [],
        },
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    const removeClaude = screen.getByRole("button", {
      name: /Remover cota Claude Code · Semanal \(7d\) da Barra Superior/i,
    });
    fireEvent.click(removeClaude);
    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("update_dock_settings", {
        patch: {
          topBarQuotaWindows: ["opencode-go::window::mensal"],
          topBarQuotaProviders: [],
        },
      });
    });
  });

  it("allows reordering and removing pinned peripheral batteries in the top bar", async () => {
    let state: BetaFeaturesConfig = {
      ...DEFAULT_BETA_FEATURES,
      peripheralBattery: true,
      customDock: true,
      dockHideNativeTaskbar: true,
      topBarPeripheralDevices: ["mouse-1", "kbd-2", "headset-3"],
    };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: true,
          watchdogActive: true,
          itemCount: 2,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.resolve([]) as never;
      }
      if (command === "get_peripheral_batteries") {
        return Promise.resolve({
          devices: [
            { id: "mouse-1", name: "MX Master 3S", connected: true },
            { id: "kbd-2", name: "Keychron K2", connected: true },
            { id: "headset-3", name: "Sony WH-1000XM5", connected: true },
          ],
        }) as never;
      }
      if (command === "update_dock_settings") {
        const { patch } = args as { patch: Partial<BetaFeaturesConfig> };
        state = { ...state, ...patch };
        return Promise.resolve(state) as never;
      }
      return Promise.resolve({}) as never;
    });

    const { rerender } = render(<BetaHub config={state} onConfigChange={onConfigChange} />);
    selectTab(/PULSE SHELL/i);

    const moveKbdUp = await screen.findByRole("button", {
      name: "Mover periférico Keychron K2 para cima",
    });
    fireEvent.click(moveKbdUp);

    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("update_dock_settings", {
        patch: {
          topBarPeripheralDevices: ["kbd-2", "mouse-1", "headset-3"],
        },
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    const moveKbdDown = screen.getByRole("button", {
      name: "Mover periférico Keychron K2 para baixo",
    });
    fireEvent.click(moveKbdDown);

    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("update_dock_settings", {
        patch: {
          topBarPeripheralDevices: ["mouse-1", "kbd-2", "headset-3"],
        },
      });
    });

    rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
    fireEvent.click(
      screen.getByRole("button", { name: "Remover periférico Sony WH-1000XM5 da Barra Superior" }),
    );
    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("update_dock_settings", {
        patch: {
          topBarPeripheralDevices: ["mouse-1", "kbd-2"],
        },
      });
    });
  });

  it("migrates the legacy provider selection to provider auto on first change", async () => {
    let state: BetaFeaturesConfig = {
      ...DEFAULT_BETA_FEATURES,
      customDock: true,
      dockHideNativeTaskbar: true,
      topBarQuotaProviders: ["claude"],
      topBarQuotaWindows: [],
    };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: true,
          watchdogActive: true,
          itemCount: 1,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.resolve([]) as never;
      }
      if (command === "get_subscription_usage") {
        return Promise.resolve({
          providers: [
            {
              id: "claude",
              provider: "Claude Code",
              plan: null,
              status: "available",
              disabled: false,
              windows: [
                {
                  id: "session",
                  label: "Sessão",
                  windowMinutes: 300,
                  remainingPercent: 65,
                  resetsAtUnixSeconds: null,
                  unavailableReason: null,
                },
                {
                  id: "weekly",
                  label: "Semanal",
                  windowMinutes: 10080,
                  remainingPercent: 42,
                  resetsAtUnixSeconds: null,
                  unavailableReason: null,
                },
              ],
              creditsRemaining: null,
            },
          ],
        }) as never;
      }
      if (command === "update_dock_settings") {
        const { patch } = args as { patch: Partial<BetaFeaturesConfig> };
        state = { ...state, ...patch };
        return Promise.resolve(state) as never;
      }
      return Promise.resolve({}) as never;
    });

    render(<BetaHub config={state} onConfigChange={onConfigChange} />);
    selectTab(/PULSE SHELL/i);

    const auto = await screen.findByRole("button", {
      name: /Fixar a menor cota de Claude Code/i,
    });
    expect(auto).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByRole("button", { name: /Fixar Claude Code · Semanal/i }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: {
          topBarQuotaWindows: ["claude::auto", "claude::window::semanal"],
          topBarQuotaProviders: [],
        },
      });
    });
  });

  it("allows reordering dockPinnedApps", async () => {
    let state: BetaFeaturesConfig = {
      ...DEFAULT_BETA_FEATURES,
      customDock: true,
      dockHideNativeTaskbar: true,
      dockPinnedApps: ["C:\\Apps\\Alpha.exe", "C:\\Apps\\Beta.exe"],
    };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: true,
          watchdogActive: true,
          itemCount: 2,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: null,
          lastError: null,
        }) as never;
      }
      if (command === "list_dock_candidates") {
        return Promise.resolve([
          { name: "Alpha", exePath: "C:\\Apps\\Alpha.exe", isPinned: true, isRunning: true },
          { name: "Beta", exePath: "C:\\Apps\\Beta.exe", isPinned: true, isRunning: false },
          { name: "Gamma", exePath: "C:\\Apps\\Gamma.exe", isPinned: false, isRunning: true },
        ]) as never;
      }
      if (command === "update_dock_settings") {
        const { patch } = args as { patch: Partial<BetaFeaturesConfig> };
        state = { ...state, ...patch };
        return Promise.resolve(state) as never;
      }
      return Promise.resolve({}) as never;
    });

    render(<BetaHub config={state} onConfigChange={onConfigChange} />);

    selectTab(/PULSE SHELL/i);
    selectTab(/^Aplicativos/);
    const moveBetaUp = await screen.findByRole("button", {
      name: "Mover aplicativo Beta para cima",
    });
    fireEvent.click(moveBetaUp);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
        patch: {
          dockPinnedApps: ["C:\\Apps\\Beta.exe", "C:\\Apps\\Alpha.exe"],
        },
      });
    });
  });

  it("no Linux mostra Barra Superior + Dock, com bandeja, e restaura o painel do Plasma", async () => {
    setPlatformForTests("linux");
    let state: BetaFeaturesConfig = { ...DEFAULT_BETA_FEATURES, customDock: true };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: true,
          running: true,
          nativeTaskbarHidden: true,
          watchdogActive: false,
          itemCount: 3,
          engine: "WebKitGTK + X11 (_NET_WM_STRUT)",
          unavailableReason: null,
          lastError: null,
          dockAvailable: true,
          platformNote: "No Linux o Pulse Shell oferece a Barra Superior e a Dock inferior.",
        }) as never;
      }
      if (command === "update_dock_settings") {
        const { patch } = args as { patch: Partial<BetaFeaturesConfig> };
        state = { ...state, ...patch };
        return Promise.resolve(state) as never;
      }
      if (command === "list_dock_candidates") return Promise.resolve([]) as never;
      return Promise.resolve({}) as never;
    });

    try {
      render(<BetaHub config={state} onConfigChange={onConfigChange} />);
      selectTab(/PULSE SHELL/i);

      expect(await screen.findByLabelText("Ativar Pulse Shell (Barra Superior + Dock)")).toBeChecked();
      expect(screen.getByText("BETA · LINUX")).toBeInTheDocument();
      expect(await screen.findByText("DOCK ATIVA")).toBeInTheDocument();
      expect(screen.getByText("PAINEL DO PLASMA OCULTO")).toBeInTheDocument();
      expect(screen.getByText("No Linux o Pulse Shell oferece a Barra Superior e a Dock inferior.")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: /Restaurar painel do Plasma agora/i })).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: /Restaurar barra do Windows agora/i })).not.toBeInTheDocument();
      expect(screen.getByText("Ícones de outros apps")).toBeInTheDocument();
      selectTab(/^Dock/);
      expect(screen.getByLabelText("Auto-ocultar Dock")).toBeInTheDocument();
      selectTab(/^Aplicativos/);
      expect(screen.getByText("Fixados na Dock")).toBeInTheDocument();
      expect(screen.getByText("Disponíveis para fixar")).toBeInTheDocument();
      selectTab(/^Barra Superior/);

      // Subir "Volume" passa por cima da bandeja (`tray`) na lista exibida.
      fireEvent.click(screen.getByRole("button", { name: "Mover widget Volume para cima" }));
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
          patch: {
            topBarWidgets: ["cpu", "ram", "gpu", "peripherals", "quotas", "volume", "tray", "clock", "brightness", "battery"],
          },
        });
      });

      fireEvent.click(screen.getByRole("button", { name: /Restaurar painel do Plasma agora/i }));
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith("restore_windows_taskbar");
      });
    } finally {
      setPlatformForTests(null);
    }
  });

  it("no Linux a aba ALT+TAB liga o Pulse Alt+Tab e explica a devolução do atalho do KDE", async () => {
    setPlatformForTests("linux");
    let state: BetaFeaturesConfig = { ...DEFAULT_BETA_FEATURES };
    let status: {
      supported: boolean;
      unsupportedReason: string | null;
      active: boolean;
      shortcutLabel: string | null;
      kde: boolean;
      kdeReleased: boolean;
      error: string | null;
    } = {
      supported: true,
      unsupportedReason: null,
      active: false,
      shortcutLabel: null,
      kde: true,
      kdeReleased: false,
      error: null,
    };
    const onConfigChange = vi.fn((next: BetaFeaturesConfig) => {
      state = next;
    });
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "window_switcher_status") return Promise.resolve(status) as never;
      if (command === "set_beta_feature_enabled") {
        const { feature, enabled } = args as { feature: string; enabled: boolean };
        state = { ...state, [feature]: enabled };
        status = { ...status, active: enabled, kdeReleased: enabled, shortcutLabel: "Alt + Tab" };
        return Promise.resolve(state) as never;
      }
      return Promise.resolve({}) as never;
    });

    try {
      const { rerender } = render(<BetaHub config={state} onConfigChange={onConfigChange} />);
      selectTab(/ALT\+TAB/i);
      expect(await screen.findByText(/o Pulse libera o atalho do KWin/)).toBeInTheDocument();

      fireEvent.click(screen.getByLabelText("Ativar Pulse Alt+Tab"));
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith("set_beta_feature_enabled", { feature: "windowSwitcher", enabled: true });
      });
      await waitFor(() => expect(onConfigChange).toHaveBeenCalled());
      rerender(<BetaHub config={state} onConfigChange={onConfigChange} />);
      expect(await screen.findByText(/volta ao KDE quando você desligar ou fechar o Pulse/)).toBeInTheDocument();
      expect(screen.getByLabelText("Ativar Pulse Alt+Tab")).toBeChecked();
    } finally {
      setPlatformForTests(null);
    }
  });

  it("no Windows a aba ALT+TAB aparece com o texto do Windows e o aviso de janela elevada", async () => {
    setPlatformForTests("windows");
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "window_switcher_status") {
        return Promise.resolve({
          supported: true,
          unsupportedReason: null,
          active: false,
          shortcutLabel: null,
          kde: false,
          kdeReleased: false,
          error: null,
        }) as never;
      }
      return Promise.resolve({}) as never;
    });
    try {
      await act(async () => {
        render(<BetaHub config={DEFAULT_BETA_FEATURES} onConfigChange={vi.fn()} />);
      });
      selectTab(/ALT\+TAB/i);
      expect(screen.getByText("BETA · WINDOWS")).toBeInTheDocument();
      expect(await screen.findByText(/o Alt\+Tab continua o do Windows/)).toBeInTheDocument();
      expect(screen.getByText(/janela de administrador em foco/)).toBeInTheDocument();
    } finally {
      setPlatformForTests(null);
    }
  });

  it("no macOS não mostra a aba ALT+TAB", async () => {
    setPlatformForTests("macos");
    vi.mocked(invoke).mockResolvedValue({} as never);
    try {
      await act(async () => {
        render(<BetaHub config={DEFAULT_BETA_FEATURES} onConfigChange={vi.fn()} />);
      });
      expect(screen.queryByRole("tab", { name: /ALT\+TAB/i })).not.toBeInTheDocument();
    } finally {
      setPlatformForTests(null);
    }
  });

  it("no Linux o Runner usa atalho global, sem tecla Windows nem modo administrador", async () => {
    setPlatformForTests("linux");
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "launcher_trigger_status") {
        return Promise.resolve({
          activeLabel: "Super + Espaço",
          usingFallback: false,
          error: null,
          toggleCommand: "pulse-windows --launcher-toggle",
          platformNote: "Sessão Wayland: o atalho pode não disparar.",
        }) as never;
      }
      if (command === "get_dock_status") return Promise.resolve({ supported: true }) as never;
      return Promise.resolve({}) as never;
    });
    try {
      render(
        <BetaHub
          config={{ ...DEFAULT_BETA_FEATURES, pulseRunner: true, pulseRunnerWinKey: true }}
          onConfigChange={vi.fn()}
        />,
      );
      selectTab(/PULSE RUNNER/i);

      expect(await screen.findByText("Abrir pelo atalho global")).toBeInTheDocument();
      expect(await screen.findByText(/Super \+ Espaço/)).toBeInTheDocument();
      expect(screen.getByLabelText("Abrir Pulse Runner com o atalho global")).toBeInTheDocument();
      expect(screen.getByText("pulse-windows --launcher-toggle")).toBeInTheDocument();
      expect(screen.getByText(/Sessão Wayland/)).toBeInTheDocument();
      expect(screen.queryByText("Abrir ao apertar a tecla Windows")).not.toBeInTheDocument();
      expect(screen.queryByText("Funcionar sobre janelas de administrador")).not.toBeInTheDocument();
      expect(invoke).not.toHaveBeenCalledWith("win_key_admin_status");
    } finally {
      setPlatformForTests(null);
    }
  });

  it("descreve o atalho do Runner conforme o estado do registro", () => {
    const base = {
      activeLabel: null,
      usingFallback: false,
      error: null,
      toggleCommand: "pulse-windows --launcher-toggle",
      platformNote: null,
    };
    expect(runnerShortcutDescription(null, false)).toMatch(/Super\+Espaço/);
    expect(runnerShortcutDescription({ ...base, activeLabel: "Super + Espaço" }, true)).toMatch(
      /com Super \+ Espaço/,
    );
    expect(
      runnerShortcutDescription(
        { ...base, activeLabel: "Alt + Shift + Espaço", usingFallback: true },
        true,
      ),
    ).toMatch(/já está em uso.*Alt \+ Shift \+ Espaço/);
    expect(runnerShortcutDescription({ ...base, error: "ocupado" }, true)).toMatch(/ocupado/);
  });

  it("disables custom dock cleanly on unsupported operating systems", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_dock_status") {
        return Promise.resolve({
          supported: false,
          running: false,
          nativeTaskbarHidden: false,
          watchdogActive: false,
          itemCount: 0,
          engine: "Win32 + Direct2D (Shell)",
          unavailableReason: "A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11.",
          lastError: null,
        }) as never;
      }
      return Promise.resolve({}) as never;
    });

    render(<BetaHub config={DEFAULT_BETA_FEATURES} onConfigChange={vi.fn()} />);

    selectTab(/PULSE SHELL/i);
    const dockToggle = await screen.findByLabelText("Ativar Dock estilo macOS");
    await waitFor(() => {
      expect(dockToggle).toBeDisabled();
    });
    expect(
      screen.getByText("A Dock nativa em Win32 + Direct2D está disponível apenas no Windows 10/11."),
    ).toBeInTheDocument();
  });
});
