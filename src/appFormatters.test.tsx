import { render, screen } from "@testing-library/react";

import { describe, expect, it } from "vitest";
import {
  ProcessList,
  formatByteRate,
  formatCapacity,
  formatFileDate,
  formatFileSize,
  getDiskCapacityHealth,
  groupConsecutiveDebugEntries,
  metric,
} from "./App";

describe("Formatters and Components", () => {
  it("groups only consecutive debug entries of the same operation and outcome", () => {
    const entry = (sequence: number, operation: string, outcome = "ok") => ({
      sequence,
      timestampUnixMs: sequence,
      operation,
      category: "telemetry",
      source: "rust-backend",
      durationMs: sequence,
      outcome,
      severity: outcome === "error" ? "error" : "info",
      message: outcome === "error" ? "Falha" : "Concluído",
    });

    const groups = groupConsecutiveDebugEntries([
      entry(1, "subscription_usage_claude"),
      entry(2, "subscription_usage_claude"),
      entry(3, "performance_details"),
      entry(4, "subscription_usage_claude"),
      entry(5, "subscription_usage_claude", "error"),
    ]);

    expect(groups).toHaveLength(4);
    expect(groups[0]?.entries).toHaveLength(2);
    expect(groups[1]?.operation).toBe("performance_details");
    expect(groups[2]?.entries).toHaveLength(1);
    expect(groups[3]?.outcome).toBe("error");
  });

  describe("metric helper", () => {
    it("safely handles numbers, 0, null, undefined and NaN", () => {
      expect(metric(42)).toBe("42");
      expect(metric(0)).toBe("0");
      expect(metric(3.1415, " %")).toBe("3,1 %");
      expect(metric(null)).toBe("—");
      expect(metric(undefined)).toBe("—");
      expect(metric(Number.NaN)).toBe("—");
      expect(metric(null, " GB")).toBe("—");
    });
  });

  describe("disk capacity health", () => {
    it("marks high usage as warning or critical without inventing unavailable status", () => {
      expect(getDiskCapacityHealth(undefined)).toBe("unknown");
      expect(getDiskCapacityHealth(84)).toBe("normal");
      expect(getDiskCapacityHealth(85)).toBe("warning");
      expect(getDiskCapacityHealth(94)).toBe("warning");
      expect(getDiskCapacityHealth(95)).toBe("critical");
    });
  });

  describe("byte rate and capacity formatters", () => {
    it("converts rates and capacities without inventing zero for absent values", () => {
      expect(formatByteRate(null)).toBe("—");
      expect(formatByteRate(undefined)).toBe("—");
      expect(formatByteRate(Number.NaN)).toBe("—");
      expect(formatByteRate(512)).toBe("512 B/s");
      expect(formatByteRate(2048)).toBe("2 KB/s");
      expect(formatByteRate(1_200_000)).toBe("1,1 MB/s");
      expect(formatByteRate(2 * 1024 ** 3)).toBe("2 GB/s");
      expect(formatCapacity(null)).toBe("—");
      expect(formatCapacity(0)).toBe("—");
      expect(formatCapacity(Number.NaN)).toBe("—");
      expect(formatCapacity(500 * 1024 ** 3)).toBe("500 GB");
      expect(formatCapacity(1024 ** 4)).toBe("1 TB");
      expect(formatCapacity(2.5 * 1024 ** 4)).toBe("2,5 TB");
    });
  });

  describe("formatFileSize helper", () => {
    it("handles zero, null, undefined, negative and large byte values", () => {
      expect(formatFileSize(0)).toBe("0 B");
      expect(formatFileSize(null)).toBe("0 B");
      expect(formatFileSize(undefined)).toBe("0 B");
      expect(formatFileSize(-10)).toBe("0 B");
      expect(formatFileSize(Number.NaN)).toBe("0 B");
      expect(formatFileSize(512)).toBe("512 B");
      expect(formatFileSize(204800)).toBe("200,0 KB");
      expect(formatFileSize(1048576)).toBe("1,0 MB");
      expect(formatFileSize(1024 * 1024 * 1024 * 2.5)).toBe("2,5 GB");
    });
  });

  describe("formatFileDate helper", () => {
    it("handles missing or invalid timestamps", () => {
      expect(formatFileDate(0)).toBe("Data indisponível");
      expect(formatFileDate(null)).toBe("Data indisponível");
      expect(formatFileDate(undefined)).toBe("Data indisponível");
      expect(formatFileDate(-1)).toBe("Data indisponível");
      expect(formatFileDate(Number.NaN)).toBe("Data indisponível");
    });

    it("formats relative and absolute dates accurately", () => {
      const now = Date.now();
      expect(formatFileDate(now - 10000)).toBe("Agora mesmo");
      expect(formatFileDate(now - 15 * 60000)).toBe("Há 15 min");

      const yesterday = new Date();
      yesterday.setDate(yesterday.getDate() - 1);
      const yesterdayFormatted = formatFileDate(yesterday.getTime());
      expect(yesterdayFormatted).toMatch(/Ontem às \d{2}:\d{2}/);

      const oldTimestamp = new Date(2023, 0, 15, 14, 30).getTime();
      const oldFormatted = formatFileDate(oldTimestamp);
      expect(oldFormatted).toContain("15/01/2023");
      expect(oldFormatted).toContain("14:30");
    });
  });

  describe("ProcessList component", () => {
    it("shows friendly executable metadata without losing technical identity", () => {
      render(
        <ProcessList
          processes={[
            {
              name: "code.exe",
              id: 42,
              memoryMb: 512,
              displayName: "Visual Studio Code",
              publisher: "Microsoft Corporation",
            },
          ]}
        />,
      );

      expect(screen.getByText("Visual Studio Code")).toBeInTheDocument();
      expect(screen.getByText("code.exe · Microsoft Corporation")).toBeInTheDocument();
      expect(screen.getByText("512 MB")).toBeInTheDocument();
    });
  });
});
