import { describe, expect, it } from "vitest";

/**
 * Trava do P0-3 · 2026-11-30.
 *
 * `App.css` (6.105 linhas) e `identity.css` (5.244) foram divididos em regiões
 * contíguas em `src/styles/app/` e `src/styles/theme/`. A divisão é por bloco
 * contíguo porque o CSS é uma cascata única: reagrupar por seletor inverteria a
 * ordem e mudaria quem vence. Por isso o teste não compara nomes de arquivo —
 * só garante o orçamento e que as entradas permaneçam puras.
 *
 * O `glob` até enxerga o CSS, mas o Vitest zera o conteúdo de `.css` importado
 * (mesmo com `?raw`), então o texto vem do disco por `node:fs` carregado
 * dinamicamente: o projeto roda em jsdom sem `@types/node` no `tsconfig`.
 */
const LIMITE_LINHAS = 2000;
const ARQUIVOS = Object.keys(import.meta.glob("../**/*.css"));
const PARTES = ARQUIVOS.filter((nome) => nome.startsWith("./"));

/** `../app/x.css` → `src/styles/app/x.css`, sem regex de prefixo. */
function paraCaminhoDeSrc(nome: string): string {
  const prefixo = "../";
  return nome.startsWith(prefixo)
    ? ["src/styles", nome.slice(prefixo.length)].join("/")
    : nome;
}

type LeitorFs = { readFileSync: (caminho: URL, encoding: "utf8") => string };

async function ler(nome: string): Promise<string> {
  const fs = (await import("node:fs" as string)) as LeitorFs;
  return fs.readFileSync(new URL(nome, import.meta.url), "utf8");
}

function linhas(texto: string): number {
  const partes = texto.split("\n");
  if (partes.length > 0 && partes[partes.length - 1] === "") partes.pop();
  return partes.length;
}

describe("orçamento de CSS", () => {
  it("as 20 partes de src/styles estão presentes", () => {
    expect(ARQUIVOS.length).toBeGreaterThan(20);
    expect(PARTES.filter((nome) => nome.startsWith("./app/"))).toHaveLength(10);
    expect(PARTES.filter((nome) => nome.startsWith("./theme/"))).toHaveLength(10);
  });

  it(`nenhum CSS passa de ${LIMITE_LINHAS} linhas`, async () => {
    const grandes: Array<{ arquivo: string; linhas: number }> = [];
    for (const nome of ARQUIVOS) {
      const total = linhas(await ler(nome));
      if (total > LIMITE_LINHAS) {
        grandes.push({ arquivo: paraCaminhoDeSrc(nome), linhas: total });
      }
    }
    expect(grandes, `divida por domínio: ${JSON.stringify(grandes)}`).toEqual([]);
  });

  it("as entradas declaram apenas a ordem de cascata", async () => {
    for (const entrada of ["../App.css", "../identity.css"]) {
      const instrucoes = (await ler(entrada))
        .split("\n")
        .map((linha) => linha.trim())
        .filter((linha) => linha.length > 0 && !linha.startsWith("/*"));
      expect(instrucoes.length, `${entrada} precisa importar as partes`).toBeGreaterThan(0);
      for (const instrucao of instrucoes) {
        expect(instrucao, `${entrada} voltou a ter regra própria`).toMatch(
          /^@import "\.\/[A-Za-z0-9_/-]+\.css";$/
        );
      }
    }
  });
});
