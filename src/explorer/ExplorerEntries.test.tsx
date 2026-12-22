import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { ExplorerEntries } from "./ExplorerEntries";
import { clearThumbnailCache } from "./thumbnailLoader";
import type { DirectoryListing, ExplorerEntry, ExplorerTab } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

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

describe("ExplorerEntries — ícones, miniaturas e grupos", () => {
  const photo = makeEntry({ name: "praia.jpg", path: "C:\\Fotos\\praia.jpg", extension: "jpg" });
  const doc = makeEntry({ name: "nota.txt", path: "C:\\Fotos\\nota.txt" });

  beforeEach(() => {
    vi.clearAllMocks();
    clearThumbnailCache();
  });

  it("Ctrl + roda muda o tamanho e bloqueia o zoom da página", () => {
    const onZoom = vi.fn();
    renderEntries({ visibleEntries: [photo], onZoom });
    const area = screen.getByRole("table").parentElement!;

    expect(fireEvent.wheel(area, { deltaY: -100, ctrlKey: true })).toBe(false);
    expect(onZoom).toHaveBeenLastCalledWith(1);
    fireEvent.wheel(area, { deltaY: 100, ctrlKey: true });
    expect(onZoom).toHaveBeenLastCalledWith(-1);

    onZoom.mockClear();
    expect(fireEvent.wheel(area, { deltaY: 100 })).toBe(true);
    // Pinça de touchpad: deltas pequenos somam até completar um degrau.
    fireEvent.wheel(area, { deltaY: -15, ctrlKey: true });
    expect(onZoom).not.toHaveBeenCalled();
    fireEvent.wheel(area, { deltaY: -30, ctrlKey: true });
    expect(onZoom).toHaveBeenCalledTimes(1);
  });

  it("pede miniatura só das imagens e mantém o ícone nas demais", async () => {
    vi.mocked(invoke).mockResolvedValue("data:image/jpeg;base64,AAAA" as never);
    renderEntries({ visibleEntries: [photo, doc], viewMode: "grid", iconSize: "large" });

    await waitFor(() => expect(document.querySelector(".fe-thumb img")).not.toBeNull());
    expect(document.querySelectorAll(".fe-thumb img")).toHaveLength(1);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("explorer_thumbnail", { path: photo.path, maxSide: 256 });
  });

  it.each(["list", "grid"] as const)("agrupa por tipo e recolhe o grupo (%s)", viewMode => {
    vi.mocked(invoke).mockResolvedValue(null as never);
    renderEntries({ visibleEntries: [photo, doc], viewMode, groupBy: "type" });
    const header = screen.getByRole("button", { name: /Arquivos JPG/ });
    expect(screen.getByRole("button", { name: /Arquivos TXT/ })).toBeInTheDocument();
    expect(header).toHaveAttribute("aria-expanded", "true");

    fireEvent.click(header);
    expect(header).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("praia.jpg")).not.toBeInTheDocument();
    expect(screen.getByText("nota.txt")).toBeInTheDocument();
  });
});
