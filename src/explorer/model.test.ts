import { describe, expect, it } from "vitest";

import {
  canDragEntryOut,
  entryTypeLabel,
  folderTitleFromPath,
  formatErrorMessage,
  formatExplorerSize,
  isPathPinned,
  movePinByOffset,
  parseNetworkAuthRequest,
  pathsEqual,
  reorderPinsList,
  sortExplorerEntries,
} from "./model";
import type { ExplorerEntry } from "./types";

function makeEntry(overrides: Partial<ExplorerEntry> = {}): ExplorerEntry {
  return {
    name: "arquivo.txt",
    path: "C:\\Users\\dev\\arquivo.txt",
    isDir: false,
    isSymlink: false,
    isHidden: false,
    sizeBytes: 1024,
    modifiedUnixMs: 1_700_000_000_000,
    extension: "txt",
    readonly: false,
    ...overrides,
  };
}

describe("explorer model — pathsEqual", () => {
  it("compara caminhos do Windows sem diferenciar caixa nem separador final", () => {
    expect(pathsEqual("C:\\Users\\Dev\\", "c:/users/dev")).toBe(true);
    expect(pathsEqual("D:", "D:\\")).toBe(true);
    expect(pathsEqual("C:\\Users\\dev\\a", "C:\\Users\\dev\\b")).toBe(false);
  });

  it("trata caminho UNC como caminho de Windows", () => {
    expect(pathsEqual("\\\\servidor\\share\\pasta\\", "\\\\SERVIDOR\\SHARE\\pasta")).toBe(true);
  });

  it("mantém caminhos POSIX sensíveis a caixa", () => {
    expect(pathsEqual("/home/dev/projetos/", "/home/dev/projetos")).toBe(true);
    expect(pathsEqual("/home/dev", "/home/Dev")).toBe(false);
  });

  it("nunca considera vazio igual a vazio", () => {
    expect(pathsEqual(null, null)).toBe(false);
    expect(pathsEqual("", "")).toBe(false);
    expect(pathsEqual(undefined, "/home/dev")).toBe(false);
  });
});

describe("explorer model — folderTitleFromPath", () => {
  it("usa o último segmento, a letra da unidade ou o rótulo padrão", () => {
    expect(folderTitleFromPath("")).toBe("Explorador");
    expect(folderTitleFromPath("/")).toBe("/");
    expect(folderTitleFromPath("C:\\")).toBe("C:");
    expect(folderTitleFromPath("D:")).toBe("D:");
    expect(folderTitleFromPath("/home/dev/projetos/")).toBe("projetos");
    expect(folderTitleFromPath("C:\\Users\\dev\\Downloads")).toBe("Downloads");
  });
});

describe("explorer model — sortExplorerEntries", () => {
  const dirB = makeEntry({ name: "beta", path: "C:\\b", isDir: true, extension: null, sizeBytes: null });
  const dirA = makeEntry({ name: "alpha", path: "C:\\a", isDir: true, extension: null, sizeBytes: null });
  const fileSmall = makeEntry({ name: "zeta.txt", path: "C:\\z", sizeBytes: 10 });
  const fileBig = makeEntry({ name: "alfa.txt", path: "C:\\al", sizeBytes: 4096 });

  it("mantém pastas antes de arquivos mesmo em ordem decrescente", () => {
    const sorted = sortExplorerEntries([fileSmall, dirB, fileBig, dirA], "name", "desc");
    expect(sorted.map(e => e.name)).toEqual(["beta", "alpha", "zeta.txt", "alfa.txt"]);
  });

  it("ordena por tamanho e por data com desempate pelo nome", () => {
    expect(sortExplorerEntries([fileBig, fileSmall], "size", "asc").map(e => e.name)).toEqual([
      "zeta.txt",
      "alfa.txt",
    ]);
    const older = makeEntry({ name: "antigo.txt", path: "C:\\o", modifiedUnixMs: 1 });
    const newer = makeEntry({ name: "novo.txt", path: "C:\\n", modifiedUnixMs: 2 });
    expect(sortExplorerEntries([older, newer], "modified", "desc").map(e => e.name)).toEqual([
      "novo.txt",
      "antigo.txt",
    ]);
    expect(
      sortExplorerEntries(
        [makeEntry({ name: "b", path: "C:\\b" }), makeEntry({ name: "a", path: "C:\\a" })],
        "modified",
        "asc",
      ).map(e => e.name),
    ).toEqual(["a", "b"]);
  });

  it("não muta a lista recebida", () => {
    const input = [fileBig, dirA];
    const sorted = sortExplorerEntries(input, "name", "asc");
    expect(input.map(e => e.name)).toEqual(["alfa.txt", "alpha"]);
    expect(sorted).not.toBe(input);
  });
});

