import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ResourceProcessPanel } from "./ResourceProcessPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

function ranking(overrides: Record<string, unknown> = {}) {
  return {
    kind: "cpu",
    processes: [
      {
        name: "code.exe",
        id: 101,
        processIds: [101],
        processCount: 1,
        displayName: "Visual Studio Code",
        publisher: "Microsoft",
        cpuPercent: 24.5,
        memoryMb: 900,
      },
    ],
    unavailableReason: null,
    measuring: false,
    collectedAtUnixMs: Date.now(),
    ...overrides,
  };
}

describe("ResourceProcessPanel", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("mostra o ranking de CPU e encaminha o pedido de fechamento", async () => {
    vi.mocked(invoke).mockResolvedValue(ranking());
    const onRequestClose = vi.fn();
    render(
      <ResourceProcessPanel
        kind="cpu"
        isForeground={true}
        onRequestClose={onRequestClose}
        onOpenPerformance={vi.fn()}
      />,
    );

    expect(await screen.findByText("Visual Studio Code")).toBeInTheDocument();
    expect(screen.getByText("24,5%")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("get_resource_processes", { kind: "cpu" });

    fireEvent.click(screen.getByRole("button", { name: "Fechar Visual Studio Code" }));
    expect(onRequestClose).toHaveBeenCalledWith(expect.objectContaining({ id: 101 }));
  });

  it("não deixa fechar processo de sistema protegido", async () => {
    vi.mocked(invoke).mockResolvedValue(ranking({
      processes: [
        {
          name: "System",
          id: 4,
          processIds: [4],
          processCount: 1,
          displayName: "Sistema (kernel do Windows)",
          systemKind: "kernel",
          cpuPercent: 8,
          memoryMb: 120,
        },
      ],
    }));
    render(
      <ResourceProcessPanel
        kind="cpu"
        isForeground={true}
        onRequestClose={vi.fn()}
        onOpenPerformance={vi.fn()}
      />,
    );

    const close = await screen.findByRole("button", { name: "Fechar Sistema (kernel do Windows)" });
    expect(close).toBeDisabled();
  });

  it("explica a limitação de rede e resume as conexões", async () => {
    vi.mocked(invoke).mockResolvedValue(ranking({
      kind: "network",
      networkEstablishedTotal: 12,
      networkExternalTotal: 4,
      processes: [
        {
          name: "chrome.exe",
          id: 200,
          processIds: [200, 201],
          processCount: 2,
          displayName: "Google Chrome",
          networkConnections: 5,
          networkExternalConnections: 3,
        },
      ],
    }));
    render(
      <ResourceProcessPanel
        kind="network"
        isForeground={true}
        onRequestClose={vi.fn()}
        onOpenPerformance={vi.fn()}
      />,
    );

    expect(await screen.findByText("Google Chrome")).toBeInTheDocument();
    expect(screen.getByText(/12 conexões ativas/)).toBeInTheDocument();
    expect(screen.getByText(/O Windows não expõe bytes por app sem elevação/)).toBeInTheDocument();
    expect(screen.getByText("5 conexões")).toBeInTheDocument();
  });

  it("declara a primeira medição de CPU em vez de inventar zero", async () => {
    vi.mocked(invoke).mockResolvedValue(ranking({ processes: [], measuring: true }));
    render(
      <ResourceProcessPanel
        kind="cpu"
        isForeground={true}
        onRequestClose={vi.fn()}
        onOpenPerformance={vi.fn()}
      />,
    );

    expect(await screen.findByText(/Medindo o uso pela primeira vez/)).toBeInTheDocument();
  });

  it("recarrega quando o token muda depois de um encerramento", async () => {
    vi.mocked(invoke).mockResolvedValue(ranking());
    const props = {
      kind: "cpu" as const,
      isForeground: true,
      onRequestClose: vi.fn(),
      onOpenPerformance: vi.fn(),
    };
    const { rerender } = render(<ResourceProcessPanel {...props} refreshToken={0} />);
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));

    rerender(<ResourceProcessPanel {...props} refreshToken={1} />);
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  });

  it("abre o módulo Desempenho pelo rodapé", async () => {
    vi.mocked(invoke).mockResolvedValue(ranking());
    const onOpenPerformance = vi.fn();
    render(
      <ResourceProcessPanel
        kind="ram"
        isForeground={true}
        onRequestClose={vi.fn()}
        onOpenPerformance={onOpenPerformance}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "ABRIR DESEMPENHO ↗" }));
    expect(onOpenPerformance).toHaveBeenCalled();
  });
});
