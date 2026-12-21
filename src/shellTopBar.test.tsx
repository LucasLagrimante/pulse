import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setPlatformForTests } from "./platform";
import { ShellTopBar } from "./ShellTopBar";
import {
  formatPercent,
  formatRateCompact,
  formatShellClock,
  isTopBarWidgetAvailable,
  netKindLabel,
  nextBrightnessLevel,
  nextVolumeLevel,
  opensPerformanceOnDoubleClick,
  parseShellTopbarSnapshot,
  parseShellTrayItems,
  popupModeForWidget,
  reorderTopBarWidgets,
  trayButtonName,
  visibleTopBarWidgets,
} from "./shellTopBarModel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

describe("bandeja do sistema (StatusNotifierItem)", () => {
  it("valida itens, descarta malformados e só aceita data URL de imagem", () => {
    const items = parseShellTrayItems({
      supported: true,
      items: [
        { key: "a/b", title: "Telegram", icon: "data:image/png;base64,AAAA", needsAttention: true, isMenu: false },
        { key: "c/d", title: "", icon: "http://x/y.png", needsAttention: false, isMenu: true },
        { title: "sem chave" },
        null,
      ],
    });
    expect(items).toEqual([
      { key: "a/b", title: "Telegram", icon: "data:image/png;base64,AAAA", needsAttention: true, isMenu: false },
      { key: "c/d", title: "c/d", icon: null, needsAttention: false, isMenu: true },
    ]);
    expect(parseShellTrayItems({ supported: false, items: [] })).toEqual([]);
    expect(parseShellTrayItems(null)).toEqual([]);
  });

  it("mapeia o botão do mouse", () => {
    expect(trayButtonName(0)).toBe("primary");
    expect(trayButtonName(2)).toBe("secondary");
    expect(trayButtonName(1)).toBe("middle");
    expect(trayButtonName(4)).toBeNull();
  });
});

