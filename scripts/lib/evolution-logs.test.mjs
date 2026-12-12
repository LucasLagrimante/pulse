import { describe, expect, it } from "vitest";
import { analisarBacklog, analisarDiscoveries, analisarMemoryBaseline, analisarMetrics } from "./evolution-logs.mjs";

const bullets = (linhas) => analisarBacklog(linhas).descobertas;

describe("analisarBacklog", () => {
  it("aceita bullets em linhas separadas", () => {
    const r = analisarBacklog([
      "- **2026-12-06 · P2-5 paridade de plataforma** — texto",
      "- **2026-12-05 · P0-5 módulo Rust gigante** — texto",
    ]);
    expect(r.problemas).toEqual([]);
    expect(r.descobertas.size).toBe(2);
  });

  it("acusa bullet colado em texto sem newline (caso real do #57)", () => {
    const r = analisarBacklog([
      "- **2026-12-06 · P2-5 paridade** — fechou com a lista nova.- **2026-12-05 · P0-5 módulo** — colado",
    ]);
    expect(r.problemas).toHaveLength(1);
    expect(r.problemas[0]).toContain(":1 bullet colado");
  });

  it("acusa bullet colado em outro bullet (linha que já começa com `- **`)", () => {
    const r = analisarBacklog(["- **2026-12-05 · alpha**- **2026-12-06 · beta**"]);
    expect(r.problemas).toHaveLength(1);
    expect(r.problemas[0]).toContain(":1 bullet colado");
    expect(r.descobertas.size).toBe(1);
  });

  it("acusa bullet duplicado", () => {
    const r = analisarBacklog([
      "- **2026-12-05 · alpha** — texto",
      "- **2026-12-05 · alpha** — texto",
    ]);
    expect(r.problemas).toEqual(["docs/evolution/backlog.md:2 bullet repetido (já em :1)"]);
  });

  it("aceita a linha que o guard antigo pulava quando o bullet abre a linha", () => {
    const r = analisarBacklog(["- **2026-12-06 · beta** — sozinho na linha"]);
    expect(r.problemas).toEqual([]);
    expect(r.descobertas.size).toBe(1);
  });

  it("recusa a volta da seção `## Descobertas` (agora é arquivo por rodada)", () => {
    const r = analisarBacklog(["## Descobertas", "", "- **2026-12-06 · alpha** — texto"]);
    expect(r.problemas.some((p) => p.includes("seção \"## Descobertas\" voltou"))).toBe(true);
  });
});

describe("analisarMetrics", () => {
  const amostra = (at, commit = "abcdef1") => ({ at, commit, loc_total: 1 });

  it("aceita uma amostra por arquivo", () => {
    const r = analisarMetrics([
      { nome: "2026-12-09T20-04-56-03-00-abcdef1.json", conteudo: JSON.stringify(amostra("2026-12-09T20:04:56-03:00")) },
      { nome: "2026-12-09T21-11-29-03-00-abcdef1.json", conteudo: JSON.stringify(amostra("2026-12-09T21:11:29-03:00")) },
    ]);
    expect(r.problemas).toEqual([]);
    expect(r.ultima).toBe("2026-12-09T21:11:29-03:00");
  });

  it("acusa nome fora do padrão, JSON inválido e at repetido", () => {
    const r = analisarMetrics([
      { nome: "foo.json", conteudo: "{}" },
      { nome: "2026-12-09T20-04-56-03-00-abcdef1.json", conteudo: "nao-json" },
      { nome: "2026-12-09T21-11-29-03-00-abcdef1.json", conteudo: JSON.stringify(amostra("2026-12-09T21:11:29-03:00")) },
      { nome: "2026-12-09T21-12-00-03-00-abcdef2.json", conteudo: JSON.stringify(amostra("2026-12-09T21:11:29-03:00")) },
    ]);
    expect(r.problemas.some((p) => p.includes("nome fora do padrão"))).toBe(true);
    expect(r.problemas.some((p) => p.includes("não é JSON válido"))).toBe(true);
    expect(r.problemas.some((p) => p.includes("amostra duplicada"))).toBe(true);
  });
});

