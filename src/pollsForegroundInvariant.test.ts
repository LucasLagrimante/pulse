import { describe, expect, it } from "vitest";

/**
 * Trava do P2-1/#136: aba ou painel do `main` não pode continuar com poll ou
 * animação própria depois que a janela vai para a bandeja.
 *
 * A janela `main` só é suspensa (`TrySuspend`) e mantém a CPU em repouso se o
 * WebView ficar ocioso. A view da aba **continua montada** ao esconder a janela
 * — só navegar desmonta — então um `setInterval` sem guarda segue disparando
 * IPC e re-render em segundo plano. O padrão do projeto é o prop
 * `isForeground` (ou `document.visibilityState`); os arquivos das janelas do
 * Shell e do overlay do assistente ficam de fora porque não são o `main`.
 *
 * O teste varre o disco em vez de testar um componente: teste por tela cobre
 * só o que existe hoje e o próximo `setInterval` nasce sem guarda em silêncio.
 * O `glob` lista os arquivos e o texto vem do disco por `node:fs` dinâmico —
 * mesmo caminho de `src/styles/cssBudget.test.ts`, o projeto roda em jsdom sem
 * `@types/node` no `tsconfig`.
 */
const ISENTOS = [
  "src/ShellClockPopup.tsx",
  "src/ShellDock.tsx",
  "src/ShellDockWidgets.tsx",
  "src/assistant/AssistantOverlay.tsx",
  "src/assistant/MeetingPanel.tsx",
];

const TOKEN_DE_GUARDA = /isForeground|visibilityState/;
const TIMER = /setInterval\(/;

const NOMES = [
  ...Object.keys(import.meta.glob("./**/*.ts")),
  ...Object.keys(import.meta.glob("./**/*.tsx")),
].filter((nome) => !nome.includes(".test."));

/** `./App.tsx` → `src/App.tsx`, sem regex de prefixo. */
function paraCaminhoDeSrc(nome: string): string {
  const prefixo = "./";
  return nome.startsWith(prefixo) ? ["src", nome.slice(prefixo.length)].join("/") : nome;
}

type LeitorFs = { readFileSync: (caminho: URL, encoding: "utf8") => string };

async function ler(nome: string): Promise<string> {
  const fs = (await import("node:fs" as string)) as LeitorFs;
  return fs.readFileSync(new URL(nome, import.meta.url), "utf8");
}

/** Função pura: devolve os arquivos que agendam timer sem guarda de primeiro plano. */
function pollersSemGuarda(
  entradas: Array<{ arquivo: string; texto: string }>,
  isentos: string[],
): string[] {
  return entradas
    .filter((entrada) => !isentos.includes(entrada.arquivo))
    .filter((entrada) => TIMER.test(entrada.texto))
    .filter((entrada) => !TOKEN_DE_GUARDA.test(entrada.texto))
    .map((entrada) => entrada.arquivo);
}

describe("trava de poll fora do primeiro plano", () => {
  it("acusa timer sem guarda e ignora isento, guardado e arquivo sem timer", () => {
    const entradas = [
      { arquivo: "src/AbaNova.tsx", texto: "window.setInterval(() => load(), 2000);" },
      { arquivo: "src/AbaGuardada.tsx", texto: "if (isForeground === false) return;\nwindow.setInterval(f, 1000);" },
      { arquivo: "src/Visivel.tsx", texto: "if (document.visibilityState === 'hidden') return;\nsetInterval(f, 1000);" },
      { arquivo: "src/ShellDock.tsx", texto: "window.setInterval(settle, 500);" },
      { arquivo: "src/SemTimer.tsx", texto: "export const x = 1;" },
    ];

    expect(pollersSemGuarda(entradas, ["src/ShellDock.tsx"])).toEqual(["src/AbaNova.tsx"]);
  });

  it("nenhum arquivo de src agenda timer sem guarda fora dos isentos", async () => {
    const entradas: Array<{ arquivo: string; texto: string }> = [];
    for (const nome of NOMES) {
      entradas.push({ arquivo: paraCaminhoDeSrc(nome), texto: await ler(nome) });
    }

    // Guardas contra falso limpo: a varredura precisa achar o projeto inteiro e
    // cada isento precisa existir (renomear um arquivo reprova em vez de
    // esvaziar a regra).
    expect(entradas.length).toBeGreaterThan(50);
    expect(entradas.filter((entrada) => TIMER.test(entrada.texto)).length).toBeGreaterThan(14);
    for (const isento of ISENTOS) {
      expect(entradas.map((entrada) => entrada.arquivo)).toContain(isento);
    }

    expect(pollersSemGuarda(entradas, ISENTOS)).toEqual([]);
  });
});
