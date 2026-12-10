import { describe, expect, it } from "vitest";

/**
 * Trava do P1-5 (resíduo). Revisar componente por componente não acha o modal
 * que nascer depois: a varredura acha. Todo arquivo com `role="dialog"` precisa
 * do `DialogA11y`/`useDialogA11y` no próprio arquivo, senão `Esc`, foco inicial
 * e contenção de `Tab` voltam a depender de quem escreveu o componente lembrar.
 *
 * O texto vem do disco por `node:fs` (o Vitest não entrega o fonte de um `.tsx`
 * importado) e a raiz é o `cwd` do processo — `import.meta.url` não é `file:`
 * neste projeto.
 */
const ARQUIVOS = Object.keys(import.meta.glob("../**/*.tsx"))
  .filter(nome => !nome.endsWith(".test.tsx"))
  .map(paraCaminhoDeSrc);

/**
 * O `glob` devolve `./x.tsx` para arquivos desta pasta e `../x.tsx` para o
 * resto: montar o caminho só cortando `../` transforma `./StatePanel.tsx` em
 * `src/tatePanel.tsx` e a varredura morre com ENOENT em vez de medir.
 */
function paraCaminhoDeSrc(nome: string): string {
  const mesmaPasta = "./";
  const pastaAcima = "../";
  if (nome.startsWith(mesmaPasta)) return ["src/ui", nome.slice(mesmaPasta.length)].join("/");
  if (nome.startsWith(pastaAcima)) return ["src", nome.slice(pastaAcima.length)].join("/");
  return nome;
}

/** Overlays HUD do assistente: cartões sempre visíveis, sem ação de fechar. */
const SEM_FECHAMENTO = new Set(["src/assistant/AssistantOverlay.tsx"]);

type LeitorFs = { readFileSync: (caminho: string, encoding: "utf8") => string };

function raiz(): string {
  return (globalThis as { process?: { cwd: () => string } }).process?.cwd() ?? ".";
}

describe("trava de acessibilidade dos diálogos", () => {
  it("encontra os componentes do src", () => {
    expect(ARQUIVOS.length).toBeGreaterThan(50);
  });

  it('todo `role="dialog"` tem o teclado do diálogo no mesmo arquivo', async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const cwd = raiz();
    const pendentes: string[] = [];
    for (const arquivo of ARQUIVOS) {
      if (SEM_FECHAMENTO.has(arquivo)) continue;
      const texto = fs.readFileSync(`${cwd}/${arquivo}`, "utf8");
      if (!/role="dialog"/.test(texto)) continue;
      if (!/useDialogA11y|DialogA11y/.test(texto)) pendentes.push(arquivo);
    }
    expect(pendentes, `sem foco/Esc/Tab: ${JSON.stringify(pendentes)}`).toEqual([]);
  });
});
