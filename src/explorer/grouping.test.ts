import { describe, expect, it } from "vitest";

import { groupEntries } from "./grouping";
import type { ExplorerEntry } from "./types";

function entry(name: string, over: Partial<ExplorerEntry> = {}): ExplorerEntry {
  const dot = name.lastIndexOf(".");
  return {
    name,
    path: `/x/${name}`,
    isDir: false,
    isSymlink: false,
    isHidden: false,
    sizeBytes: 10,
    modifiedUnixMs: 1,
    extension: dot > 0 ? name.slice(dot + 1) : null,
    readonly: false,
    ...over,
  };
}

const labels = (groups: ReturnType<typeof groupEntries>) => groups.map(g => g.label);

describe("groupEntries", () => {
  it("agrupa por tipo com pastas primeiro, preservando a ordem dos itens", () => {
    const groups = groupEntries(
      [entry("docs", { isDir: true, extension: null }), entry("b.png"), entry("a.pdf"), entry("c.png"), entry("LICENSE")],
      "type",
      "name",
      "asc",
    );
    expect(labels(groups)).toEqual(["Pastas", "Arquivos PDF", "Arquivos PNG", "Arquivos sem extensão"]);
    expect(groups[2].entries.map(e => e.name)).toEqual(["b.png", "c.png"]);
  });

  it("agrupa por inicial sem acento e inverte com a ordenação por nome", () => {
    const items = [entry("Água"), entry("ana"), entry("2024"), entry("_tmp"), entry("zeta")];
    const asc = groupEntries(items, "name", "name", "asc");
    expect(labels(asc)).toEqual(["Símbolos", "0 – 9", "A", "Z"]);
    expect(asc[2].entries).toHaveLength(2);
    expect(labels(groupEntries(items, "name", "name", "desc"))).toEqual(["Z", "A", "0 – 9", "Símbolos"]);
  });

  it("agrupa por data relativa e deixa data indisponível no fim", () => {
    const now = new Date(2026, 5, 17, 12);
    const at = (y: number, m: number, d: number) => ({ modifiedUnixMs: new Date(y, m, d, 9).getTime() });
    const items = [
      entry("sem", { modifiedUnixMs: null }),
      entry("velho", at(2020, 0, 1)),
      entry("ano", at(2026, 1, 1)),
      entry("mes", at(2026, 5, 2)),
      entry("semana", at(2026, 5, 15)),
      entry("ontem", at(2026, 5, 16)),
      entry("hoje", at(2026, 5, 17)),
    ];
    const newestFirst = ["Hoje", "Ontem", "Nesta semana", "Neste mês", "Neste ano", "Anos anteriores"];
    expect(labels(groupEntries(items, "modified", "name", "asc", now))).toEqual([...newestFirst, "Data indisponível"]);
    expect(labels(groupEntries(items, "modified", "modified", "asc", now))).toEqual([
      ...[...newestFirst].reverse(),
      "Data indisponível",
    ]);
  });

  it("separa zero real de tamanho indisponível", () => {
    const groups = groupEntries(
      [entry("vazio", { sizeBytes: 0 }), entry("sem", { sizeBytes: null }), entry("iso", { sizeBytes: 2 * 1024 ** 3 })],
      "size",
      "name",
      "asc",
    );
    expect(labels(groups)).toEqual(["Enormes (acima de 1 GB)", "Vazios (0 B)", "Tamanho indisponível"]);
  });
});
