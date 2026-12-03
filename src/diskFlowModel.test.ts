import { describe, expect, it } from "vitest";
import type { AutoCleanupStatus } from "./AutoCleanupPanel";
import type { CleanupCategory, GuidedInsight } from "./DiskCleanup";
import type { DiskItemNode } from "./diskScanStore";
import {
  buildDiskFlowGraph,
  formatFlowBytes,
  formatRelativeScanTime,
  resolveDriveUsage,
} from "./diskFlowModel";

const GB = 1024 ** 3;

const makeCategory = (
  id: string,
  availableBytes: number,
  recommended = true,
): CleanupCategory => ({
  id,
  name: id,
  description: `Descrição ${id}`,
  recommended,
  availableBytes,
  itemCount: 4,
  isPartial: false,
  largestItems: [],
});

describe("diskFlowModel", () => {
  it("formats bytes defensively in pt-BR and never fabricates zero for null/NaN", () => {
    expect(formatFlowBytes(null)).toBe("Indisponível");
    expect(formatFlowBytes(undefined)).toBe("Indisponível");
    expect(formatFlowBytes(Number.NaN)).toBe("Indisponível");
    expect(formatFlowBytes(0)).toBe("0 B");
    expect(formatFlowBytes(2.5 * GB)).toBe("2,5 GB");
  });

  it("formats relative scan times cleanly", () => {
    const now = 1_700_000_000_000;
    expect(formatRelativeScanTime(null, now)).toBe("Aguardando varredura");
    expect(formatRelativeScanTime(now - 20_000, now)).toBe("Última varredura agora");
    expect(formatRelativeScanTime(now - 15 * 60_000, now)).toBe("Última varredura há 15 min");
    expect(formatRelativeScanTime(now - 2 * 3600_000, now)).toBe("Última varredura há 2 horas");
  });

  it("classifies cleanup categories, guided insights and disk tree without double counting", () => {
    const autoCleanup: AutoCleanupStatus = {
      enabled: true,
      intervalDays: 7,
      categoryIds: ["user-temp"],
      minAgeDays: 7,
      availableCategories: [
        { id: "user-temp", name: "Temporários", recommended: true },
        { id: "browser-cache", name: "Navegadores", recommended: true },
      ],
    };

    const scanResult: DiskItemNode = {
      id: "root",
      name: "C:\\",
      path: "C:\\",
      sizeBytes: 100 * GB,
      fileCount: 1000,
      dirCount: 50,
      isDir: true,
      children: [
        {
          id: "win",
          name: "Windows",
          path: "C:\\Windows",
          sizeBytes: 30 * GB,
          fileCount: 400,
          dirCount: 10,
          isDir: true,
          children: [],
        },
        {
          id: "steam",
          name: "Steam",
          path: "C:\\Games\\Steam",
          sizeBytes: 40 * GB,
          fileCount: 300,
          dirCount: 10,
          isDir: true,
          children: [],
        },
        {
          id: "users",
          name: "Users",
          path: "C:\\Users",
          sizeBytes: 30 * GB,
          fileCount: 300,
          dirCount: 30,
          isDir: true,
          children: [
            {
              id: "user",
              name: "usuario",
              path: "C:\\Users\\usuario",
              sizeBytes: 30 * GB,
              fileCount: 300,
              dirCount: 30,
              isDir: true,
              children: [
                {
                  id: "downloads",
                  name: "Downloads",
                  path: "C:\\Users\\usuario\\Downloads",
                  sizeBytes: 10 * GB,
                  fileCount: 50,
                  dirCount: 2,
                  isDir: true,
                  children: [],
                },
                {
                  id: "projects",
                  name: "projects",
                  path: "C:\\Users\\usuario\\projects",
                  sizeBytes: 20 * GB,
                  fileCount: 250,
                  dirCount: 28,
                  isDir: true,
                  children: [],
                },
              ],
            },
          ],
        },
      ],
    };

    const categories: CleanupCategory[] = [
      makeCategory("user-temp", 2 * GB, true),
      makeCategory("nvidia-shader-cache", 3 * GB, true),
      makeCategory("recycle-bin", 1 * GB, false),
    ];

    const insights: GuidedInsight[] = [
      {
        id: "wsl-vhdx",
        title: "Compactar WSL",
        detail: "Compacta disco virtual",
        path: "C:\\Users\\usuario\\ext4.vhdx",
        sizeBytes: 5 * GB,
        warning: "Feche o WSL antes",
        command: "wsl --shutdown",
      },
    ];

    const graph = buildDiskFlowGraph({ scanResult, categories, insights, autoCleanup });

    expect(graph.hasDiskScan).toBe(true);
    expect(graph.reclaimableBytes).toBe(6 * GB);

    const byTarget = Object.fromEntries(graph.targets.map(t => [t.id, t]));
    expect(byTarget.auto.bytes).toBe(2 * GB); // user-temp
    expect(byTarget.safe.bytes).toBe(3 * GB); // nvidia-shader-cache
    // review = recycle-bin (1GB) + wsl-vhdx (5GB) + Downloads (10GB - 1GB deduzido de media) = 15GB
    expect(byTarget.review.bytes).toBe(15 * GB);
    // Total contabilizado bate exatamente com os 100 GB do scan (sem dupla contagem)
    expect(graph.totalAccountedBytes).toBe(100 * GB);
  });

  it("resolves drive usage from drives or overview fallback honestly", () => {
    expect(
      resolveDriveUsage({
        drives: [{ path: "C:\\", label: "Disco C", totalBytes: 500 * GB, freeBytes: 100 * GB }],
        selectedPath: "C:\\",
      }),
    ).toEqual({ usedBytes: 400 * GB, totalBytes: 500 * GB, label: "Disco C" });

    expect(
      resolveDriveUsage({
        drives: [],
        selectedPath: "C:\\",
        overviewDiskUsedGb: null,
        overviewDiskTotalGb: null,
      }),
    ).toEqual({ usedBytes: null, totalBytes: null, label: "C:\\" });
  });
});
