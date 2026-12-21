import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { setPlatformForTests } from "./platform";
import {
  filterWindows,
  formatCpu,
  formatMemory,
  WindowSwitcher,
  type SwitcherState,
  type SwitcherWindow,
} from "./WindowSwitcher";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

function win(id: number, title: string, appName: string, extra: Partial<SwitcherWindow> = {}): SwitcherWindow {
  return {
    id,
    title,
    appName,
    iconUrl: null,
    pid: 100 + id,
    minimized: false,
    current: false,
    otherDesktop: null,
    ...extra,
  };
}

const WINDOWS = [
  win(1, "Pulse", "Pulse", { current: true }),
  win(2, "Relatório de Vendas — Código", "Kate"),
  win(3, "Notícias", "Firefox", { minimized: true, otherDesktop: 2 }),
];

function state(overrides: Partial<SwitcherState> = {}): SwitcherState {
  return { open: true, sessionId: 7, mode: "hold", windows: WINDOWS, selected: 1, columns: 3, ...overrides };
}

type Handler = (event: { payload: unknown }) => void;

function captureListeners() {
  const handlers = new Map<string, Handler>();
  vi.mocked(listen).mockImplementation(((name: string, handler: Handler) => {
    handlers.set(name, handler);
    return Promise.resolve(() => {});
  }) as unknown as typeof listen);
  return handlers;
}

describe("helpers do Pulse Alt+Tab", () => {
  it("busca ignora acento, caixa e ordem dos termos", () => {
    expect(filterWindows(WINDOWS, "codigo vendas").map(w => w.id)).toEqual([2]);
    expect(filterWindows(WINDOWS, "FIREFOX").map(w => w.id)).toEqual([3]);
    expect(filterWindows(WINDOWS, "  ")).toHaveLength(3);
  });

  it("métricas ausentes não viram zero", () => {
    expect(formatMemory(null)).toBeNull();
    expect(formatMemory(Number.NaN)).toBeNull();
    expect(formatMemory(512 * 1024 * 1024)).toBe("512 MB");
    expect(formatMemory(3 * 1024 * 1024 * 1024)).toBe("3 GB");
    expect(formatCpu(undefined)).toBeNull();
    expect(formatCpu(0)).toBe("<0,1%");
    expect(formatCpu(12.6)).toBe("13%");
  });
});

describe("WindowSwitcher", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("fica vazio enquanto não há sessão", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    const { container } = render(<WindowSwitcher />);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("window_switcher_snapshot"));
    expect(container.querySelector(".ws-panel")).toBeNull();
  });

  it("mostra a sessão do snapshot com seleção, estado e métricas honestas", async () => {
    vi.mocked(invoke).mockImplementation((command: string) =>
      command === "window_switcher_snapshot"
        ? Promise.resolve({
            state: state(),
            thumbnails: [],
            metrics: [{ pid: 102, memoryBytes: 256 * 1024 * 1024, cpuPercent: 4.25, processes: 2 }],
          })
        : Promise.resolve(undefined),
    );
    render(<WindowSwitcher />);
    const options = await screen.findAllByRole("option");
    expect(options).toHaveLength(3);
    expect(options[1]).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("CPU 4,3%")).toBeInTheDocument();
    expect(screen.getByText("256 MB")).toBeInTheDocument();
    // Sem métrica recebida ainda: "medindo…", nunca 0.
    expect(screen.getAllByText("medindo…").length).toBeGreaterThan(0);
    expect(screen.getByText("Área 2")).toBeInTheDocument();
    expect(screen.getByText("Minimizada")).toBeInTheDocument();
    expect(screen.getByText("atual")).toBeInTheDocument();
  });

  it("no Windows o painel ocupa a janela opaca inteira (sem folga de sombra)", async () => {
    setPlatformForTests("windows");
    vi.mocked(invoke).mockImplementation((command: string) =>
      command === "window_switcher_snapshot"
        ? Promise.resolve({ state: state(), thumbnails: [], metrics: [] })
        : Promise.resolve(undefined),
    );
    try {
      const { container } = render(<WindowSwitcher />);
      await screen.findAllByRole("option");
      expect(container.querySelector(".ws-root")).toHaveClass("ws-root--windows");
    } finally {
      setPlatformForTests(null);
    }
  });

  it("no Linux a janela transparente mantém a folga da sombra", async () => {
    setPlatformForTests("linux");
    vi.mocked(invoke).mockImplementation((command: string) =>
      command === "window_switcher_snapshot"
        ? Promise.resolve({ state: state(), thumbnails: [], metrics: [] })
        : Promise.resolve(undefined),
    );
    try {
      const { container } = render(<WindowSwitcher />);
      await screen.findAllByRole("option");
      expect(container.querySelector(".ws-root")).not.toHaveClass("ws-root--windows");
    } finally {
      setPlatformForTests(null);
    }
  });

  it("clique confirma a janela e o botão de fechar pede o fechamento", async () => {
    vi.mocked(invoke).mockImplementation((command: string) =>
      command === "window_switcher_snapshot"
        ? Promise.resolve({ state: state(), thumbnails: [], metrics: [] })
        : Promise.resolve(undefined),
    );
    render(<WindowSwitcher />);
    const options = await screen.findAllByRole("option");
    fireEvent.click(options[2]);
    expect(invoke).toHaveBeenCalledWith("window_switcher_commit", { sessionId: 7, windowId: 3 });
    fireEvent.click(screen.getByLabelText("Fechar Pulse"));
    expect(invoke).toHaveBeenCalledWith("window_switcher_close_window", { sessionId: 7, windowId: 1 });
  });

  it("modo busca filtra, navega com setas e abre com Enter", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    const handlers = captureListeners();
    render(<WindowSwitcher />);
    await waitFor(() => expect(handlers.has("pulse://switcher-state")).toBe(true));
    act(() => handlers.get("pulse://switcher-state")?.({ payload: state({ mode: "search", selected: 0 }) }));
    const input = await screen.findByLabelText("Buscar janela");
    fireEvent.change(input, { target: { value: "not" } });
    expect(screen.getAllByRole("option")).toHaveLength(1);
    expect(screen.getByText("1 de 3")).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(invoke).toHaveBeenCalledWith("window_switcher_commit", { sessionId: 7, windowId: 3 });
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.keyDown(input, { key: "ArrowRight" });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(invoke).toHaveBeenCalledWith("window_switcher_commit", { sessionId: 7, windowId: 2 });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(invoke).toHaveBeenCalledWith("window_switcher_cancel", { sessionId: 7 });
  });

  it("miniatura de outra sessão não vaza para a atual", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    const handlers = captureListeners();
    const { container } = render(<WindowSwitcher />);
    await waitFor(() => expect(handlers.has("pulse://switcher-thumbs")).toBe(true));
    act(() => handlers.get("pulse://switcher-state")?.({ payload: state() }));
    const thumb = { id: 2, dataUrl: "data:image/jpeg;base64,AA==", width: 4, height: 3, stale: false, ageMs: 0 };
    act(() => handlers.get("pulse://switcher-thumbs")?.({ payload: { sessionId: 6, thumbnails: [thumb] } }));
    expect(container.querySelector(".ws-thumb-img")).toBeNull();
    act(() => handlers.get("pulse://switcher-thumbs")?.({ payload: { sessionId: 7, thumbnails: [thumb] } }));
    expect(container.querySelector(".ws-thumb-img")).not.toBeNull();
  });
});
