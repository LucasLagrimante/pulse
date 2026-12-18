import { describe, expect, it } from "vitest";
import {
  MIN_INTERVAL_MS,
  BenchError,
  familyNames,
  parseArgs,
  parseRows,
  sampleCount,
  summarize,
} from "./mem-baseline-summary.mjs";

const row = (index, overrides = {}) => ({
  t: new Date(Date.UTC(2026, 11, 8, 11, 0, index * 4)).toISOString(),
  procs: 13,
  roots: 4,
  ws: 763.6,
  priv: 543.7,
  cpu: 10 + index,
  elevated: false,
  cores: 24,
  ...overrides,
});

describe("mem-baseline-summary", () => {
  it("exige intervalo >= TTL do AGENTS.md e usa 3500 ms por padrão", () => {
    expect(MIN_INTERVAL_MS).toBe(3500);
    expect(parseArgs(["--seconds", "30"]).intervalMs).toBe(MIN_INTERVAL_MS);
    expect(() => parseArgs(["--interval", "1000"])).toThrow(BenchError);
    expect(() => parseArgs(["--interval", "250"])).toThrow(/AGENTS\.md/);
    expect(parseArgs(["--interval", "5000"]).intervalMs).toBe(5000);
    expect(parseArgs(["--interval", "3500.4"]).intervalMs).toBe(3500);
  });

  it("valida nome do processo e janela", () => {
    expect(() => parseArgs(["--process", "pulse windows"])).toThrow(/executável/);
    expect(() => parseArgs(["--seconds", "0"])).toThrow(/--seconds/);
    expect(parseArgs(["--process", "pulse-windows", "--label", "idle"]).label).toBe("idle");
  });

  it("conta amostras a partir da janela e do intervalo", () => {
    expect(sampleCount(30, 3500)).toBe(9);
    expect(sampleCount(15, 3500)).toBe(5);
    expect(sampleCount(1, 3500)).toBe(2);
  });

  it("limita a árvore à família do Pulse, sem os apps abertos pelo launcher", () => {
    const family = familyNames("pulse-windows");
    expect(family).toEqual(["pulse-windows.exe", "pulse-assistant-host.exe", "msedgewebview2.exe"]);
    // Apps que o usuário abre pelo launcher também são filhos do processo
    // principal: incluí-los transforma "quem o usuário abriu" em baseline.
    expect(family).not.toContain("code.exe");
    expect(family).not.toContain("hermes.exe");
    expect(family).not.toContain("pwsh.exe");
    expect(familyNames("Pulse-Windows")).toContain("pulse-windows.exe");
    expect(() => familyNames("pulse windows")).toThrow(BenchError);
  });

  it("ignora ruído e linhas fora do JSON", () => {
    const rows = parseRows('aviso\n{"procs":13}\n\n{"procs":14}\n{quebrado');
    expect(rows).toEqual([{ procs: 13 }, { procs: 14 }]);
  });

  it("resume a árvore inteira, com raízes e descendentes", () => {
    const result = summarize([row(0), row(1), row(2)], { label: "idle" });
    expect(result.processes).toBe(13);
    expect(result.roots).toBe(4);
    expect(result.samples).toBe(3);
    expect(result.window_s).toBe(8);
    expect(result.ws_mb).toEqual({ min: 763.6, avg: 763.6, max: 763.6 });
    expect(result.cpu_pct_one_core).toBe(25);
    expect(result.cpu_pct_all_cores).toBeCloseTo(1.04, 2);
    expect(result.restarted).toBeUndefined();
  });

  it("descarta amostras sem o app da janela de CPU", () => {
    const vacio = row(0, { procs: 0, roots: 0, cpu: 0 });
    const result = summarize([vacio, row(0), row(1)], { label: "idle" });
    expect(result.samples).toBe(2);
    expect(result.cpu_pct_one_core).toBe(25);
  });

  it("não publica CPU negativa quando a árvore reinicia na janela", () => {
    const result = summarize([row(0, { cpu: 50 }), row(1, { cpu: 2 })], { label: "idle" });
    expect(result.restarted).toBe(true);
    expect(result.cpu_pct_all_cores).toBeNull();
    expect(result.cpu_pct_one_core).toBeNull();
  });

  it("recusa sessão elevada e medição sem o app", () => {
    expect(() => summarize([row(0, { elevated: true }), row(1, { elevated: true })])).toThrow(BenchError);
    try {
      summarize([row(0, { elevated: true }), row(1, { elevated: true })]);
    } catch (error) {
      expect(error.exitCode).toBe(3);
    }
    expect(() => summarize([row(0, { procs: 0 }), row(1, { procs: 0 })])).toThrow(/Nenhum processo/);
    expect(() => summarize([row(0)])).toThrow(/Amostras insuficientes/);
  });
});
