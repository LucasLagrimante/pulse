import { describe, expect, it } from "vitest";
import { analisarBacklog } from "./evolution-logs.mjs";

const bullets = (linhas) => analisarBacklog(linhas).descobertas;

describe("analisarBacklog", () => {
  it("aceita bullets em linhas separadas", () => {
    const r = analisarBacklog([
      "## Descobertas",
      "",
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

  it("acusa bullet duplicado pelo union", () => {
    const r = analisarBacklog([
      "- **2026-12-05 · alpha** — texto",
      "- **2026-12-05 · alpha** — texto",
    ]);
    expect(r.problemas).toEqual([
      "docs/evolution/backlog.md:2 bullet repetido (já em :1) — merge union duplicou texto?",
    ]);
  });

  it("aceita a linha que o guard antigo pulava quando o bullet abre a linha", () => {
    const r = analisarBacklog(["- **2026-12-06 · beta** — sozinho na linha"]);
    expect(r.problemas).toEqual([]);
    expect(r.descobertas.size).toBe(1);
  });
});
