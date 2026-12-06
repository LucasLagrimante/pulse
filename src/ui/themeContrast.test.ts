import { describe, expect, it } from "vitest";

/**
 * Contraste dos tokens de texto (P1-5). A auditoria visual não escala para
 * medir 5 níveis de texto × 3 superfícies × 2 temas a cada rodada, então a
 * regra de WCAG AA (4,5:1 para texto normal) fica aqui, lendo os valores reais
 * de `theme-tokens.css`: trocar um hex por outro abaixo do mínimo quebra o
 * teste antes de chegar na tela.
 *
 * O CSS vem do disco por `node:fs` importado dinamicamente (o projeto roda em
 * jsdom sem `@types/node`), com caminho relativo ao diretório do projeto —
 * `import.meta.url` neste ambiente não é `file:` e `readFileSync` recusaria.
 */

const TOKENS_TEXTO = [
  "neu-text-title",
  "neu-text-primary",
  "neu-text-secondary",
  "neu-text-muted",
  "neu-text-caption",
] as const;
const TOKENS_SUPERFICIE = ["neu-surface", "neu-surface-sunken", "neu-surface-raised"] as const;
const ARQUIVO = "src/styles/theme/theme-tokens.css";

type LeitorFs = { readFileSync: (caminho: string, encoding: "utf8") => string };

async function lerCss(): Promise<string> {
  const fs = (await import("node:fs" as string)) as LeitorFs;
  const raiz = (globalThis as { process?: { cwd: () => string } }).process?.cwd?.() ?? ".";
  return fs.readFileSync(`${raiz}/${ARQUIVO}`, "utf8");
}

function blocoDoTema(css: string, tema: string): string {
  const inicio = css.indexOf(`[data-theme="${tema}"] {`);
  if (inicio < 0) throw new Error(`tema ${tema} ausente em theme-tokens.css`);
  const abre = css.indexOf("{", inicio);
  let profundidade = 0;
  for (let i = abre; i < css.length; i += 1) {
    if (css[i] === "{") profundidade += 1;
    if (css[i] === "}") {
      profundidade -= 1;
      if (profundidade === 0) return css.slice(abre + 1, i);
    }
  }
  throw new Error(`bloco ${tema} sem fechamento`);
}

function tokens(bloco: string, nomes: readonly string[]): Record<string, string> {
  const saida: Record<string, string> = {};
  for (const nome of nomes) {
    const achado = new RegExp(`--${nome}:\\s*(#[0-9a-fA-F]{3,8})`).exec(bloco);
    if (!achado) throw new Error(`token --${nome} ausente`);
    saida[nome] = achado[1];
  }
  return saida;
}

function canal(valor: number): number {
  const c = valor / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

export function luminancia(hex: string): number {
  const n = parseInt(hex.slice(1), 16);
  return 0.2126 * canal((n >> 16) & 255) + 0.7152 * canal((n >> 8) & 255) + 0.0722 * canal(n & 255);
}

export function contraste(a: string, b: string): number {
  const [claro, escuro] = [luminancia(a), luminancia(b)].sort((x, y) => y - x);
  return (claro + 0.05) / (escuro + 0.05);
}

async function tokensDoTema(tema: string): Promise<Record<string, string>> {
  return tokens(blocoDoTema(await lerCss(), tema), [...TOKENS_TEXTO, ...TOKENS_SUPERFICIE]);
}

describe("contraste dos tokens de texto", () => {
  for (const tema of ["light", "dark"]) {
    for (const superficie of TOKENS_SUPERFICIE) {
      for (const texto of TOKENS_TEXTO) {
        it(`${tema}: --${texto} sobre --${superficie} ≥ 4.5:1`, async () => {
          const doTema = await tokensDoTema(tema);
          expect(Number(contraste(doTema[texto], doTema[superficie]).toFixed(2))).toBeGreaterThanOrEqual(4.5);
        });
      }
    }

    it(`${tema}: muted continua mais forte que caption`, async () => {
      const doTema = await tokensDoTema(tema);
      const fundo = doTema["neu-surface"];
      expect(contraste(doTema["neu-text-muted"], fundo)).toBeGreaterThan(
        contraste(doTema["neu-text-caption"], fundo),
      );
    });
  }
});
