import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DiskFlow } from "./DiskFlow";
import { resetDiskCleanupStateForTests } from "./diskCleanupStore";
import { resetDiskAnalyzerStateForTests } from "./diskScanStore";
import { resetPrivilegeCache } from "./PrivilegeIndicator";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => undefined)) }));

const GB = 1024 ** 3;

describe("DiskFlow", () => {
  beforeEach(() => {
    resetPrivilegeCache();
    resetDiskAnalyzerStateForTests();
    resetDiskCleanupStateForTests();
    vi.mocked(invoke).mockReset();

    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_privilege_status") {
        return Promise.resolve({ elevated: false, limitations: [] }) as never;
      }
      if (command === "get_system_drives") {
        return Promise.resolve([
          { path: "C:\\", label: "Disco Local (C:)", totalBytes: 500 * GB, freeBytes: 120 * GB },
        ]) as never;
      }
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null }) as never;
      }
      if (command === "get_cached_disk_scan") {
        return Promise.resolve(null) as never;
      }
      if (command === "analyze_disk_cleanup") {
        return Promise.resolve({
          scannedAtUnixMs: Date.now(),
          categories: [
            {
              id: "user-temp",
              name: "Temporários do usuário",
              description: "Arquivos temporários",
              recommended: true,
              availableBytes: 2 * GB,
              itemCount: 12,
              isPartial: false,
              largestItems: [],
            },
            {
              id: "nvidia-shader-cache",
              name: "Cache de shaders NVIDIA",
              description: "Shaders de GPU",
              recommended: true,
              availableBytes: 3 * GB,
              itemCount: 8,
              isPartial: false,
              largestItems: [],
            },
          ],
        }) as never;
      }
      if (command === "get_cleanup_insights") {
        return Promise.resolve([]) as never;
      }
      if (command === "get_auto_cleanup") {
        return Promise.resolve({
          enabled: true,
          intervalDays: 7,
          categoryIds: ["user-temp"],
          minAgeDays: 7,
          availableCategories: [
            { id: "user-temp", name: "Temporários do usuário", recommended: true },
          ],
        }) as never;
      }
      if (command === "clean_disk_categories") {
        return Promise.resolve({
          reclaimedBytes: 3 * GB,
          deletedFiles: 8,
          deletedDirectories: 1,
          skippedItems: 0,
        }) as never;
      }
      return Promise.resolve() as never;
    });
  });

  it("diz que o disco não foi escaneado uma vez, sem repetir o rótulo em cada origem", async () => {
    render(<DiskFlow />);

    expect(await screen.findByText("Disco não escaneado")).toBeInTheDocument();
    expect(screen.queryAllByText(/^Não escaneado$/)).toHaveLength(0);

    // O estado continua no nome acessível de cada origem (o texto visível é que sai).
    expect(
      await screen.findByRole("button", { name: "Apps e dados — disco não escaneado" }),
    ).toBeInTheDocument();

    // A instrução que só repetia o botão virou tooltip.
    expect(screen.getByRole("button", { name: "Escanear disco" }).getAttribute("title")).toContain(
      "pastas, jogos e mídia",
    );
  });

  it("renders Sankey flow nodes, opens target drill-down and completes confirmed cleanup", async () => {
    render(<DiskFlow />);

    expect(await screen.findByText("Liberar espaço em disco")).toBeInTheDocument();
    expect(await screen.findByText(/Limpeza automática · Ativada/)).toBeInTheDocument();
    expect(await screen.findByText("380,0 GB de 500,0 GB usados")).toBeInTheDocument();

    // Clica no destino "Removível com segurança"
    fireEvent.click(screen.getByRole("button", { name: /Removível com segurança/ }));

    expect(await screen.findByText("Cache de shaders NVIDIA")).toBeInTheDocument();

    // Abre confirmação e limpa
    fireEvent.click(screen.getByRole("button", { name: /Limpar 3,0 GB/ }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText(/Liberar até 3,0 GB/)).toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole("button", { name: "CONFIRMAR LIMPEZA" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("clean_disk_categories", {
        categoryIds: ["nvidia-shader-cache"],
      });
    });

    expect(await screen.findByText("3,0 GB recuperados")).toBeInTheDocument();
  });
});
