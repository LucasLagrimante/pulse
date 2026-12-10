import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DiskAnalyzer, formatElapsedSince } from "./DiskAnalyzer";
import { resetDiskCleanupStateForTests } from "./diskCleanupStore";
import { resetDiskAnalyzerStateForTests } from "./diskScanStore";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

let registeredEventListeners: Record<string, (event: unknown) => void> = {};

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((event: string, handler: (event: unknown) => void) => {
    registeredEventListeners[event] = handler;
    return Promise.resolve(() => {
      delete registeredEventListeners[event];
    });
  }),
}));

describe("DiskAnalyzer scan reconciliation", () => {
  beforeEach(() => {
    resetDiskAnalyzerStateForTests();
  resetDiskCleanupStateForTests();
  });

  it("shows loading feedback inside both disk panels while restoring cached data", async () => {
    let resolveScanState!: (state: unknown) => void;
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_drives") {
        return Promise.resolve([{ path: "C:\\", label: "Disco Local (C:)" }]) as never;
      }
      if (command === "get_disk_scan_state") {
        return new Promise(resolve => { resolveScanState = resolve; }) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<DiskAnalyzer />);

    expect(screen.getByText("CARREGANDO ANÁLISE LOCAL")).toBeInTheDocument();
    expect(screen.getByText("PREPARANDO MAPA DE BLOCOS")).toBeInTheDocument();

    resolveScanState({ isScanning: false, progress: null, result: null, error: null });
    await waitFor(() => {
      expect(screen.queryByText("CARREGANDO ANÁLISE LOCAL")).not.toBeInTheDocument();
      expect(screen.getByText("Nenhuma varredura realizada")).toBeInTheDocument();
    });
  });

  it("identifies a restored disk analysis as cache with its completion time", async () => {
    const completedAtUnixMs = Date.now() - 2 * 24 * 60 * 60 * 1000;
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_drives") {
        return Promise.resolve([{ path: "C:\\", label: "Disco Local (C:)", totalBytes: 1000, freeBytes: 500 }]) as never;
      }
      if (command === "get_cached_disk_scan") {
        return Promise.resolve({
          completedAtUnixMs,
          durationMs: 1250,
          result: { id: "C:\\", name: "C:\\", path: "C:\\", sizeBytes: 500, fileCount: 1, dirCount: 0, isDir: true, children: [] },
        }) as never;
      }
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null }) as never;
      }
      return Promise.resolve() as never;
    });
    render(<DiskAnalyzer />);

    await waitFor(() => {
      expect(screen.getByText("RESULTADO EM CACHE")).toBeInTheDocument();
      expect(screen.getByText("há 2 dias")).toBeInTheDocument();
      expect(screen.getByText(/duração: 1 s/)).toBeInTheDocument();
    });
  });

  it("formats elapsed cache time in a human-readable form", () => {
    expect(formatElapsedSince(1_000, 1_000 + 3 * 24 * 60 * 60 * 1000)).toBe("há 3 dias");
  });

  it("explains when a cached scan was cancelled", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_drives") {
        return Promise.resolve([{ path: "C:\\", label: "Disco Local (C:)" }]) as never;
      }
      if (command === "get_cached_disk_scan") {
        return Promise.resolve({
          completedAtUnixMs: Date.now(),
          durationMs: 88,
          isPartial: true,
          itemsScanned: 12103,
          stopReason: "cancelled",
          result: { id: "C:\\", name: "C:\\", path: "C:\\", sizeBytes: 500, fileCount: 1, dirCount: 1, isDir: true, children: [] },
        }) as never;
      }
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null }) as never;
      }
      return Promise.resolve() as never;
    });

    render(<DiskAnalyzer />);

    await waitFor(() => {
      expect(screen.getByText("VARREDURA CANCELADA EM CACHE")).toBeInTheDocument();
      expect(screen.getByText("12.103 itens examinados")).toBeInTheDocument();
      expect(screen.getByText("interrompida pelo usuário")).toBeInTheDocument();
    });
  });

  it("restores an active scan when the module is mounted again", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_drives") {
        return Promise.resolve([
          { path: "C:\\", label: "Disco Local (C:)", totalBytes: 1000, freeBytes: 500 },
        ]) as never;
      }
      if (command === "get_custom_scan_folders") {
        return Promise.resolve([]) as never;
      }
      if (command === "get_disk_scan_state") {
        return Promise.resolve({
          isScanning: true,
          progress: {
            itemsScanned: 17,
            totalBytesScanned: 4096,
            currentPath: "C:\\Users\\dev",
          },
          result: null,
          error: null,
        }) as never;
      }
      return Promise.resolve() as never;
    });
    vi.mocked(invoke).mockClear();

    render(<DiskAnalyzer />);

    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent("17 itens examinados");
      expect(screen.getByRole("button", { name: "PARAR VARREDURA" })).toBeInTheDocument();
    });
    expect(invoke).not.toHaveBeenCalledWith("get_cached_disk_scan");
  });

  it("renders partial tree data while the native scan is still running", async () => {
    registeredEventListeners = {};
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_drives") {
        return Promise.resolve([{ path: "C:\\", label: "Disco Local (C:)" }]) as never;
      }
      if (command === "get_cached_disk_scan") return Promise.resolve(null) as never;
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null }) as never;
      }
      if (command === "start_disk_scan") {
        return new Promise(() => undefined) as never;
      }
      return Promise.resolve() as never;
    });

    render(<DiskAnalyzer />);
    await waitFor(() => {
      expect(registeredEventListeners["pulse://disk-scan-progress"]).toBeDefined();
      expect(screen.getByRole("button", { name: "ESCANEAR DISCO" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "ESCANEAR DISCO" }));
    act(() => {
      registeredEventListeners["pulse://disk-scan-progress"]({
        payload: {
          itemsScanned: 25,
          totalBytesScanned: 4096,
          currentPath: "C:\\Users",
          partialResult: {
            id: "C:\\",
            name: "C:\\",
            path: "C:\\",
            sizeBytes: 4096,
            fileCount: 1,
            dirCount: 2,
            isDir: true,
            children: [{
              id: "C:\\Users",
              name: "Users",
              path: "C:\\Users",
              sizeBytes: 4096,
              fileCount: 1,
              dirCount: 1,
              isDir: true,
              children: [],
            }],
          },
        },
      });
    });

    expect(screen.getByRole("status")).toHaveTextContent("25 itens examinados");
    expect(screen.getAllByText("Users").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByRole("button", { name: "PARAR VARREDURA" })).toBeInTheDocument();
  });

  it("keeps the restored scan in a shared store instead of refetching it on remount", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_system_drives") {
        return Promise.resolve([{ path: "C:\\", label: "Disco Local (C:)" }]) as never;
      }
      if (command === "get_cached_disk_scan") {
        return Promise.resolve({
          completedAtUnixMs: Date.now(),
          durationMs: 1200,
          result: { id: "C:\\", name: "C:\\", path: "C:\\", sizeBytes: 500, fileCount: 1, dirCount: 0, isDir: true, children: [] },
        }) as never;
      }
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null }) as never;
      }
      return Promise.resolve(null) as never;
    });

    const first = render(<DiskAnalyzer />);
    await waitFor(() => {
      expect(screen.getByText("RESULTADO EM CACHE")).toBeInTheDocument();
    });
    first.unmount();

    vi.mocked(invoke).mockClear();
    render(<DiskAnalyzer />);

    expect(screen.getByText("RESULTADO EM CACHE")).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("get_disk_scan_state");
    expect(invoke).not.toHaveBeenCalledWith("get_cached_disk_scan");
  });
});
