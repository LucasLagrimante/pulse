import { describe, expect, it } from "vitest";

/**
 * Invariante de fonte · 2026-12-11.
 *
 * A issue #72 mediu quatro cópias do mesmo wrapper `OpenProcess` +
 * `QueryFullProcessImageNameW` espalhadas por tray, dock, launcher e portas de
 * desenvolvimento — a do tray ainda lia caminho com buffer de 512 caracteres, e
 * processo com caminho longo aparecia sem identidade. A dedupe deixou um único
 * resolvedor em `src-tauri/src/process_identity.rs` (`image_path` /
 * `image_path_lower`, buffer de 32 KiB).
 *
 * O que essa dedupe não travava era a volta da cópia: nada impede um módulo
 * novo de declarar as mesmas duas funções da `kernel32`. Como a duplicata
 * compila e funciona no caminho feliz, ela só aparece quando o próximo processo
 * de caminho longo perde o nome — o defeito chega na tela, não no gate.
 *
 * A varredura é textual de propósito: teste de comportamento por chamador só
 * cobre os chamadores que existem hoje. `QueryFullProcessImageNameW` é a API que
 * lê o caminho, então quem copiar a resolução precisa chamá-la; a regra é "esse
 * nome aparece em um arquivo só".
 *
 * O texto vem do disco porque o projeto roda em jsdom sem `@types/node` no
 * `tsconfig` (mesmo caminho de `src/copyPlaceholders.test.ts` e
 * `src/styles/cssBudget.test.ts`).
 */
const API = "QueryFullProcessImageNameW";
const DONO = "src-tauri/src/process_identity.rs";

type Arquivo = { caminho: string; conteudo: string };
type Entrada = { name: string; isDirectory: () => boolean; isFile: () => boolean };
type LeitorFs = {
  readdirSync: (caminho: string, opcoes: { withFileTypes: true }) => Entrada[];
  readFileSync: (caminho: string, encoding: "utf8") => string;
};

function normalizar(caminho: string): string {
  return caminho.replace(/\\/g, "/");
}

/**
 * Arquivos, fora do dono, que citam a API. Puro para o controle negativo provar
 * que a varredura acusa: uma regra que nunca encontra nada também "passa".
 */
function ofensores(arquivos: Arquivo[], dono: string = DONO, token: string = API): string[] {
  const alvo = normalizar(dono);
  return arquivos
    .filter((arquivo) => {
      const caminho = normalizar(arquivo.caminho);
      return caminho !== alvo && !caminho.endsWith(`/${alvo}`);
    })
    .filter((arquivo) => arquivo.conteudo.includes(token))
    .map((arquivo) => normalizar(arquivo.caminho))
    .sort();
}

function raiz(): string {
  const processo = (globalThis as { process?: { cwd: () => string } }).process;
  return normalizar(processo ? processo.cwd() : ".");
}

function fontesRust(
  caminho: string,
  base: string,
  fs: LeitorFs,
  achados: Arquivo[] = [],
): Arquivo[] {
  for (const entrada of fs.readdirSync(caminho, { withFileTypes: true })) {
    const completo = `${caminho}/${entrada.name}`;
    if (entrada.isDirectory()) {
      fontesRust(completo, base, fs, achados);
    } else if (entrada.isFile() && entrada.name.endsWith(".rs")) {
      achados.push({
        caminho: completo.slice(base.length + 1),
        conteudo: fs.readFileSync(completo, "utf8"),
      });
    }
  }
  return achados;
}

describe("identidade de processos", () => {
  it("acusa cópia da API fora do resolvedor único", () => {
    const arquivos: Arquivo[] = [
      { caminho: "src-tauri/src/tray.rs", conteudo: `let ok = unsafe { ${API}(…) };` },
      { caminho: "src-tauri/src/process_identity.rs", conteudo: `let ok = unsafe { ${API}(…) };` },
      { caminho: "src-tauri/src/cotas.rs", conteudo: "let x = 1;" },
    ];
    expect(ofensores(arquivos)).toEqual(["src-tauri/src/tray.rs"]);
  });

  it("casa o dono mesmo com separador do Windows", () => {
    const arquivos: Arquivo[] = [
      { caminho: "C:\\repo\\src-tauri\\src\\process_identity.rs", conteudo: API },
    ];
    expect(ofensores(arquivos)).toEqual([]);
  });

  it("só process_identity.rs resolve o caminho do processo", async () => {
    const fs = (await import("node:fs" as string)) as LeitorFs;
    const base = `${raiz()}/src-tauri/src`;
    const arquivos = fontesRust(base, raiz(), fs);

    // Varredura vazia passaria sem medir nada: o crate tem dezenas de módulos.
    expect(arquivos.length).toBeGreaterThan(50);
    const dono = arquivos.find((arquivo) => normalizar(arquivo.caminho) === DONO);
    expect(dono, `arquivo dono ausente: ${DONO}`).toBeDefined();
    expect(dono?.conteudo).toContain(API);
    expect(ofensores(arquivos)).toEqual([]);
  });
});
