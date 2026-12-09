import { describe, expect, it } from "vitest";

/**
 * Trava de copy (P2-4) · 2026-12-08.
 *
 * O item P2-4 fixou a regra "`(s)` não volta": toda contagem visível passa por
 * `quantia(n, um, muitos, zero)` (em `src/appShared.ts`), que escolhe singular
 * ou plural. Placeholders de debug — `item(ns) exibido(s)`, `cota(s) fixada(s)`,
 * `requisição(ões)` — sobravam em telas que não entraram no corte (Explorador de
 * arquivos, Beta, painéis da IA), todas montadas no front.
 *
 * A varredura é textual de propósito: um teste por tela só cobre o estado que o
 * fixture monta, e o placeholder reaparece no ramo que ninguém renderizou. O
 * padrão exige o parêntese completo (`(s)`, `(ns)`, `(ões)`), então código como
 * `Math.abs(s)` ou `emit(os)` não entra no filtro.
 *
 * O texto vem do disco porque o projeto roda em jsdom sem `@types/node` no
 * `tsconfig` (mesmo caminho de `src/styles/cssBudget.test.ts`).
 *
 * A varredura cobre também os `.rs` de `src-tauri/src`: resumos de auditoria, avisos
 * de progresso e diagnósticos saem do backend prontos para a tela, então o
 * placeholder publicado não pode ser corrigido pelo front — a contagem passa por
 * `crate::plural::contar`.
 */
const PLACEHOLDER = /(?<![.\w])[a-zà-ÿ]{2,}\((?:s|ns|ões)\)/;
/**
 * No Rust o mesmo padrão só vale dentro de um literal — `foo(s)` é chamada de
 * função, não copy. O regex exige as duas aspas na mesma linha.
 */
const PLACEHOLDER_RUST = /"[^"\n]*[a-zà-ÿ]{2,}\((?:s|ns|ões)\)[^"\n]*"/;
/** Linha de comentário pode citar a regra; `Math.abs(s)`/`.then(s)` não são copy. */
const COMENTARIO = /^\s*(\*|\/\*|\/\/|\{\/\*)/;

type Entrada = { name: string; isDirectory: () => boolean; isFile: () => boolean };
type LeitorFs = {
  readdirSync: (caminho: string, opcoes: { withFileTypes: true }) => Entrada[];
  readFileSync: (caminho: string, encoding: "utf8") => string;
};

function raiz(): string {
  const processo = (globalThis as { process?: { cwd: () => string } }).process;
  return processo ? processo.cwd() : ".";
}

function arquivosDeFonte(
  caminho: string,
  fs: LeitorFs,
  extensao: RegExp,
  achados: string[] = [],
): string[] {
  for (const entrada of fs.readdirSync(caminho, { withFileTypes: true })) {
    const completo = `${caminho}/${entrada.name}`;
    if (entrada.isDirectory()) {
      arquivosDeFonte(completo, fs, extensao, achados);
    } else if (entrada.isFile() && extensao.test(entrada.name) && !entrada.name.includes(".test.")) {
      achados.push(completo);
    }
  }
  return achados;
}

describe("copy das telas", () => {
  it("não usa placeholder (s)/(ns)/(ões) em texto visível", async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const base = `${raiz()}/src`;
    const ocorrencias: string[] = [];
    for (const arquivo of arquivosDeFonte(base, fs, /\.(ts|tsx)$/)) {
      const linhas = fs.readFileSync(arquivo, "utf8").split("\n");
      linhas.forEach((linha, indice) => {
        if (!COMENTARIO.test(linha) && PLACEHOLDER.test(linha)) {
          ocorrencias.push(`${arquivo.slice(base.length + 1)}:${indice + 1} ${linha.trim()}`);
        }
      });
    }
    expect(ocorrencias).toEqual([]);
  });

  it("não usa placeholder (s)/(ns)/(ões) no texto que o backend entrega pronto", async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const base = `${raiz()}/src-tauri/src`;
    const ocorrencias: string[] = [];
    for (const arquivo of arquivosDeFonte(base, fs, /\.rs$/)) {
      const linhas = fs.readFileSync(arquivo, "utf8").split("\n");
      linhas.forEach((linha, indice) => {
        // `http(s)` é esquema de URL, não contagem.
        const semEsquema = linha.replace(/https?\(s\)/g, "");
        if (!COMENTARIO.test(linha) && PLACEHOLDER_RUST.test(semEsquema)) {
          ocorrencias.push(`${arquivo.slice(base.length + 1)}:${indice + 1} ${linha.trim()}`);
        }
      });
    }
    expect(ocorrencias).toEqual([]);
  });
});