describe("analisarDiscoveries", () => {
  it("aceita descoberta com data no nome e no cabeçalho", () => {
    const r = analisarDiscoveries([
      { nome: "2026-12-09-p2-4-secao-unica.md", conteudo: "- **2026-12-09 · P2-4 seção única.** corpo\n" },
    ]);
    expect(r.problemas).toEqual([]);
    expect(r.total).toBe(1);
  });

  it("acusa data divergente entre nome e cabeçalho", () => {
    const r = analisarDiscoveries([
      { nome: "2026-12-08-p2-4-secao-unica.md", conteudo: "- **2026-12-09 · P2-4 seção única.** corpo\n" },
    ]);
    expect(r.problemas.some((p) => p.includes("data do nome"))).toBe(true);
  });

  it("acusa descoberta sem o cabeçalho esperado", () => {
    const r = analisarDiscoveries([{ nome: "2026-12-09-x.md", conteudo: "# outra coisa\n" }]);
    expect(r.problemas.some((p) => p.includes("primeira linha deveria ser"))).toBe(true);
  });
});

describe("analisarMemoryBaseline", () => {
  const linha = (extra = {}) =>
    JSON.stringify({
      at: "2026-12-12T16:14:00.000Z",
      label: "idle",
      processes: 13,
      roots: 3,
      cores: 24,
      ws_mb: { min: 494.9, avg: 496.5, max: 498.2 },
      private_mb: { min: 3520.1, avg: 3540.3, max: 3561.8 },
      cpu_pct_all_cores: 1.67,
      cpu_pct_one_core: 40.08,
      ...extra,
    });

  it("aceita uma amostra por linha, com newline final", () => {
    const r = analisarMemoryBaseline(`${linha()}\n${linha({ at: "2026-12-13T10:00:00.000Z" })}\n`);
    expect(r.problemas).toEqual([]);
    expect(r.total).toBe(2);
    expect(r.ultima).toBe("2026-12-13T10:00:00.000Z");
  });

  it("acusa linha truncada, `at` ausente e amostra duplicada", () => {
    const r = analisarMemoryBaseline(
      ['{"at":"2026-12-12T16:14', linha(), linha(), JSON.stringify({ label: "idle" })].join("\n"),
    );
    expect(r.problemas.some((p) => p.includes("não é JSON válido"))).toBe(true);
    expect(r.problemas.some((p) => p.includes("amostra duplicada"))).toBe(true);
    expect(r.problemas.some((p) => p.includes('falta o campo "at"'))).toBe(true);
    expect(r.total).toBe(1);
  });

  it("acusa faixa fora de ordem (controle negativo: min > avg é erro)", () => {
    const r = analisarMemoryBaseline(linha({ ws_mb: { min: 500, avg: 496.5, max: 498.2 } }));
    expect(r.problemas).toHaveLength(1);
    expect(r.problemas[0]).toContain("ws_mb fora de ordem");
  });

  it("acusa avg > max e faixa incompleta", () => {
    const fora = analisarMemoryBaseline(linha({ private_mb: { min: 1, avg: 9, max: 2 } }));
    expect(fora.problemas.some((p) => p.includes("private_mb fora de ordem"))).toBe(true);

    const incompleta = analisarMemoryBaseline(linha({ private_mb: { min: 1, max: 2 } }));
    expect(incompleta.problemas.some((p) => p.includes("min/avg/max numéricos"))).toBe(true);
  });

  it("exige contagem inteira positiva e CPU não negativa", () => {
    const zero = analisarMemoryBaseline(linha({ processes: 0 }));
    expect(zero.problemas.some((p) => p.includes("processes precisa ser inteiro > 0"))).toBe(true);

    const negativa = analisarMemoryBaseline(linha({ cpu_pct_all_cores: -1 }));
    expect(negativa.problemas.some((p) => p.includes("cpu_pct_all_cores precisa ser número ≥ 0"))).toBe(true);
  });

  it("tolera campo ausente (amostra antiga continua válida)", () => {
    const r = analisarMemoryBaseline(
      '{"at":"2026-12-08T12:05:34.009Z","processes":13,"ws_mb":{"min":763.5,"avg":765.3,"max":767.5}}\n',
    );
    expect(r.problemas).toEqual([]);
    expect(r.total).toBe(1);
  });
});
