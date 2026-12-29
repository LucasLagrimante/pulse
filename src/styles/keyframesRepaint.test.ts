import { describe, expect, it } from "vitest";

/**
 * Guarda do P0 de repintura (issue #136) · keyframes que forçam trabalho por quadro.
 *
 * Animar custom property registrada (`@property`) ou geometria (`height`, `width`,
 * `top`, `left`, margens) dentro de `@keyframes` não é compositável: o navegador
 * recalcula estilo, layout e pintura a cada quadro, para sempre quando a animação
 * é `infinite`. Foi o custo do anel do FAB (`--fab-angle`, visível o tempo todo na
 * janela principal) e das barras de equalização do tocador (`height`).
 *
 * Gradiente cônico girando se faz com `transform: rotate`; barra que cresce e
 * encolhe, com `transform: scaleY` e `transform-origin` — o compositor anima sem
 * repintar.
 *
 * Varredura, não teste por tela: mede todos os `.css` de `src/`. Mesmo padrão do
 * `focusVisible.test.ts` — `node:fs` carregado dinamicamente e caminho a partir
 * de `process.cwd()`, porque `import.meta.url` não é `file:` neste ambiente.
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

const GEOMETRIA =
  /(^|[{;\s])((?:min-|max-)?(?:width|height)|inset(?:-(?:inline|block)(?:-(?:start|end))?)?|top|right|bottom|left|margin(?:-[a-z]+)?|padding(?:-[a-z]+)?|font-size|line-height|gap)\s*:/;
const CUSTOM_PROP = /(^|[{;\s])--[\w-]+\s*:/;

/**
 * Devolve os `@keyframes` cujo corpo anima geometria ou custom property.
 * `transform`, `opacity` e `filter` passam; `var(--x)` e `@property` fora de
 * keyframes também.
 */
export function keyframesQueForcamRepintura(css: string): string[] {
  const texto = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const achados: string[] = [];
  const re = /@keyframes\s+([\w-]+)/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(texto))) {
    const abre = texto.indexOf("{", match.index);
    if (abre < 0) break;
    let profundidade = 0;
    let i = abre;
    for (; i < texto.length; i++) {
      if (texto[i] === "{") profundidade++;
      else if (texto[i] === "}") {
        profundidade--;
        if (profundidade === 0) break;
      }
    }
    const corpo = texto.slice(abre + 1, i);
    if (GEOMETRIA.test(corpo) || CUSTOM_PROP.test(corpo)) achados.push(match[1]);
  }
  return achados;
}

describe("keyframes que forçam repintura", () => {
  it("acusa geometria e custom property, ignora transform/opacity e var()", () => {
    const misto = `@property --angulo { syntax: "<angle>"; inherits: false; initial-value: 0deg; }
      @keyframes suave { from { transform: scaleY(0.3); opacity: 0.5; } to { transform: scaleY(1); opacity: 1; } }
      @keyframes pintar { to { --angulo: 360deg; } }
      @keyframes crescer { 0% { height: 3px; } 100% { height: 10px; } }
      @keyframes deslizar { to { left: 10px; } }`;
    expect(keyframesQueForcamRepintura(misto)).toEqual(["pintar", "crescer", "deslizar"]);

    const soVar = `@keyframes girar { to { transform: rotate(var(--angulo)); } }`;
    expect(keyframesQueForcamRepintura(soVar)).toEqual([]);

    const borda = `@keyframes piscar { to { border-top-width: 2px; border-radius: 8px; background-position: 0 100%; } }`;
    expect(keyframesQueForcamRepintura(borda)).toEqual([]);

    const comentado = `@keyframes pintar { to { /* height: 4px; */ transform: none; } }`;
    expect(keyframesQueForcamRepintura(comentado)).toEqual([]);

    const emMedia = `@media (min-width: 1px) { @keyframes pintar { 50% { margin-top: 4px; } } }`;
    expect(keyframesQueForcamRepintura(emMedia)).toEqual(["pintar"]);
  });

  it("nenhum CSS de src/ anima geometria ou custom property em @keyframes", async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const raiz = diretorioAtual();
    const arquivos = arquivosCss(`${raiz}/src`, fs);
    // Guarda contra falso limpo: um caminho errado não pode esvaziar a regra.
    expect(arquivos.length, "varredura sem arquivos CSS").toBeGreaterThan(50);
    const infratores: string[] = [];

    for (const arquivo of arquivos) {
      const texto = fs.readFileSync(arquivo, "utf8");
      for (const nome of keyframesQueForcamRepintura(texto)) {
        infratores.push(`${arquivo.slice(raiz.length + 1)}: @keyframes ${nome}`);
      }
    }

    expect(
      infratores,
      `animações que repintam por quadro (use transform/opacity): ${JSON.stringify(infratores)}`
    ).toEqual([]);
  });
});
