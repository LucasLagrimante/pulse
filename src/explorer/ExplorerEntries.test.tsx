import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { ExplorerEntries } from "./ExplorerEntries";
import type { DirectoryListing, ExplorerEntry, ExplorerTab } from "./types";

function makeEntry(overrides: Partial<ExplorerEntry> = {}): ExplorerEntry {
  return {
    name: "arquivo.txt",
    path: "C:\\Users\\dev\\arquivo.txt",
    isDir: false,
    isSymlink: false,
    isHidden: false,
    sizeBytes: 2048,
    modifiedUnixMs: 1_700_000_000_000,
    extension: "txt",
    readonly: false,
    ...overrides,
  };
}

function makeListing(overrides: Partial<DirectoryListing> = {}): DirectoryListing {
  return {
    path: "C:\\Users\\dev",
    parentPath: "C:\\Users",
    breadcrumbs: [{ name: "dev", path: "C:\\Users\\dev" }],
    entries: [],
    truncated: false,
    totalSeen: 0,
    dirCount: 0,
    fileCount: 0,
    ...overrides,
  };
}

function makeTab(overrides: Partial<ExplorerTab> = {}): ExplorerTab {
  return {
    id: "tab-1",
    title: "dev",
    currentPath: "C:\\Users\\dev",
    history: ["C:\\Users\\dev"],
    historyIndex: 0,
    listing: makeListing(),
    loading: false,
    error: null,
    selectedPath: null,
    searchResults: null,
    searchLoading: false,
    searchQueryApplied: null,
    searchTotal: 0,
    searchPartial: false,
    ...overrides,
  };
}

function renderEntries(props: Partial<Parameters<typeof ExplorerEntries>[0]> = {}) {
  const handlers = {
    onSelectEntry: vi.fn(),
    onOpenEntry: vi.fn(),
    onSortClick: vi.fn(),
    onContextMenu: vi.fn(),
    onEntryKeyDown: vi.fn(),
    onReload: vi.fn(),
    onNavigate: vi.fn(),
  };
  render(
    <ExplorerEntries
      activeTab={makeTab()}
      visibleEntries={[]}
      viewMode="list"
      sortCol="name"
      sortDir="asc"
      filterQuery=""
      defaultPath={"C:\\Users\\dev"}
      {...handlers}
      {...props}
    />,
  );
  return handlers;
}

describe("ExplorerEntries — estados vazios", () => {
  it("mostra leitura em andamento enquanto a pasta carrega", () => {
    renderEntries({ activeTab: makeTab({ loading: true }) });
    expect(screen.getByRole("status")).toHaveTextContent("Lendo diretório…");
  });

  it("mostra o erro real com ação de tentar novamente e volta para o início", () => {
    const handlers = renderEntries({ activeTab: makeTab({ error: "Acesso negado." }) });
    expect(screen.getByRole("alert")).toHaveTextContent("Acesso negado.");
    fireEvent.click(screen.getByRole("button", { name: "Tentar novamente" }));
    expect(handlers.onReload).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Voltar para Início" }));
    expect(handlers.onNavigate).toHaveBeenCalledWith("C:\\Users\\dev");
  });

  it("distingue pasta vazia de filtro sem resultado", () => {
    renderEntries();
    expect(screen.getByText("Esta pasta está vazia.")).toBeInTheDocument();
  });

  it("explica quando o filtro não casa com nada", () => {
    renderEntries({ filterQuery: "nao-existe" });
    expect(screen.getByText("Nenhum item corresponde ao filtro informado.")).toBeInTheDocument();
  });
});

describe("ExplorerEntries — lista e grade", () => {
  const folder = makeEntry({ name: "docs", path: "C:\\Users\\dev\\docs", isDir: true, extension: null, sizeBytes: null });
  const file = makeEntry({ name: "notas.md", path: "C:\\Users\\dev\\notas.md", extension: "md" });

  it("renderiza a tabela com tamanho formatado e seleção por clique", () => {
    const handlers = renderEntries({ visibleEntries: [folder, file] });
    expect(screen.getByRole("table")).toBeInTheDocument();
    expect(screen.getByText("docs")).toBeInTheDocument();
    expect(screen.getByText("2,0 KB")).toBeInTheDocument();
    expect(screen.getByText("—")).toBeInTheDocument();

    fireEvent.click(screen.getByText("notas.md"));
    expect(handlers.onSelectEntry).toHaveBeenCalledWith("C:\\Users\\dev\\notas.md");

    fireEvent.doubleClick(screen.getByText("notas.md"));
    expect(handlers.onOpenEntry).toHaveBeenCalledWith(file);
  });

  it("troca para grade e mantém abrir/selecionar por item", () => {
    const handlers = renderEntries({ visibleEntries: [folder, file], viewMode: "grid" });
    const items = screen.getAllByRole("listitem");
    expect(items).toHaveLength(2);
    fireEvent.click(screen.getByText("docs"));
    expect(handlers.onSelectEntry).toHaveBeenCalledWith("C:\\Users\\dev\\docs");
    fireEvent.doubleClick(screen.getByText("docs"));
    expect(handlers.onOpenEntry).toHaveBeenCalledWith(folder);
  });

  it("pede ordenação pela coluna clicada", () => {
    const handlers = renderEntries({ visibleEntries: [folder, file] });
    fireEvent.click(screen.getByRole("button", { name: /Tamanho/ }));
    expect(handlers.onSortClick).toHaveBeenCalledWith("size");
  });

  it("permite arrastar itens locais para fora e ignora locais virtuais smb://", () => {
    const onStartDrag = vi.fn();
    const virtualShare = makeEntry({
      name: "Servidor",
      path: "smb://servidor/share",
      isDir: true,
      extension: null,
      sizeBytes: null,
    });
    renderEntries({ visibleEntries: [file, virtualShare], onStartDrag });

    const fileRow = screen.getByText("notas.md").closest("tr")!;
    expect(fileRow).toHaveAttribute("draggable", "true");
    fireEvent.dragStart(fileRow);
    expect(onStartDrag).toHaveBeenCalledWith(file);

    onStartDrag.mockClear();
    const virtualRow = screen.getByText("Servidor").closest("tr")!;
    expect(virtualRow).toHaveAttribute("draggable", "false");
    fireEvent.dragStart(virtualRow);
    expect(onStartDrag).not.toHaveBeenCalled();
  });
});
