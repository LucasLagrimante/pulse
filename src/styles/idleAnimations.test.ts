import { describe, expect, it } from "vitest";

/**
 * Trava do #136 · animação infinita só atrelada a um estado.
 *
 * Uma animação CSS `infinite` sempre montada mantém o compositor produzindo
 * quadros durante toda a vida da janela visível, mesmo com o app ocioso e sem
 * nenhum IPC. Foi o que sobrou do anel do botão do assistente em repouso: ele
 * girava 6 s em laço para sempre (`assistant-fab-spin`), presente na janela
 * principal sempre que o beta `pulseAssistant` está ligado.
 *
 * O detector headless não vê esse custo: sem vsync a página não produz quadros
 * (`Frames` = 0 no `Performance.getMetrics`) e `TaskDuration` mede só a thread
 * principal — animação compositável zera nas duas. Por isso a trava é estática,
 * sobre o texto do CSS.
 *
 * Varredura, não teste por tela: lê todos os `.css` de `src/` com `node:fs`
 * carregado dinamicamente e caminho a partir de `process.cwd()`, o mesmo padrão
 * de `keyframesRepaint.test.ts` (o projeto roda em jsdom sem `@types/node`).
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

/**
 * Seletores aprovados: animação infinita que só existe dentro de um estado
 * (carregando/skeleton/spinner, tocando, executando, ditado, erro).
 * Seletor novo só entra aqui depois de provar que o elemento não existe em
 * repouso — e seletor que sumiu do CSS também reprova (entrada obsoleta).
 */
const ESTADOS_PERMITIDOS: readonly string[] = [
  // carregando / spinner / skeleton
  ".fe-spin",
  ".launcher-refresh-btn.is-spinning svg",
  ".ns-spin",
  ".pb-spin",
  ".sec-spin",
  ".sh-progress-indeterminate",
  ".sh-loading-spinner",
  ".sh-skeleton-box::after",
  ".un-spinner",
  ".lw-spinner",
  ".scan-spinner",
  ".disk-progress-fill-animated",
  ".disk-panel-loading-mark",
  ".disk-panel-loading-line::after",
  ".flyout-loading-tag",
  ".flyout-skeleton-value::after, .flyout-skeleton-box::after",
  ".flyout-quota-sync i",
  ".quota-history-loading i",
  ".quota-refreshing i",
  ".skeleton-line",
  ":where(.state-skeleton)",
  ".capacity-skeleton-fill",
  ".chart-loading-stats .stat-badge",
  ".toast-spinner",
  ".pulse-mark-loading .pulse-mark-signal",
  ".tray-flyout-container .flyout-loading-tag",
  ".tray-flyout-container .flyout-skeleton-value::after, .tray-flyout-container .flyout-skeleton-box::after",
  ".is-spinning",
  // estado de atividade: dock, mídia, disco, assistente
  ".shell-dock-item.is-launching .shell-dock-icon",
  ".shell-media-art.is-playing .shell-media-disc",
  ".shell-media-eq.is-playing i:nth-child(1)",
  ".shell-media-eq.is-playing i:nth-child(2)",
  ".shell-media-eq.is-playing i:nth-child(3)",
  ".shell-topbar-media-eq i:nth-child(1)",
  ".shell-topbar-media-eq i:nth-child(2)",
  ".shell-topbar-media-eq i:nth-child(3)",
  ".disk-capacity-critical .disk-capacity-health i, .disk-capacity-critical .disk-capacity-track i",
  ".disk-health-badge.critical i",
  ".assistant-fab.is-listening .assistant-fab-ring, .assistant-fab.is-thinking .assistant-fab-ring, .assistant-fab.is-transcribing .assistant-fab-ring",
  ".assistant-fab.is-listening::after",
  ".assistant-orb-ring",
  ".assistant-dots i",
  ".assistant-wave.is-thinking i, .assistant-wave.is-transcribing i",
  ".assistant-card-shimmer",
  ".dictation-dot.is-ready",
  ".dictation-spinner",
  ".dictation-wave.is-arming i",
  ".dictation-action-btn.is-suggest",
  ".voice-model-dot.is-loading",
  ".voice-model-dot.is-ready.is-busy",
];

/** Seletores de regras que declaram `infinite` na declaração de `animation`. */
export function animacoesInfinitas(css: string): string[] {
  const texto = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const achados: string[] = [];
  const re = /([^{}]+)\{([^{}]*infinite[^{}]*)\}/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(texto))) {
    const bruto = match[1].replace(/\s+/g, " ").trim();
    if (!bruto) continue;
    const seletor = bruto.includes("{") ? bruto.slice(bruto.lastIndexOf("{") + 1).trim() : bruto;
    if (seletor) achados.push(seletor);
  }
  return achados;
}

describe("animações infinitas em repouso", () => {
  it("acusa animação infinita fora de estado e ignora comentário e animação finita", () => {
    const semEstado = ".painel-resumo { animation: girar 6s linear infinite; }";
    expect(animacoesInfinitas(semEstado)).toEqual([".painel-resumo"]);

    const comEstado = `.x.is-loading i { animation: girar 1s linear infinite; }`;
    expect(animacoesInfinitas(comEstado)).toEqual([".x.is-loading i"]);

    const finita = `.x { animation: entrar 220ms ease-out; }`;
    expect(animacoesInfinitas(finita)).toEqual([]);

    const comentada = `/* .x { animation: girar 6s linear infinite; } */ .y { color: red; }`;
    expect(animacoesInfinitas(comentada)).toEqual([]);
  });

  it("todo `infinite` de src/ está atrelado a um estado aprovado", async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const raiz = diretorioAtual();
    const arquivos = arquivosCss(`${raiz}/src`, fs);
    // Guarda contra falso limpo: caminho errado não pode esvaziar a regra.
    expect(arquivos.length, "varredura sem arquivos CSS").toBeGreaterThan(50);

    const encontrados: string[] = [];
    for (const arquivo of arquivos) {
      const texto = fs.readFileSync(arquivo, "utf8");
      for (const seletor of animacoesInfinitas(texto)) {
        encontrados.push(seletor);
      }
    }
    expect(encontrados.length, "varredura sem regras infinitas").toBeGreaterThan(30);

    const orfaos = encontrados.filter((seletor) => !ESTADOS_PERMITIDOS.includes(seletor));
    expect(orfaos, "animação infinita sem estado: pare em repouso ou justifique na allowlist").toEqual([]);

    const obsoletos = ESTADOS_PERMITIDOS.filter((seletor) => !encontrados.includes(seletor));
    expect(obsoletos, "entrada da allowlist que não existe mais no CSS").toEqual([]);
  });
});
