import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

import {
  applyDiskScanResult,
  getDiskAnalyzerState,
  reconcileDiskAnalyzer,
  resetDiskAnalyzerStateForTests,
  type DiskItemNode,
} from "./diskScanStore";

const tree: DiskItemNode = {
  id: "C:\\",
  name: "C:\\",
  path: "C:\\",
  sizeBytes: 10,
  fileCount: 2,
  dirCount: 1,
  isDir: true,
  modifiedAtUnixMs: null,
  children: [],
};

beforeEach(() => {
  invokeMock.mockReset();
  resetDiskAnalyzerStateForTests();
});

describe("payload da reconciliação do disco", () => {
  it("pede a árvore quando ela ainda não está em memória", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null });
      }
      if (command === "get_cached_disk_scan") {
        return Promise.resolve({
          result: tree,
          completedAtUnixMs: 1,
          durationMs: 2,
          itemsScanned: 3,
          isPartial: false,
        });
      }
      return Promise.resolve(null);
    });

    await reconcileDiskAnalyzer();

    expect(invokeMock).toHaveBeenCalledWith("get_cached_disk_scan", { includeTree: true });
    expect(getDiskAnalyzerState().scanResult).toBe(tree);
  });

  it("reaproveita a árvore recém-varrida e recebe só os metadados", async () => {
    applyDiskScanResult(tree);
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_disk_scan_state") {
        return Promise.resolve({ isScanning: false, progress: null, result: null, error: null });
      }
      if (command === "get_cached_disk_scan") {
        return Promise.resolve({
          completedAtUnixMs: 1,
          durationMs: 2,
          itemsScanned: 3,
          isPartial: true,
        });
      }
      return Promise.resolve(null);
    });

    await reconcileDiskAnalyzer();

    expect(invokeMock).toHaveBeenCalledWith("get_cached_disk_scan", { includeTree: false });
    const state = getDiskAnalyzerState();
    // A árvore aplicada não pode ser apagada por uma reconciliação sem árvore.
    expect(state.scanResult).toBe(tree);
    expect(state.cachedScan?.itemsScanned).toBe(3);
    expect(state.cachedScan?.isPartial).toBe(true);
  });
});