describe("explorer model — rótulos e mensagens", () => {
  it("rotula tipo, tamanho e fixação de pasta", () => {
    expect(entryTypeLabel(makeEntry({ isDir: true }))).toBe("Pasta");
    expect(entryTypeLabel(makeEntry({ extension: "rs" }))).toBe("RS");
    expect(entryTypeLabel(makeEntry({ extension: null }))).toBe("Arquivo");
    expect(formatExplorerSize(1536)).toBe("1,5 KB");
    expect(formatExplorerSize(null)).toBe("Indisponível");
    expect(isPathPinned([{ name: "Projetos", path: "C:\\Users\\dev\\Projetos", pinnedAtUnixMs: 0 }], "c:/users/dev/projetos/")).toBe(true);
    expect(isPathPinned([], "C:\\Users\\dev")).toBe(false);
  });

  it("extrai a mensagem de erro real antes de cair no fallback", () => {
    expect(formatErrorMessage("falhou", "fallback")).toBe("falhou");
    expect(formatErrorMessage(new Error("sem permissão"), "fallback")).toBe("sem permissão");
    expect(formatErrorMessage({ codigo: 1 }, "fallback")).toBe("fallback");
    expect(formatErrorMessage("   ", "fallback")).toBe("fallback");
  });
});

describe("parseNetworkAuthRequest", () => {
  it("reads the credential request embedded in a backend error", () => {
    const err = `PULSE_SMB_AUTH:${JSON.stringify({
      path: "smb://DC/Diretoria",
      host: "DC",
      share: "Diretoria",
      mode: "native",
      message: "exige senha",
      savedRejected: true,
      username: "ana",
      domain: null,
    })}`;
    expect(parseNetworkAuthRequest(err)).toEqual({
      path: "smb://DC/Diretoria",
      host: "DC",
      share: "Diretoria",
      mode: "native",
      message: "exige senha",
      savedRejected: true,
      username: "ana",
      domain: null,
    });
  });

  it("ignores ordinary and malformed errors", () => {
    expect(parseNetworkAuthRequest("Permissão negada ao listar '/x'.")).toBeNull();
    expect(parseNetworkAuthRequest("PULSE_SMB_AUTH:{quebrado")).toBeNull();
    expect(parseNetworkAuthRequest(new Error("PULSE_SMB_AUTH:{}"))).toBeNull();
  });
});

describe("explorer model — reorderPinsList, movePinByOffset e canDragEntryOut", () => {
  const pins = [
    { name: "Alpha", path: "C:\\Alpha", pinnedAtUnixMs: 1 },
    { name: "Beta", path: "C:\\Beta", pinnedAtUnixMs: 2 },
    { name: "Gamma", path: "C:\\Gamma", pinnedAtUnixMs: 3 },
  ];

  it("reordena favoritos antes e depois do alvo sem mutar a lista original", () => {
    const movedBefore = reorderPinsList(pins, "C:\\Gamma", "C:\\Alpha", "before");
    expect(movedBefore.map(p => p.name)).toEqual(["Gamma", "Alpha", "Beta"]);
    expect(pins.map(p => p.name)).toEqual(["Alpha", "Beta", "Gamma"]);

    const movedAfter = reorderPinsList(pins, "C:\\Alpha", "C:\\Beta", "after");
    expect(movedAfter.map(p => p.name)).toEqual(["Beta", "Alpha", "Gamma"]);

    // Sem mudança real retorna a mesma referência
    expect(reorderPinsList(pins, "C:\\Alpha", "C:\\Beta", "before")).toBe(pins);
  });

  it("move favorito por deslocamento de teclado respeitando limites", () => {
    expect(movePinByOffset(pins, "C:\\Alpha", -1)).toBe(pins);
    expect(movePinByOffset(pins, "C:\\Gamma", 1)).toBe(pins);
    expect(movePinByOffset(pins, "C:\\Beta", -1).map(p => p.name)).toEqual([
      "Beta",
      "Alpha",
      "Gamma",
    ]);
    expect(movePinByOffset(pins, "C:\\Beta", 1).map(p => p.name)).toEqual([
      "Alpha",
      "Gamma",
      "Beta",
    ]);
  });

  it("permite arrastar itens locais e bloqueia locais virtuais smb://", () => {
    expect(canDragEntryOut(makeEntry({ path: "C:\\Users\\dev\\foto.png" }))).toBe(true);
    expect(canDragEntryOut(makeEntry({ path: "\\\\servidor\\share\\doc.pdf" }))).toBe(true);
    expect(canDragEntryOut(makeEntry({ path: "smb://servidor/share" }))).toBe(false);
    expect(canDragEntryOut(makeEntry({ path: "   " }))).toBe(false);
  });
});