describe("helpers da Barra Superior webview", () => {
  it("mostra a bandeja no Linux (host StatusNotifierItem) e mantém a ordem configurada", () => {
    expect(isTopBarWidgetAvailable("tray", "windows")).toBe(true);
    expect(isTopBarWidgetAvailable("tray", "linux")).toBe(true);
    expect(isTopBarWidgetAvailable("cpu", "linux")).toBe(true);
    expect(visibleTopBarWidgets(["clock", "tray", "cpu", "cpu", "bogus", "volume"], "linux")).toEqual([
      "clock",
      "tray",
      "cpu",
      "volume",
    ]);
    expect(visibleTopBarWidgets(["tray", "clock"], "windows")).toEqual(["tray", "clock"]);
  });

  it("mapeia widgets para popups e duplo clique", () => {
    expect(popupModeForWidget("media")).toBe("media");
    expect(popupModeForWidget("cpu")).toBe("cpu");
    expect(popupModeForWidget("clock")).toBe("clock");
    expect(popupModeForWidget("volume")).toBeNull();
    expect(popupModeForWidget("tray")).toBeNull();
    expect(opensPerformanceOnDoubleClick("gpu")).toBe(true);
    expect(opensPerformanceOnDoubleClick("quotas")).toBe(false);
  });

  it("formata sem inventar zero", () => {
    expect(formatPercent(null)).toBe("—");
    expect(formatPercent(Number.NaN)).toBe("—");
    expect(formatPercent(42.6)).toBe("43%");
    expect(formatPercent(140)).toBe("100%");
    expect(formatRateCompact(null)).toBe("—");
    expect(formatRateCompact(512)).toBe("512B");
    expect(formatRateCompact(4096)).toBe("4K");
    expect(formatRateCompact(3 * 1_048_576)).toBe("3.0M");
  });

  it("ajusta o volume em passos de 2% dentro da faixa", () => {
    expect(nextVolumeLevel(50, -100)).toBeCloseTo(0.52);
    expect(nextVolumeLevel(50, 100)).toBeCloseTo(0.48);
    expect(nextVolumeLevel(100, -100)).toBe(1);
    expect(nextVolumeLevel(1, 100)).toBe(0);
    expect(nextVolumeLevel(null, 100)).toBeNull();
    expect(nextVolumeLevel(50, 0)).toBeNull();
  });

  it("formata o relógio em pt-BR curto", () => {
    expect(formatShellClock(new Date(2026, 10, 30, 9, 5))).toBe("Seg 30 nov 09:05");
  });

  it("reordena widgets ao arrastar para outra posição", () => {
    expect(reorderTopBarWidgets(["media", "cpu", "ram", "clock"], "media", "ram")).toEqual([
      "cpu",
      "ram",
      "media",
      "clock",
    ]);
    expect(reorderTopBarWidgets(["media", "cpu"], "media", "media")).toBeNull();
  });

  it("rejeita snapshot inválido e normaliza campos", () => {
    expect(parseShellTopbarSnapshot(null)).toBeNull();
    expect(parseShellTopbarSnapshot({ supported: false })).toBeNull();
    const parsed = parseShellTopbarSnapshot({
      supported: true,
      widgets: ["cpu", 3],
      cpuPercent: "x",
      ramPercent: 50,
      battery: { percent: 80, charging: true },
      quotas: [{ label: "Claude 5h 40%", tooltip: "t", severity: 1 }, { nope: true }],
      peripherals: [{ label: "Mouse 18%", lowBattery: true }],
      peripheralEnabled: true,
      theme: "dark",
    });
    expect(parsed?.widgets).toEqual(["cpu"]);
    expect(parsed?.cpuPercent).toBeNull();
    expect(parsed?.ramPercent).toBe(50);
    expect(parsed?.battery).toEqual({ percent: 80, charging: true });
    expect(parsed?.quotas).toEqual([{ label: "Claude 5h 40%", tooltip: "t", severity: 1 }]);
    expect(parsed?.peripherals[0]).toMatchObject({ label: "Mouse 18%", lowBattery: true, kind: "other" });
    expect(parsed?.theme).toBe("dark");
    expect(parsed?.netKind).toBeNull();
    expect(parsed?.brightnessPercent).toBeNull();
  });

  it("aceita só tipos de conexão conhecidos e brilho finito", () => {
    const parsed = parseShellTopbarSnapshot({ supported: true, netKind: "wifi", netInterface: "wlan0", brightnessPercent: 30 });
    expect(parsed?.netKind).toBe("wifi");
    expect(parsed?.netInterface).toBe("wlan0");
    expect(parsed?.brightnessPercent).toBe(30);
    expect(parseShellTopbarSnapshot({ supported: true, netKind: "satélite", brightnessPercent: NaN })).toMatchObject({
      netKind: null,
      brightnessPercent: null,
    });
  });

  it("descreve a conexão principal", () => {
    expect(netKindLabel("wifi", "wlan0")).toBe("Wi-Fi (wlan0)");
    expect(netKindLabel("ethernet", "enp4s0")).toBe("Cabo (enp4s0)");
    expect(netKindLabel("offline", null)).toBe("Sem conexão");
    expect(netKindLabel(null, null)).toBe("Rede");
  });

  it("ajusta o brilho em passos de 5% sem apagar a tela", () => {
    expect(nextBrightnessLevel(30, -1)).toBe(35);
    expect(nextBrightnessLevel(4, 1)).toBe(1);
    expect(nextBrightnessLevel(98, -1)).toBe(100);
    expect(nextBrightnessLevel(null, -1)).toBeNull();
    expect(nextBrightnessLevel(50, 0)).toBeNull();
  });
});

