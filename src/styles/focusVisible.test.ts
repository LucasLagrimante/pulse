import { describe, expect, it } from "vitest";

/**
 * Guarda do P1-5 · foco visível.
 *
 * Vários componentes neutralizam o outline (`outline: none`) para desenhar o
 * próprio indicador. Isso só é legítimo quando o mesmo arquivo devolve uma regra
 * `:focus-visible` (anel por box-shadow ou borda). Sem ela, o controle focável
 * fica invisível para quem navega por teclado.
 *
 * Mesmo padrão do `cssBudget.test.ts`: o CSS é lido do disco via `node:fs`
 * carregado dinamicamente, porque o Vitest em jsdom zera o conteúdo de `.css`
 * importado. `import.meta.url` não é `file:` neste ambiente, então o caminho de
 * `src/` sai de `process.cwd()`.
 */

type EntradaDir = {
  name: string;
  isDirectory: () => boolean;
  isFile: () => boolean;
};

type LeitorFs = {
  readFileSync: (caminho: string, encoding: "utf8") => string;
  readdirSync: (caminho: string, opcoes: { withFileTypes: true }) => EntradaDir[];
};

const REMOCAO_DE_OUTLINE = /outline\s*:\s*none/;
const INDICADOR_DE_FOCO = /:focus-visible/;

/** `process` não está tipado (sem @types/node no tsconfig), mas existe no runtime. */
function diretorioAtual(): string {
  const global = globalThis as unknown as { process?: { cwd: () => string } };
  return global.process?.cwd?.() ?? ".";
}

function arquivosCss(diretorio: string, fs: LeitorFs): string[] {
  const achados: string[] = [];
  for (const entrada of fs.readdirSync(diretorio, { withFileTypes: true })) {
    const caminho = `${diretorio}/${entrada.name}`;
    if (entrada.isDirectory()) {
      achados.push(...arquivosCss(caminho, fs));
    } else if (entrada.isFile() && entrada.name.endsWith(".css")) {
      achados.push(caminho);
    }
  }
  return achados;
}

describe("foco visível", () => {
  it("todo `outline: none` em src/ tem um `:focus-visible` no mesmo arquivo", async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const raiz = diretorioAtual();
    const infratores: string[] = [];

    for (const arquivo of arquivosCss(`${raiz}/src`, fs)) {
      const texto = fs.readFileSync(arquivo, "utf8");
      if (!REMOCAO_DE_OUTLINE.test(texto)) continue;
      if (!INDICADOR_DE_FOCO.test(texto)) {
        infratores.push(arquivo.slice(raiz.length + 1));
      }
    }

    expect(
      infratores,
      `arquivos com outline: none sem :focus-visible: ${JSON.stringify(infratores)}`
    ).toEqual([]);
  });
});
