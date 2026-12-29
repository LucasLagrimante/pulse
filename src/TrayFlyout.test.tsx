import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { describe, expect, it, vi } from "vitest";
import { TrayFlyout } from "./TrayFlyout";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

const registeredEventListeners: Record<string, (event: unknown) => void> = {};

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((event: string, handler: (event: unknown) => void) => {
    registeredEventListeners[event] = handler;
    return Promise.resolve(() => {
      delete registeredEventListeners[event];
    });
  }),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(() => Promise.resolve()),
}));

describe("TrayFlyout standalone component", () => {
  it("renders floating telemetry bar and triggers expected commands", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 18.0,
          memoryUsedGb: 6.0,
          memoryTotalGb: 16.0,
          diskUsedGb: 150.0,
          diskTotalGb: 500.0,
          startupItemCount: 2,
          topProcesses: [
            { name: "chrome.exe", id: 100, memoryMb: 800 },
            { name: "slack.exe", id: 101, memoryMb: 400 },
            { name: "node.exe", id: 102, memoryMb: 250 },
            { name: "discord.exe", id: 103, memoryMb: 220 },
            { name: "steam.exe", id: 104, memoryMb: 180 },
          ],
          sampledAtUnixMs: 1725000000,
          source: "Native Win32",
        }) as never;
      }
      return Promise.resolve() as never;
    });

    const onOpenMain = vi.fn();
    const { container } = render(<TrayFlyout onOpenMain={onOpenMain} />);

    expect(screen.getByRole("complementary", { name: "Painel rápido do tray" })).toBeInTheDocument();
    expect(screen.getByText("PAINEL RÁPIDO")).toBeInTheDocument();
    expect(
      screen.getByRole("img", { name: "Gráfico de histórico de CPU no tray" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("img", { name: "Gráfico de histórico de Memória RAM no tray" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("group", { name: "Gráfico de alocação de disco no tray" }),
    ).toBeInTheDocument();
    expect(container.querySelector(".flyout-metrics .meter")).not.toBeInTheDocument();

    await waitFor(() => {
      expect(screen.getAllByText("chrome.exe")[0]).toBeInTheDocument();
      expect(screen.getAllByText("slack.exe")[0]).toBeInTheDocument();
      expect(screen.getAllByText("node.exe")[0]).toBeInTheDocument();
      expect(screen.getAllByText("discord.exe")[0]).toBeInTheDocument();
      expect(screen.getAllByText("steam.exe")[0]).toBeInTheDocument();
    });

    expect(screen.queryByText("Processos indisponíveis nesta coleta.")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Abrir interface completa" }));
    expect(onOpenMain).toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Fechar painel rápido" }));
    expect(invoke).toHaveBeenCalledWith("hide_tray_flyout");

    fireEvent.click(screen.getByRole("button", { name: "Fechar chrome.exe" }));
    expect(screen.getByRole("dialog", { name: "Confirmar encerramento do processo" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "FECHAR AGORA" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("terminate_process", { id: 100 });
    });

    fireEvent.click(screen.getByRole("button", { name: "Sair do aplicativo" }));
    expect(invoke).toHaveBeenCalledWith("exit_app");
  });

  it("defers thermal collection off the open path and polls every 15 s", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(invoke).mockImplementation((command: string) => {
        if (command === "get_system_overview") {
          return Promise.resolve({
            cpuPercent: 18.0,
            gpuPercent: 37.5,
            memoryUsedGb: 6.0,
            memoryTotalGb: 16.0,
            diskUsedGb: 150.0,
            diskTotalGb: 500.0,
            startupItemCount: 2,
            topProcesses: [],
            sampledAtUnixMs: 1725000000,
            source: "Native Win32",
          }) as never;
        }
        return Promise.resolve() as never;
      });

      render(<TrayFlyout onOpenMain={vi.fn()} />);

      // Caminho crítico limpo: overview dispara na abertura, térmica não.
      await act(async () => {});
      expect(invoke).toHaveBeenCalledWith("get_system_overview", { topProcesses: 5, includeIcons: false });
      expect(invoke).not.toHaveBeenCalledWith("get_performance_details");

      const thermalCalls = () =>
        vi.mocked(invoke).mock.calls.filter(call => call[0] === "get_performance_details").length;

      await act(async () => {
        vi.advanceTimersByTime(1200);
      });
      expect(thermalCalls()).toBe(1);

      await act(async () => {
        vi.advanceTimersByTime(15000);
      });
      expect(thermalCalls()).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens the matching main window area when a tray metric card is clicked", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 18.0,
          gpuPercent: 37.5,
          memoryUsedGb: 6.0,
          memoryTotalGb: 16.0,
          diskUsedGb: 150.0,
          diskTotalGb: 500.0,
          startupItemCount: 2,
          topProcesses: [],
          sampledAtUnixMs: 1725000000,
          source: "Native Win32",
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);

    const cases: Array<[RegExp, string]> = [
      [/Abrir Desempenho — CPU/, "Desempenho"],
      [/Abrir Desempenho — Memória RAM/, "Desempenho"],
      [/Abrir Armazenamento — Disco C:/, "Armazenamento"],
      [/Abrir Desempenho — GPU/, "Desempenho"],
    ];
    for (const [name, module] of cases) {
      vi.mocked(invoke).mockClear();
      fireEvent.click(await screen.findByRole("button", { name }));
      expect(invoke).toHaveBeenCalledWith("show_main_module", { module });
    }

    // Teclado: Enter também abre a área
    vi.mocked(invoke).mockClear();
    fireEvent.keyDown(screen.getByRole("button", { name: /Abrir Armazenamento — Disco C:/ }), { key: "Enter" });
    expect(invoke).toHaveBeenCalledWith("show_main_module", { module: "Armazenamento" });
  });

  it("shows CPU temperature inline and a GPU card without an extra panel", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(invoke).mockImplementation((command: string) => {
        if (command === "get_system_overview") {
          return Promise.resolve({
            cpuPercent: 18.0,
            gpuPercent: 37.5,
            memoryUsedGb: 6.0,
            memoryTotalGb: 16.0,
            diskUsedGb: 150.0,
            diskTotalGb: 500.0,
            startupItemCount: 2,
            topProcesses: [],
            sampledAtUnixMs: 1725000000,
            source: "Native Win32",
          }) as never;
        }
        if (command === "get_performance_details") {
          return Promise.resolve({
            gpu: { value: "NVIDIA GeForce RTX 4070 SUPER" },
            temperatureCelsius: { value: 67 },
            thermalSensors: [
              { id: "lhm-cpu", label: "CPU Package", celsius: 54.2, source: "LibreHardwareMonitor" },
              { id: "gpu-0", label: "NVIDIA GeForce RTX 4070 SUPER", celsius: 67, source: "nvidia-smi" },
            ],
          }) as never;
        }
        return Promise.resolve() as never;
      });

      render(<TrayFlyout onOpenMain={vi.fn()} />);

      await act(async () => {
        vi.advanceTimersByTime(1200);
      });

      expect(screen.getByTitle("CPU Package · LibreHardwareMonitor")).toHaveTextContent("18% · 54,2 °C");
      expect(screen.getByTitle("NVIDIA GeForce RTX 4070 SUPER · nvidia-smi")).toHaveTextContent("67 °C");
      expect(screen.getByRole("group", { name: "Uso da GPU no tray" })).toBeInTheDocument();
      expect(screen.getByText("USO 37,5%")).toBeInTheDocument();
      expect(screen.getByText("30%")).toBeInTheDocument();
      expect(screen.getByText("GPU")).toBeInTheDocument();
      expect(screen.queryByText("TEMPERATURAS")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("renders real lucide sun/moon icons in the theme toggle instead of glyphs", async () => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockResolvedValue({
      cpuPercent: 18,
      memoryUsedGb: 6,
      memoryTotalGb: 16,
      diskUsedGb: 150,
      diskTotalGb: 500,
      startupItemCount: 2,
      topProcesses: [],
      sampledAtUnixMs: 1725000000,
      source: "Native Win32",
    } as never);
    localStorage.setItem("pulse-theme", "light");

    const { container } = render(<TrayFlyout onOpenMain={vi.fn()} />);
    const toggle = screen.getByRole("button", { name: "Alternar para tema escuro" });

    expect(toggle.querySelector(".lucide-sun")).toBeInTheDocument();
    expect(toggle.textContent).not.toContain("☼");
    expect(toggle.textContent).not.toContain("☾");

    fireEvent.click(toggle);

    expect(
      screen.getByRole("button", { name: "Alternar para tema claro" }).querySelector(".lucide-moon"),
    ).toBeInTheDocument();
    expect(container.querySelector(".flyout-theme-toggle .lucide-sun")).not.toBeInTheDocument();
  });

  it("polls only while the tray flyout is in the foreground", async () => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockResolvedValue({
      cpuPercent: 18,
      memoryUsedGb: 6,
      memoryTotalGb: 16,
      diskUsedGb: 150,
      diskTotalGb: 500,
      startupItemCount: 2,
      topProcesses: [],
      sampledAtUnixMs: 1725000000,
      source: "Native Win32",
    } as never);
    const setIntervalSpy = vi.spyOn(window, "setInterval");
    const clearIntervalSpy = vi.spyOn(window, "clearInterval");

    const { rerender } = render(
      <TrayFlyout isForeground={false} onOpenMain={vi.fn()} />,
    );
    expect(invoke).not.toHaveBeenCalledWith("get_system_overview");

    rerender(<TrayFlyout isForeground onOpenMain={vi.fn()} />);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("get_system_overview", { topProcesses: 5, includeIcons: false });
    });
    expect(setIntervalSpy).toHaveBeenCalledWith(expect.any(Function), 5000);
    const pollingTimer =
      setIntervalSpy.mock.results[setIntervalSpy.mock.results.length - 1]?.value;

    rerender(<TrayFlyout isForeground={false} onOpenMain={vi.fn()} />);
    expect(clearIntervalSpy).toHaveBeenCalledWith(pollingTimer);

    setIntervalSpy.mockRestore();
    clearIntervalSpy.mockRestore();
    vi.clearAllMocks();
  });

  it("shows Windows input/output devices and applies a selected default", async () => {
    vi.clearAllMocks();
    const inventory = {
      input: [{ id: "mic-1", name: "Microfone USB", isDefault: true }],
      output: [{ id: "speaker-1", name: "Alto-falantes USB", isDefault: true }, { id: "speaker-2", name: "Headset", isDefault: false }],
      inputDefaultId: "mic-1",
      outputDefaultId: "speaker-1",
    };
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_audio_devices") return Promise.resolve(inventory) as never;
      if (command === "set_default_audio_device") {
        expect(args).toEqual({ direction: "output", deviceId: "speaker-2" });
        return Promise.resolve({ ...inventory, outputDefaultId: "speaker-2" }) as never;
      }
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 12,
          memoryUsedGb: 4,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          topProcesses: [],
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);
    const output = await screen.findByRole("combobox", { name: "Dispositivo de saída padrão" });
    expect(screen.getByRole("combobox", { name: "Dispositivo de entrada padrão" })).toHaveValue("mic-1");
    expect(output).toHaveValue("speaker-1");
    expect(screen.getByRole("option", { name: "Headset" })).toBeInTheDocument();

    fireEvent.change(output, { target: { value: "speaker-2" } });
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_default_audio_device", {
        direction: "output",
        deviceId: "speaker-2",
      });
      expect(output).toHaveValue("speaker-2");
    });
  });

  it("keeps the volume mixer collapsed by default and never queries sessions", async () => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_audio_devices") {
        return Promise.resolve({
          input: [],
          output: [{ id: "speaker-1", name: "Alto-falantes", isDefault: true }],
          inputDefaultId: null,
          outputDefaultId: "speaker-1",
        }) as never;
      }
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 10,
          memoryUsedGb: 4,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          topProcesses: [],
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);
    const toggle = await screen.findByRole("button", { name: /VOLUME MIXER/ });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("slider", { name: /Volume de / })).not.toBeInTheDocument();
    expect(screen.queryByRole("slider", { name: /Volume geral/ })).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("get_audio_mixer", expect.anything());
  });

  it("expands the volume mixer and adjusts per-app volume on the current output", async () => {
    vi.clearAllMocks();
    const mixerInventory = {
      deviceId: "speaker-1",
      deviceName: "Alto-falantes",
      masterVolume: 0.8,
      masterMuted: false,
      apps: [
        { appName: "chrome.exe", displayName: "Google Chrome", processIds: [1234], sessionCount: 1, volume: 0.5, muted: false, isSystemSounds: false, icon: "data:image/png;base64,iVBORw0KGgo=" },
        { appName: "spotify.exe", displayName: "Spotify", processIds: [5678, 5679], sessionCount: 2, volume: 1, muted: true, isSystemSounds: false },
      ],
      unavailableReason: null,
    };
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_audio_devices") {
        return Promise.resolve({
          input: [],
          output: [{ id: "speaker-1", name: "Alto-falantes", isDefault: true }],
          inputDefaultId: null,
          outputDefaultId: "speaker-1",
        }) as never;
      }
      if (command === "get_audio_mixer") {
        expect(args).toEqual({ deviceId: "speaker-1" });
        return Promise.resolve(mixerInventory) as never;
      }
      if (command === "set_audio_mixer_app_volume") {
        expect(args).toEqual({ deviceId: "speaker-1", appName: "chrome.exe", volume: 0.75 });
        return Promise.resolve({
          ...mixerInventory,
          apps: mixerInventory.apps.map(app => app.appName === "chrome.exe" ? { ...app, volume: 0.75 } : app),
        }) as never;
      }
      if (command === "set_audio_mixer_app_muted") {
        expect(args).toEqual({ deviceId: "speaker-1", appName: "spotify.exe", muted: false });
        return Promise.resolve({
          ...mixerInventory,
          apps: mixerInventory.apps.map(app => app.appName === "spotify.exe" ? { ...app, muted: false } : app),
        }) as never;
      }
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 10,
          memoryUsedGb: 4,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          topProcesses: [],
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByRole("combobox", { name: "Dispositivo de saída padrão" })).toHaveValue("speaker-1");
    });

    const toggle = await screen.findByRole("button", { name: /VOLUME MIXER/ });
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");

    const chromeSlider = await screen.findByRole("slider", { name: "Volume de Google Chrome" });
    expect(chromeSlider).toHaveValue("50");
    expect(screen.getByRole("slider", { name: "Volume de Spotify" })).toHaveValue("100");
    expect(screen.getByRole("slider", { name: "Volume geral da saída Alto-falantes" })).toHaveValue("80");
    expect(screen.getByText("MUDO")).toBeInTheDocument();
    // Ícone real do Chrome; Spotify sem ícone usa o fallback de alto-falante.
    const mixerIcons = document.querySelectorAll(".flyout-mixer-icon img");
    expect(mixerIcons).toHaveLength(1);
    expect(mixerIcons[0]?.getAttribute("src")).toBe("data:image/png;base64,iVBORw0KGgo=");

    fireEvent.change(chromeSlider, { target: { value: "75" } });
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_audio_mixer_app_volume", {
        deviceId: "speaker-1",
        appName: "chrome.exe",
        volume: 0.75,
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "Ativar som de Spotify" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_audio_mixer_app_muted", {
        deviceId: "speaker-1",
        appName: "spotify.exe",
        muted: false,
      });
    });
  });

  it("retains cached AI quota cards during background scan without flickering", async () => {
    const cachedProviders = [
      {
        id: "claude",
        provider: "Claude Code",
        subtitle: "Assinatura Anthropic",
        status: "available",
        windows: [{ id: "session", label: "Sessão", remainingPercent: 85 }],
        source: "Claude Code",
      },
      {
        id: "codex",
        provider: "Codex",
        subtitle: "ChatGPT",
        status: "available",
        windows: [{ id: "session", label: "Sessão", remainingPercent: 90 }],
        source: "Codex",
      },
    ];
    localStorage.setItem("pulse-subscription-providers", JSON.stringify(cachedProviders));

    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_subscription_usage") {
        return Promise.resolve({
          providers: cachedProviders,
          scanStatus: "running",
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);

    expect(screen.getByText("Claude Code")).toBeInTheDocument();
    expect(screen.getByText("Codex")).toBeInTheDocument();
    expect(screen.queryByText("Consultando fontes locais…")).not.toBeInTheDocument();

    const updatedProviders = [
      ...cachedProviders,
      {
        id: "openrouter",
        provider: "OpenRouter",
        subtitle: "Saldo em Dólares (USD)",
        status: "available",
        creditsRemaining: 4.5,
        windows: [],
        source: "OpenRouter API",
      },
    ];
    await waitFor(() => {
      expect(registeredEventListeners["pulse://subscription-usage-updated"]).toBeDefined();
    });

    act(() => {
      registeredEventListeners["pulse://subscription-usage-updated"]?.({
        payload: {
          providers: updatedProviders,
          scanStatus: "ready",
        },
      });
    });

    expect(await screen.findByText("OpenRouter")).toBeInTheDocument();
    expect(screen.getAllByText("$ 4,50").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Claude Code")).toBeInTheDocument();
  });

  it("mostra a idade da amostra retida quando a consulta de cotas nao mede nada", async () => {
    const sampledAt = Date.now() - (2 * 3_600_000 + 30 * 60_000);
    const cachedProviders = [
      {
        id: "claude",
        provider: "Claude Code",
        subtitle: "Assinatura Anthropic",
        status: "available",
        windows: [{ id: "session", label: "Sessão", remainingPercent: 78 }],
        sampledAtUnixMs: sampledAt,
        source: "Claude Code",
      },
    ];
    localStorage.setItem("pulse-subscription-providers", JSON.stringify(cachedProviders));

    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_subscription_usage") {
        return Promise.resolve({ providers: cachedProviders, scanStatus: "ready" }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);

    expect(await screen.findByText("Claude Code")).toBeInTheDocument();
    expect(screen.queryByText(/desatualizado há/)).not.toBeInTheDocument();

    await waitFor(() => {
      expect(registeredEventListeners["pulse://subscription-usage-updated"]).toBeDefined();
    });
    act(() => {
      registeredEventListeners["pulse://subscription-usage-updated"]?.({
        payload: {
          providers: [{ ...cachedProviders[0], status: "unavailable", windows: [] }],
          scanStatus: "ready",
        },
      });
    });

    expect(await screen.findByText("desatualizado há 2h30")).toBeInTheDocument();
    expect(screen.getByText("Claude Code")).toBeInTheDocument();
  });

  it("hides disabled AI providers from the tray flyout", async () => {
    const providers = [
      {
        id: "claude",
        provider: "Claude Code",
        subtitle: "Assinatura Anthropic",
        status: "available",
        disabled: true,
        windows: [{ id: "session", label: "Sessão", remainingPercent: 85 }],
        source: "Claude Code",
      },
      {
        id: "codex",
        provider: "Codex",
        subtitle: "ChatGPT",
        status: "available",
        windows: [{ id: "session", label: "Sessão", remainingPercent: 90 }],
        source: "Codex",
      },
    ];
    localStorage.setItem("pulse-subscription-providers", JSON.stringify(providers));

    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_subscription_usage") {
        return Promise.resolve({ providers, scanStatus: "ready" }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);

    expect(await screen.findByText("Codex")).toBeInTheDocument();
    expect(screen.queryByText("Claude Code")).not.toBeInTheDocument();
    expect(screen.getByText("1 DISPONÍVEIS")).toBeInTheDocument();
  });

  it("renders stable native skeleton loading state without intrusive banner or duplicate indicator", async () => {
    let resolveOverview!: (value: unknown) => void;
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_overview") {
        return new Promise(resolve => {
          resolveOverview = resolve;
        }) as never;
      }
      return Promise.resolve() as never;
    });

    const { container } = render(<TrayFlyout onOpenMain={vi.fn()} />);

    // Verifica ausência do banner intrusivo que causava overflow e logo duplicado
    expect(screen.queryByText("Lendo o sistema")).not.toBeInTheDocument();
    expect(screen.queryByText("Conectando à telemetria local…")).not.toBeInTheDocument();

    // Indicador limpo e alinhado no cabeçalho
    expect(screen.getByText("CONECTANDO")).toBeInTheDocument();
    expect(container.querySelector(".flyout-brand-mark .pulse-mark-loading")).toBeInTheDocument();

    // Skeletons de telemetria e processos mantêm o layout estável
    expect(container.querySelectorAll(".flyout-skeleton-value").length).toBeGreaterThanOrEqual(4);
    expect(container.querySelectorAll(".flyout-process-skeleton").length).toBe(4);
    // Skeleton já nasce em 2×2: a segunda linha tem Disco + GPU, não um card único
    expect(container.querySelectorAll(".flyout-metrics-row--split > .flyout-metric-card").length).toBe(2);
    expect(screen.queryByText("Processos indisponíveis nesta coleta.")).not.toBeInTheDocument();

    // Resolve a telemetria e confere a transição fluida
    act(() => {
      resolveOverview({
        cpuPercent: 22.0,
        memoryUsedGb: 8.0,
        memoryTotalGb: 16.0,
        diskUsedGb: 200.0,
        diskTotalGb: 500.0,
        topProcesses: [
          { name: "pulse.exe", id: 10, memoryMb: 75 },
        ],
      });
    });

    expect(await screen.findByText("22%")).toBeInTheDocument();
    expect(screen.queryByText("CONECTANDO")).not.toBeInTheDocument();
    expect(container.querySelectorAll(".flyout-skeleton-value").length).toBe(0);
    expect(container.querySelectorAll(".flyout-process-skeleton").length).toBe(0);
    expect(screen.getAllByText("pulse.exe")[0]).toBeInTheDocument();
  });

  it("declares telemetry unavailable with retry after three consecutive overview failures", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(invoke).mockImplementation((command: string) => {
        if (command === "get_system_overview") {
          return Promise.reject("telemetria travada") as never;
        }
        return Promise.resolve() as never;
      });

      render(<TrayFlyout onOpenMain={vi.fn()} />);

      const overviewCalls = () =>
        vi.mocked(invoke).mock.calls.filter(call => call[0] === "get_system_overview").length;

      await act(async () => {});
      // 1ª falha: o painel continua em "conectando", sem erro na tela
      expect(screen.getByText("CONECTANDO")).toBeInTheDocument();
      expect(screen.queryByText(/Telemetria local indisponível/)).not.toBeInTheDocument();

      // 2ª falha (5 s): ainda dentro da tolerância
      await act(async () => {
        vi.advanceTimersByTime(5000);
      });
      expect(screen.queryByText(/Telemetria local indisponível/)).not.toBeInTheDocument();

      // 3ª falha (15 s): estado explícito + retry, sem "CONECTANDO" perpétuo
      await act(async () => {
        vi.advanceTimersByTime(5000);
      });
      expect(screen.getByText(/Telemetria local indisponível/)).toBeInTheDocument();
      expect(screen.queryByText("CONECTANDO")).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Tentar novamente" })).toBeInTheDocument();

      const beforeRetry = overviewCalls();
      fireEvent.click(screen.getByRole("button", { name: "Tentar novamente" }));
      await act(async () => {});
      expect(overviewCalls()).toBe(beforeRetry + 1);
      // Retry que falha de novo volta a "conectando" até fechar outro ciclo de 3
      expect(screen.queryByText(/Telemetria local indisponível/)).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("lists active Windows and WSL dev ports, opens browser URL and kills a port process", async () => {
    vi.clearAllMocks();
    const portsInventory = {
      sampledAtUnixMs: 1_700_000_000_000,
      unavailableReason: null,
      ports: [
        {
          id: "wsl:Ubuntu:1420:5173",
          port: 5173,
          bindAddress: "127.0.0.1",
          url: "http://localhost:5173",
          pid: 1420,
          processName: "node",
          runtime: "Vite",
          projectName: "pulse-landing",
          projectPath: "/home/dev/projects/pulse/landing",
          commandLine: "node vite --port 5173",
          environment: "wsl",
          wslDistro: "Ubuntu",
          icon: null,
        },
        {
          id: "windows:8840:8787",
          port: 8787,
          bindAddress: "127.0.0.1",
          url: "http://localhost:8787",
          pid: 8840,
          processName: "workerd.exe",
          runtime: "Wrangler",
          projectName: "api-worker",
          projectPath: "C:\\dev\\api-worker",
          commandLine: "workerd serve --port 8787",
          environment: "windows",
          wslDistro: null,
          icon: null,
        },
      ],
    };

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "get_dev_ports") {
        return Promise.resolve(portsInventory) as never;
      }
      if (command === "kill_dev_port") {
        expect(args).toEqual({
          port: 5173,
          pid: 1420,
          environment: "wsl",
          wslDistro: "Ubuntu",
        });
        return Promise.resolve({
          ...portsInventory,
          ports: portsInventory.ports.filter(item => item.port !== 5173),
        }) as never;
      }
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 10,
          memoryUsedGb: 4,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          topProcesses: [],
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);

    const toggle = await screen.findByRole("button", { name: /PORTAS & PROJETOS DEV/ });
    await waitFor(() => {
      expect(toggle).toHaveTextContent("2 ATIVOS");
    });
    expect(toggle).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");

    expect(await screen.findByText("pulse-landing")).toBeInTheDocument();
    expect(screen.getByText("Vite · WSL (Ubuntu) · PID 1420")).toBeInTheDocument();
    expect(screen.getByText("api-worker")).toBeInTheDocument();
    expect(screen.getByText("Wrangler · Win · PID 8840")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Abrir http://localhost:5173 no navegador" }));
    expect(openUrl).toHaveBeenCalledWith("http://localhost:5173");

    fireEvent.click(screen.getByRole("button", { name: "Encerrar pulse-landing na porta 5173" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("kill_dev_port", {
        port: 5173,
        pid: 1420,
        environment: "wsl",
        wslDistro: "Ubuntu",
      });
    });

    await waitFor(() => {
      expect(screen.queryByText("pulse-landing")).not.toBeInTheDocument();
    });
    expect(screen.getByText("api-worker")).toBeInTheDocument();
    expect(toggle).toHaveTextContent("1 ATIVO");
  });

  it("abre no modo do último widget quando o evento flyout-mode se perde na abertura", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_popup_mode") return Promise.resolve("cpu") as never;
      if (command === "get_system_overview") {
        return Promise.resolve({
          cpuPercent: 20,
          memoryUsedGb: 6,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          startupItemCount: 1,
          topProcesses: [],
        }) as never;
      }
      if (command === "get_resource_processes") {
        return Promise.resolve({
          kind: "cpu",
          processes: [
            {
              name: "code.exe",
              id: 101,
              processIds: [101],
              processCount: 1,
              displayName: "Visual Studio Code",
              cpuPercent: 24.5,
              memoryMb: 900,
            },
          ],
          unavailableReason: null,
          measuring: false,
          collectedAtUnixMs: Date.now(),
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);

    expect(await screen.findByRole("region", { name: "Aplicativos por CPU" })).toBeInTheDocument();
    expect(screen.queryByText("PAINEL RÁPIDO")).not.toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("get_shell_popup_mode");
  });

  it("relê o modo quando a janela volta a ficar visível (reabertura)", async () => {
    let currentMode = "full";
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_popup_mode") return Promise.resolve(currentMode) as never;
      if (command === "get_resource_processes") {
        return Promise.resolve({
          kind: "cpu",
          processes: [
            {
              name: "code.exe",
              id: 101,
              processIds: [101],
              processCount: 1,
              displayName: "Visual Studio Code",
              cpuPercent: 24.5,
              memoryMb: 900,
            },
          ],
          unavailableReason: null,
          measuring: false,
          collectedAtUnixMs: Date.now(),
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<TrayFlyout onOpenMain={vi.fn()} />);
    await act(async () => {});
    expect(screen.getByText("PAINEL RÁPIDO")).toBeInTheDocument();

    // Próxima abertura: o backend grava o modo do widget antes do show().
    currentMode = "cpu";
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
    });

    expect(await screen.findByRole("region", { name: "Aplicativos por CPU" })).toBeInTheDocument();
  });

  it("permanece no Painel rápido quando o modo lido é full ou desconhecido", async () => {
    for (const mode of ["full", "invalido", undefined]) {
      vi.mocked(invoke).mockImplementation((command: string) => {
        if (command === "get_shell_popup_mode") return Promise.resolve(mode) as never;
        return Promise.resolve() as never;
      });

      const { unmount } = render(<TrayFlyout onOpenMain={vi.fn()} />);
      await act(async () => {});
      expect(screen.getByText("PAINEL RÁPIDO")).toBeInTheDocument();
      unmount();
    }
  });
});