describe("ShellTopBar", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setPlatformForTests("linux");
  });
  afterEach(() => {
    setPlatformForTests(null);
  });

  const snapshot = {
    supported: true,
    widgets: ["cpu", "quotas", "volume", "clock"],
    cpuPercent: 37.2,
    ramPercent: null,
    ramDetail: null,
    gpuPercent: null,
    netRxBps: null,
    netTxBps: null,
    volumePercent: 64,
    volumeMuted: false,
    volumeUnavailableReason: null,
    battery: null,
    peripheralEnabled: false,
    peripherals: [],
    quotas: [{ label: "Claude 5h 12%", tooltip: "Claude · Sessão", severity: 1 }],
    theme: "light",
  };

  it("renderiza marca, widgets reais, abre áudio no clique e alterna mudo no botão direito", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") return Promise.resolve(snapshot) as never;
      return Promise.resolve(null) as never;
    });

    render(<ShellTopBar />);

    expect(screen.getByRole("button", { name: "Abrir o Pulse" })).toBeInTheDocument();
    expect(await screen.findByText("37%")).toBeInTheDocument();
    expect(screen.getByText("Claude 5h 12%").closest("button")).toHaveClass("is-warning");
    expect(screen.getByText("64%")).toBeInTheDocument();

    fireEvent.click(screen.getByText("64%"));
    expect(invoke).toHaveBeenCalledWith("shell_topbar_toggle_popup", expect.objectContaining({ mode: "audio" }));

    fireEvent.contextMenu(screen.getByText("64%"));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_audio_mixer_master", { deviceId: null, volume: null, muted: true });
    });

    fireEvent.click(screen.getByRole("button", { name: "Abrir o Pulse" }));
    expect(invoke).toHaveBeenCalledWith("show_main_window");
  });

  it("abre o menu do Pulse ao soltar o botão direito, não ao apertar", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") return Promise.resolve(snapshot) as never;
      return Promise.resolve(null) as never;
    });
    render(<ShellTopBar />);
    await screen.findByText("37%");
    const brand = screen.getByRole("button", { name: "Abrir o Pulse" });

    fireEvent.contextMenu(brand, { button: 2 });
    expect(invoke).not.toHaveBeenCalledWith("shell_brand_menu", expect.anything());

    fireEvent.mouseUp(brand, { button: 0 });
    expect(invoke).not.toHaveBeenCalledWith("shell_brand_menu", expect.anything());

    fireEvent.mouseUp(brand, { button: 2 });
    expect(invoke).toHaveBeenCalledWith("shell_brand_menu", expect.objectContaining({ anchorX: expect.any(Number) }));
  });

  it("mostra o tipo de conexão e o brilho só quando há tela interna", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") {
        return Promise.resolve({
          ...snapshot,
          widgets: ["network", "brightness"],
          netKind: "ethernet",
          netInterface: "enp4s0",
          brightnessPercent: 30,
        }) as never;
      }
      return Promise.resolve(null) as never;
    });
    render(<ShellTopBar />);
    const brightness = (await screen.findByText("30%")).closest("button") as HTMLButtonElement;
    expect(document.querySelector('[data-widget="network"]')?.getAttribute("title")).toContain("Cabo (enp4s0)");

    fireEvent.click(brightness);
    expect(invoke).toHaveBeenCalledWith("shell_topbar_toggle_popup", expect.objectContaining({ mode: "brightness" }));

    fireEvent.wheel(brightness, { deltaY: -100 });
    expect(invoke).toHaveBeenCalledWith("shell_set_brightness", { percent: 35 });
  });

  it("respeita a posição configurada de brilho e bateria", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") {
        return Promise.resolve({
          ...snapshot,
          widgets: ["battery", "brightness", "cpu"],
          brightnessPercent: 30,
          battery: { percent: 80, charging: false },
        }) as never;
      }
      return Promise.resolve(null) as never;
    });
    render(<ShellTopBar />);
    await screen.findByText("30%");
    const order = Array.from(document.querySelectorAll("[data-widget]")).map(el => el.getAttribute("data-widget"));
    expect(order).toEqual(["battery", "brightness", "cpu"]);
  });

  it("abre o popup do widget e o Desempenho no duplo clique", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(invoke).mockImplementation((command: string) => {
        if (command === "get_shell_topbar_snapshot") return Promise.resolve(snapshot) as never;
        return Promise.resolve(null) as never;
      });
      render(<ShellTopBar />);
      await act(async () => {
        await Promise.resolve();
      });
      const cpu = screen.getByText("37%");

      fireEvent.click(cpu);
      act(() => {
        vi.advanceTimersByTime(300);
      });
      expect(invoke).toHaveBeenCalledWith("shell_topbar_toggle_popup", expect.objectContaining({ mode: "cpu" }));

      vi.mocked(invoke).mockClear();
      fireEvent.click(cpu);
      fireEvent.doubleClick(cpu);
      act(() => {
        vi.advanceTimersByTime(300);
      });
      expect(invoke).not.toHaveBeenCalledWith("shell_topbar_toggle_popup", expect.anything());
      expect(invoke).toHaveBeenCalledWith("show_main_module", { module: "Desempenho" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("exibe ícone em todos os marcadores (incluindo periféricos por tipo e estado vazio)", async () => {
    const fullSnapshot = {
      ...snapshot,
      widgets: ["cpu", "ram", "gpu", "network", "peripherals", "quotas", "volume", "clock"],
      ramPercent: 52,
      gpuPercent: 18,
      netRxBps: 2048,
      netTxBps: 512,
      peripheralEnabled: true,
      peripherals: [
        { label: "Teclado 40%", tooltip: "Teclado: 40%", lowBattery: false, kind: "keyboard" },
      ],
    };
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") return Promise.resolve(fullSnapshot) as never;
      return Promise.resolve(null) as never;
    });

    const { unmount } = render(<ShellTopBar />);
    expect(await screen.findByText("Teclado 40%")).toBeInTheDocument();

    for (const widget of ["cpu", "ram", "gpu", "network", "peripherals", "quotas", "volume"]) {
      const btn = document.querySelector(`button[data-widget="${widget}"]`);
      expect(btn).not.toBeNull();
      expect(btn?.querySelector("svg")).not.toBeNull();
    }
    unmount();

    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") {
        return Promise.resolve({ ...fullSnapshot, peripherals: [] }) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<ShellTopBar />);
    const emptyPerif = await screen.findByText("Perif. —");
    expect(emptyPerif.closest("button")?.querySelector("svg")).not.toBeNull();
  });

  it("mostra o chip de mídia só quando há player tocando e abre o popup ao clicar", async () => {
    const withMedia = {
      ...snapshot,
      widgets: ["media", "cpu", "clock"],
      media: {
        id: "org.mpris.MediaPlayer2.spotify",
        playerName: "Spotify",
        title: "Construção",
        artist: "Chico Buarque",
        artDataUrl: null,
        isPlaying: true,
      },
    };
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") return Promise.resolve(withMedia) as never;
      return Promise.resolve(null) as never;
    });

    const { unmount } = render(<ShellTopBar />);
    const mediaText = await screen.findByText("Construção");
    const mediaBtn = mediaText.closest("button");
    expect(mediaBtn).not.toBeNull();
    expect(mediaBtn?.getAttribute("data-widget")).toBe("media");

    fireEvent.click(mediaBtn as HTMLButtonElement);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("shell_topbar_toggle_popup", expect.objectContaining({ mode: "media" }));
    });
    unmount();

    // Sem mídia tocando: o chip não aparece na barra.
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") {
        return Promise.resolve({ ...withMedia, media: null }) as never;
      }
      return Promise.resolve(null) as never;
    });
    render(<ShellTopBar />);
    await screen.findByText("37%");
    expect(document.querySelector('button[data-widget="media"]')).toBeNull();
  });

  it("mostra aviso quando a leitura da Barra Superior falha", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") {
        return Promise.reject("A leitura da Barra Superior falhou: panic no coletor") as never;
      }
      return Promise.resolve(null) as never;
    });
    render(<ShellTopBar />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Barra Superior indisponível");
    expect(alert).toHaveAttribute("title", expect.stringContaining("panic no coletor"));
  });

  it("mostra aviso na bandeja quando a leitura dos itens falha", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_topbar_snapshot") {
        return Promise.resolve({ ...snapshot, widgets: ["cpu", "tray", "clock"] }) as never;
      }
      if (command === "get_shell_tray_items") {
        return Promise.reject("A leitura da bandeja do sistema falhou: panic no host") as never;
      }
      return Promise.resolve(null) as never;
    });
    render(<ShellTopBar />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Bandeja indisponível");
    expect(alert).toHaveAttribute("title", expect.stringContaining("panic no host"));
  });
});
