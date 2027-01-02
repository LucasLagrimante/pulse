import { describe, expect, it } from "vitest";
import {
  MIN_INTERVAL_MS,
  BenchError,
  describe as describeSummary,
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

  it("atribui a CPU por processo na janela e ignora quem nasceu nela", () => {
    const primeira = row(0, {
      detail: [
        { pid: 15964, name: "msedgewebview2", kind: "renderer", cpu: 10, ws: 110.9 },
        { pid: 16076, name: "msedgewebview2", kind: "gpu-process", cpu: 8, ws: 54.5 },
        { pid: 18176, name: "pulse-windows", kind: "app", cpu: 4, ws: 60.2 },
      ],
    });
    const ultima = row(2, {
      detail: [
        { pid: 15964, name: "msedgewebview2", kind: "renderer", cpu: 13, ws: 117.3 },
        { pid: 16076, name: "msedgewebview2", kind: "gpu-process", cpu: 8.4, ws: 46.2 },
        { pid: 18176, name: "pulse-windows", kind: "app", cpu: 5.2, ws: 62.6 },
        // nasceu no meio da janela: sem par na primeira amostra o delta é a
        // vida inteira do processo e viraria um percentual absurdo.
        { pid: 99999, name: "msedgewebview2", kind: "renderer", cpu: 100, ws: 90 },
      ],
    });
    const result = summarize([primeira, ultima], { label: "idle", perPid: true });
    expect(result.cpu_by_process.map((item) => item.pid)).toEqual([15964, 18176, 16076]);
    expect(result.cpu_by_process[0].cpu_pct_one_core).toBe(37.5);
    expect(result.cpu_by_process[0].kind).toBe("renderer");
    expect(result.cpu_by_process.some((item) => item.pid === 99999)).toBe(false);
  });

  it("atribuição é opcional e delta abaixo do limiar é ruído (controle negativo)", () => {
    const amostra = row(0, { detail: [{ pid: 1, name: "msedgewebview2", kind: "renderer", cpu: 1, ws: 10 }] });
    const ruido = row(1, { detail: [{ pid: 1, name: "msedgewebview2", kind: "renderer", cpu: 1.01, ws: 10 }] });
    expect(summarize([amostra, ruido], { label: "idle" }).cpu_by_process).toBeUndefined();
    // 0,01 s em 4 s = 0,25% de um núcleo: abaixo do limiar de 0,5%.
    expect(summarize([amostra, ruido], { label: "idle", perPid: true }).cpu_by_process).toEqual([]);
    expect(parseArgs(["--per-pid"]).perPid).toBe(true);
    expect(parseArgs([]).perPid).toBe(false);
  });

  it("descreve a atribuição por processo quando existe", () => {
    const base = summarize([row(0), row(1)], { label: "idle" });
    const linhas = describeSummary({
      ...base,
      cpu_by_process: [
        { pid: 15964, name: "msedgewebview2", kind: "renderer", cpu_pct_one_core: 10.7, ws_mb: 117.3 },
      ],
    }).join("\n");
    expect(linhas).toContain("Por processo");
    expect(linhas).toContain("10,7% de 1 núcleo · pid 15964 · renderer");
  });

  it("atribui a CPU por thread do processo do app e rotula pela janela dona", () => {
    const primeira = row(0, {
      threads: [
        { pid: 18176, tid: 24644, cpu: 100 },
        { pid: 18176, tid: 24580, cpu: 50 },
        { pid: 18176, tid: 999, cpu: 10 },
      ],
    });
    const ultima = row(2, {
      threads: [
        // 0,24 s em 8 s = 3% de um núcleo
        { pid: 18176, tid: 24644, cpu: 100.24 },
        { pid: 18176, tid: 24580, cpu: 50.08 },
        // nasceu na janela: sem par na primeira amostra (controle negativo)
        { pid: 18176, tid: 4242, cpu: 500 },
      ],
      windows: [
        { tid: 24644, cls: "PulseMacDockLayeredClass", title: "Pulse Dock" },
        // o tooltip do sistema vem antes da janela do app na enumeração: o
        // rótulo tem de ser a janela Pulse.
        { tid: 24580, cls: "tooltips_class32", title: "" },
        { tid: 24580, cls: "PulseTopBarClass", title: "Pulse Top Bar" },
      ],
    });
    const result = summarize([primeira, ultima], { label: "idle", perThread: true });
    expect(result.cpu_by_thread.map((item) => item.tid)).toEqual([24644, 24580]);
    expect(result.cpu_by_thread[0].cpu_pct_one_core).toBe(3);
    expect(result.cpu_by_thread[0].window).toBe("PulseMacDockLayeredClass · Pulse Dock");
    expect(result.cpu_by_thread[1].window).toBe("PulseTopBarClass · Pulse Top Bar");
    expect(result.cpu_by_thread.some((item) => item.tid === 4242)).toBe(false);
    // thread sem janela dona sai só com o tid, sem rótulo inventado
    expect(result.cpu_by_thread.every((item) => item.window !== undefined)).toBe(true);
    const semJanela = summarize(
      [
        row(0, { threads: [{ pid: 1, tid: 7, cpu: 1 }] }),
        row(2, { threads: [{ pid: 1, tid: 7, cpu: 1.1 }] }),
      ],
      { label: "idle", perThread: true },
    );
    expect(semJanela.cpu_by_thread).toEqual([
      { pid: 1, tid: 7, cpu_pct_one_core: 1.25, window: undefined },
    ]);
  });

  it("rotula a thread pelo nome do Rust e mantém a janela dona como contexto", () => {
    const primeira = row(0, {
      threads: [
        { pid: 18176, tid: 24348, cpu: 10 },
        { pid: 18176, tid: 24644, cpu: 20 },
      ],
    });
    const ultima = row(2, {
      threads: [
        // 0,16 s em 8 s = 2% de um núcleo
        { pid: 18176, tid: 24348, cpu: 10.16 },
        // 0,08 s em 8 s = 1% de um núcleo
        { pid: 18176, tid: 24644, cpu: 20.08 },
      ],
      windows: [{ tid: 24644, cls: "PulseMacDockLayeredClass", title: "Pulse Dock" }],
      thread_names: [
        { tid: 24348, name: "pulse-shell-telemetry" },
        { tid: 24644, name: "pulse-custom-dock" },
        { tid: 999, name: "nome-de-thread-que-nao-gastou" },
      ],
    });
    const result = summarize([primeira, ultima], { label: "idle", perThread: true });
    expect(result.cpu_by_thread.map((item) => [item.tid, item.thread])).toEqual([
      [24348, "pulse-shell-telemetry"],
      [24644, "pulse-custom-dock"],
    ]);
    // sem janela dona o nome do Rust é o único rótulo; o tid de fora não vira linha
    expect(result.cpu_by_thread[0].window).toBeUndefined();
    expect(result.cpu_by_thread.some((item) => item.tid === 999)).toBe(false);
    const linhas = describeSummary(result).join("\n");
    expect(linhas).toContain("2,00% de 1 núcleo · tid 24348 · pid 18176 · pulse-shell-telemetry");
    expect(linhas).toContain(
      "1,00% de 1 núcleo · tid 24644 · pid 18176 · pulse-custom-dock · PulseMacDockLayeredClass · Pulse Dock",
    );
    // nome vazio é ignorado (thread descrita sem nome não inventa rótulo)
    const semNome = summarize(
      [
        row(0, { threads: [{ pid: 1, tid: 7, cpu: 1 }] }),
        row(2, { threads: [{ pid: 1, tid: 7, cpu: 1.1 }], thread_names: [{ tid: 7, name: "" }] }),
      ],
      { label: "idle", perThread: true },
    );
    expect(semNome.cpu_by_thread[0].thread).toBeUndefined();
  });

  it("por thread é opcional e delta abaixo de 0,1% de um núcleo é ruído", () => {
    const base = row(0, { threads: [{ pid: 1, tid: 1, cpu: 5 }] });
    // 0,004 s em 8 s = 0,05% de um núcleo: abaixo do limiar.
    const ruido = row(2, { threads: [{ pid: 1, tid: 1, cpu: 5.004 }] });
    expect(summarize([base, ruido], { label: "idle" }).cpu_by_thread).toBeUndefined();
    expect(summarize([base, ruido], { label: "idle", perThread: true }).cpu_by_thread).toEqual([]);
    expect(parseArgs(["--per-thread"]).perThread).toBe(true);
    expect(parseArgs([]).perThread).toBe(false);
  });

  it("descreve a atribuição por thread quando existe", () => {
    const base = summarize([row(0), row(1)], { label: "idle" });
    const linhas = describeSummary({
      ...base,
      cpu_by_thread: [
        {
          pid: 18176,
          tid: 24644,
          cpu_pct_one_core: 0.52,
          window: "PulseMacDockLayeredClass · Pulse Dock",
        },
      ],
    }).join("\n");
    expect(linhas).toContain("Por thread");
    expect(linhas).toContain(
      "0,52% de 1 núcleo · tid 24644 · pid 18176 · PulseMacDockLayeredClass · Pulse Dock",
    );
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
