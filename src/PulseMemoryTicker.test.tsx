import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { PulseMemoryTicker, type PulseSelfMemory } from "./PulseMemoryTicker";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

const mockedInvoke = vi.mocked(invoke);

const SAMPLE_MEMORY: PulseSelfMemory = {
  totalBytes: 100 * 1024 * 1024,
  totalMb: 100.0,
  processCount: 4,
  status: "optimal",
  budgetMb: 120.0,
  segments: [
    {
      id: "webview",
      label: "Interface WebView",
      processName: "msedgewebview2.exe",
      processCount: 2,
      memoryBytes: 55 * 1024 * 1024,
      memoryMb: 55.0,
      sharePercent: 55.0,
      tone: "secondary",
    },
    {
      id: "assistant_host",
      label: "Voz local",
      processName: "pulse-assistant-host.exe",
      processCount: 1,
      memoryBytes: 25 * 1024 * 1024,
      memoryMb: 25.0,
      sharePercent: 25.0,
      tone: "warning",
    },
    {
      id: "core",
      label: "Núcleo Pulse",
      processName: "pulse-windows.exe",
      processCount: 1,
      memoryBytes: 20 * 1024 * 1024,
      memoryMb: 20.0,
      sharePercent: 20.0,
      tone: "accent",
    },
  ],
  processes: [
    {
      pid: 200,
      name: "msedgewebview2.exe",
      category: "webview",
      categoryLabel: "Interface WebView",
      memoryBytes: 35 * 1024 * 1024,
      memoryMb: 35.0,
      sharePercent: 35.0,
    },
    {
      pid: 300,
      name: "pulse-assistant-host.exe",
      category: "assistant_host",
      categoryLabel: "Voz local",
      memoryBytes: 25 * 1024 * 1024,
      memoryMb: 25.0,
      sharePercent: 25.0,
    },
    {
      pid: 100,
      name: "pulse-windows.exe",
      category: "core",
      categoryLabel: "Núcleo Pulse",
      memoryBytes: 20 * 1024 * 1024,
      memoryMb: 20.0,
      sharePercent: 20.0,
    },
  ],
  unavailableReason: null,
  collectedAtUnixMs: 1_700_000_000_000,
};

describe("PulseMemoryTicker", () => {
  beforeEach(() => {
    mockedInvoke.mockReset();
  });

  it("renderiza a barra empilhada em 100% e expande os processos com ação de liberar RAM da voz", async () => {
    mockedInvoke.mockImplementation(async cmd => {
      if (cmd === "get_pulse_self_memory") return SAMPLE_MEMORY;
      if (cmd === "assistant_unload_memory") return true;
      return null;
    });

    render(<PulseMemoryTicker />);

    await waitFor(() => {
      expect(screen.getByText("100,0 MB")).toBeInTheDocument();
    });
    expect(screen.getByText("Otimizado")).toBeInTheDocument();
    expect(screen.getByText("Interface WebView")).toBeInTheDocument();
    expect(screen.getByText("Núcleo Pulse")).toBeInTheDocument();
    expect(screen.getByText("55%")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Expandir processos do Pulse/i }));

    expect(screen.getByText("Processos do Pulse (4)")).toBeInTheDocument();
    expect(screen.getByText("PID 200")).toBeInTheDocument();
    expect(screen.getByText("pulse-assistant-host.exe")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Liberar RAM da voz/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("assistant_unload_memory");
    });
  });

  it("mostra estado Indisponível sem exibir zero fictício quando a coleta falha", async () => {
    mockedInvoke.mockResolvedValue({
      ...SAMPLE_MEMORY,
      totalBytes: 0,
      totalMb: 0,
      processCount: 0,
      status: "unavailable",
      segments: [],
      processes: [],
      unavailableReason: "Permissão negada ao ler processos.",
    });

    render(<PulseMemoryTicker />);

    await waitFor(() => {
      expect(screen.getByText("Permissão negada ao ler processos.")).toBeInTheDocument();
    });
    expect(screen.getAllByText("Indisponível").length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText("0,0 MB")).not.toBeInTheDocument();
  });
});
