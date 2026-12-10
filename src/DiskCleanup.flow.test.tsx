import { fireEvent, render, screen, waitFor } from "@testing-library/react";

import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DiskCleanup } from "./DiskCleanup";
import { resetDiskCleanupStateForTests } from "./diskCleanupStore";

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

describe("DiskCleanup", () => {
  beforeEach(() => {
    resetDiskCleanupStateForTests();
  });

  it("analyzes, lets the user revise categories and requires confirmation", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "analyze_disk_cleanup") {
        return Promise.resolve({
          scannedAtUnixMs: Date.now(),
          categories: [
            {
              id: "user-temp",
              name: "Arquivos temporários do usuário",
              description: "Temporários seguros",
              recommended: true,
              availableBytes: 2 * 1024 * 1024,
              itemCount: 3,
              isPartial: false,
              largestItems: [{ path: "C:\\Temp\\cache.bin", name: "cache.bin", sizeBytes: 1024, isDir: false }],
            },
            {
              id: "crash-dumps",
              name: "Relatórios e dumps de falha",
              description: "Diagnósticos para revisão",
              recommended: false,
              availableBytes: 1024 * 1024,
              itemCount: 1,
              isPartial: false,
              largestItems: [],
            },
            {
              id: "recycle-bin",
              name: "Lixeira do Windows",
              description: "Exclusão permanente para revisão",
              recommended: false,
              availableBytes: 4 * 1024 * 1024,
              itemCount: 2,
              isPartial: false,
              largestItems: [],
            },
          ],
        }) as never;
      }
      if (command === "clean_disk_categories") {
        return Promise.resolve({ reclaimedBytes: 3 * 1024 * 1024, deletedFiles: 4, deletedDirectories: 1, skippedItems: 0 }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<DiskCleanup />);

    expect(await screen.findByText("Arquivos temporários do usuário")).toBeInTheDocument();
    expect(screen.getByText("cache.bin")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /Arquivos temporários/ })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: /Relatórios e dumps/ })).not.toBeChecked();
    expect(screen.getByRole("checkbox", { name: /Lixeira do Windows/ })).not.toBeChecked();

    fireEvent.click(screen.getByRole("checkbox", { name: /Relatórios e dumps/ }));
    fireEvent.click(screen.getByRole("button", { name: "REVISAR E LIMPAR" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("Liberar até 3,0 MB?");

    fireEvent.click(screen.getByRole("button", { name: "CONFIRMAR LIMPEZA" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("clean_disk_categories", {
        categoryIds: expect.arrayContaining(["user-temp", "crash-dumps"]),
      });
    });
  });

  it("never selects unavailable (0-byte) categories such as an empty recycle bin", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "analyze_disk_cleanup") {
        return Promise.resolve({
          scannedAtUnixMs: Date.now(),
          categories: [
            {
              id: "user-temp",
              name: "Arquivos temporários do usuário",
              description: "Temporários seguros",
              recommended: true,
              availableBytes: 2 * 1024 * 1024,
              itemCount: 3,
              isPartial: false,
              largestItems: [],
            },
            {
              id: "recycle-bin",
              name: "Lixeira do Windows",
              description: "Exclusão permanente para revisão",
              recommended: false,
              availableBytes: 0,
              itemCount: 0,
              isPartial: false,
              largestItems: [],
            },
          ],
        }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<DiskCleanup />);

    const recycleCheckbox = await screen.findByRole("checkbox", { name: /Lixeira do Windows/ });
    expect(recycleCheckbox).toBeDisabled();
    expect(recycleCheckbox).not.toBeChecked();

    // Nem pelo checkbox nem pelo rótulo a categoria vazia pode entrar na seleção.
    fireEvent.click(recycleCheckbox);
    fireEvent.click(screen.getByText("Lixeira do Windows"));
    expect(recycleCheckbox).not.toBeChecked();
    expect(screen.getByText("1 categoria selecionada")).toBeInTheDocument();
  });
});
