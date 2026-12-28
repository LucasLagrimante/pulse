import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  FileExplorer,
  formatExplorerDate,
  formatExplorerSize,
  sortExplorerEntries,
  type DirectoryListing,
  type ExplorerEntry,
  type FilePreview,
  type PinnedFolder,
  type QuickAccessData,
} from "./FileExplorer";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

function makeEntry(overrides: Partial<ExplorerEntry> = {}): ExplorerEntry {
  return {
    name: "documento.txt",
    path: "C:\\Users\\dev\\documento.txt",
    isDir: false,
    isSymlink: false,
    isHidden: false,
    sizeBytes: 2048,
    modifiedUnixMs: 1_760_000_000_000,
    extension: "txt",
    readonly: false,
    ...overrides,
  };
}

function makeQuickAccess(pins: PinnedFolder[] = []): QuickAccessData {
  return {
    defaultPath: "C:\\Users\\dev",
    userFolders: [
      { id: "home", name: "Início", path: "C:\\Users\\dev" },
      { id: "downloads", name: "Downloads", path: "C:\\Users\\dev\\Downloads" },
    ],
    pins,
    drives: [
      {
        path: "C:\\",
        label: "Windows (C:)",
        kind: "fixed",
        totalBytes: 500 * 1024 * 1024 * 1024,
        freeBytes: 120 * 1024 * 1024 * 1024,
      },
      {
        path: "E:\\",
        label: "Leitor Óptico (E:)",
        kind: "removable",
        totalBytes: null,
        freeBytes: null,
      },
    ],
  };
}

function makeListings(): Record<string, DirectoryListing> {
  return {
    "C:\\Users\\dev": {
      path: "C:\\Users\\dev",
      parentPath: "C:\\Users",
      breadcrumbs: [
        { name: "C:", path: "C:\\" },
        { name: "Users", path: "C:\\Users" },
        { name: "dev", path: "C:\\Users\\dev" },
      ],
      entries: [
        makeEntry({
          name: "Projetos",
          path: "C:\\Users\\dev\\Projetos",
          isDir: true,
          sizeBytes: null,
          extension: null,
        }),
        makeEntry({
          name: "Downloads",
          path: "C:\\Users\\dev\\Downloads",
          isDir: true,
          sizeBytes: null,
          extension: null,
        }),
        makeEntry({
          name: "notas.md",
          path: "C:\\Users\\dev\\notas.md",
          isDir: false,
          sizeBytes: 1536,
          extension: "md",
        }),
      ],
      truncated: false,
      totalSeen: 3,
      dirCount: 2,
      fileCount: 1,
    },
    "C:\\Users\\dev\\Projetos": {
      path: "C:\\Users\\dev\\Projetos",
      parentPath: "C:\\Users\\dev",
      breadcrumbs: [
        { name: "C:", path: "C:\\" },
        { name: "Users", path: "C:\\Users" },
        { name: "dev", path: "C:\\Users\\dev" },
        { name: "Projetos", path: "C:\\Users\\dev\\Projetos" },
      ],
      entries: [
        makeEntry({
          name: "main.rs",
          path: "C:\\Users\\dev\\Projetos\\main.rs",
          isDir: false,
          sizeBytes: 4096,
          extension: "rs",
        }),
      ],
      truncated: false,
      totalSeen: 1,
      dirCount: 0,
      fileCount: 1,
    },
    "C:\\Users\\dev\\Downloads": {
      path: "C:\\Users\\dev\\Downloads",
      parentPath: "C:\\Users\\dev",
      breadcrumbs: [
        { name: "C:", path: "C:\\" },
        { name: "Users", path: "C:\\Users" },
        { name: "dev", path: "C:\\Users\\dev" },
        { name: "Downloads", path: "C:\\Users\\dev\\Downloads" },
      ],
      entries: [],
      truncated: false,
      totalSeen: 0,
      dirCount: 0,
      fileCount: 0,
    },
    "C:\\Users": {
      path: "C:\\Users",
      parentPath: "C:\\",
      breadcrumbs: [
        { name: "C:", path: "C:\\" },
        { name: "Users", path: "C:\\Users" },
      ],
      entries: [
        makeEntry({
          name: "dev",
          path: "C:\\Users\\dev",
          isDir: true,
          sizeBytes: null,
          extension: null,
        }),
      ],
      truncated: false,
      totalSeen: 1,
      dirCount: 1,
      fileCount: 0,
    },
  };
}

describe("FileExplorer helpers", () => {
  it("formats sizes and dates defensively without fake zeros", () => {
    expect(formatExplorerSize(null)).toBe("Indisponível");
    expect(formatExplorerSize(undefined)).toBe("Indisponível");
    expect(formatExplorerSize(Number.NaN)).toBe("Indisponível");
    expect(formatExplorerSize(-5)).toBe("Indisponível");
    expect(formatExplorerSize(512)).toBe("512 B");
    expect(formatExplorerSize(2048)).toBe("2,0 KB");

    expect(formatExplorerDate(null)).toBe("Data indisponível");
    expect(formatExplorerDate(undefined)).toBe("Data indisponível");
    expect(formatExplorerDate(0)).toBe("Data indisponível");
    expect(formatExplorerDate(Number.NaN)).toBe("Data indisponível");
  });

  it("keeps directories before files regardless of sort column", () => {
    const entries = [
      makeEntry({ name: "alpha.txt", isDir: false, sizeBytes: 10 }),
      makeEntry({ name: "zeta", isDir: true, sizeBytes: null }),
      makeEntry({ name: "beta", isDir: true, sizeBytes: null }),
    ];
    const sorted = sortExplorerEntries(entries, "name", "desc");
    expect(sorted.map(e => e.name)).toEqual(["zeta", "beta", "alpha.txt"]);
  });
});

describe("FileExplorer component", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
  });

  it("loads quick access, renders drives honestly and supports multi-tab navigation with history", async () => {
    const listings = makeListings();
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess()) as never;
      }
      if (command === "explorer_list_directory") {
        const { path, showHidden } = args as { path: string; showHidden: boolean };
        const base = listings[path] ?? listings["C:\\Users\\dev"];
        if (showHidden) {
          return Promise.resolve({
            ...base,
            entries: [
              ...base.entries,
              makeEntry({
                name: ".gitignore",
                path: `${base.path}\\.gitignore`,
                isHidden: true,
                sizeBytes: 128,
                extension: "gitignore",
              }),
            ],
          }) as never;
        }
        return Promise.resolve(base) as never;
      }
      if (command === "explorer_preview_file") {
        const { path } = args as { path: string };
        const preview: FilePreview = {
          path,
          name: "notas.md",
          isDir: false,
          isSymlink: false,
          isHidden: false,
          readonly: false,
          sizeBytes: 1536,
          modifiedUnixMs: 1_760_000_000_000,
          createdUnixMs: 1_759_000_000_000,
          extension: "md",
          kind: "text",
          textSnippet: "# Plano do Pulse\nConteudo de teste",
          textTruncated: false,
          imageDataUrl: null,
          note: null,
        };
        return Promise.resolve(preview) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);

    await waitFor(() => {
      expect(screen.getByText("notas.md")).toBeInTheDocument();
    });

    // Drive sem capacidade mostra aviso honesto em vez de 0 B
    expect(screen.getByText("Windows (C:)")).toBeInTheDocument();
    expect(screen.getByText("Leitor Óptico (E:)")).toBeInTheDocument();
    expect(screen.getByText("Capacidade indisponível")).toBeInTheDocument();

    // Seleciona notas.md e confere preview de texto
    fireEvent.click(screen.getByText("notas.md"));
    await waitFor(() => {
      expect(screen.getByText(/# Plano do Pulse/)).toBeInTheDocument();
    });

    // Duplo clique em Projetos navega dentro da aba 1
    fireEvent.doubleClick(screen.getByText("Projetos"));
    await waitFor(() => {
      expect(screen.getByText("main.rs")).toBeInTheDocument();
    });

    // Abre nova aba: aba 2 tem histórico próprio independente
    fireEvent.click(screen.getByRole("button", { name: "Nova aba" }));
    await waitFor(() => {
      expect(screen.getAllByRole("tab")).toHaveLength(2);
    });

    // Na aba 1, botão Voltar retorna para C:\Users\dev
    const tabs = screen.getAllByRole("tab");
    fireEvent.click(tabs[0]);
    const backBtn = screen.getByRole("button", { name: "Voltar" });
    expect(backBtn).not.toBeDisabled();
    fireEvent.click(backBtn);

    await waitFor(() => {
      expect(screen.getByText("notas.md")).toBeInTheDocument();
    });

    // Toggle "Ocultos" recarrega listagem incluindo arquivos ocultos
    fireEvent.click(screen.getByRole("button", { name: /Ocultos/i }));
    await waitFor(() => {
      expect(screen.getByText(".gitignore")).toBeInTheDocument();
    });
  });

  it("supports instant filtering, recursive subfolder search, view toggle and path editing", async () => {
    const listings = makeListings();
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess()) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        return Promise.resolve(listings[path] ?? listings["C:\\Users\\dev"]) as never;
      }
      if (command === "explorer_search_in_dir") {
        return Promise.resolve({
          entries: [
            makeEntry({
              name: "Relatório_main.rs",
              path: "C:\\Users\\dev\\Projetos\\Relatório_main.rs",
              sizeBytes: 4096,
              extension: "rs",
            }),
          ],
          totalMatches: 1,
          partial: false,
          scanned: 42,
        }) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);

    await waitFor(() => {
      expect(screen.getByText("notas.md")).toBeInTheDocument();
    });

    // Busca em destaque: filtra na hora e consulta as subpastas ao digitar
    // (parte do nome, sem acento), sem precisar de botão.
    const searchInput = screen.getByLabelText("Buscar arquivos e pastas");
    fireEvent.change(searchInput, { target: { value: "relat" } });
    expect(screen.queryByText("notas.md")).not.toBeInTheDocument();
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_search_in_dir", {
        root: "C:\\Users\\dev",
        query: "relat",
        maxResults: 300,
        includeHidden: false,
      });
    });
    expect(await screen.findByText("Relatório_main.rs")).toBeInTheDocument();
    expect(screen.getByText("1 resultado")).toBeInTheDocument();

    // "Só esta pasta" volta ao filtro local, sem consultar subpastas
    fireEvent.click(screen.getByRole("button", { name: /Só esta pasta/i }));
    expect(screen.queryByText("Relatório_main.rs")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Subpastas/i }));
    expect(await screen.findByText("Relatório_main.rs")).toBeInTheDocument();

    // Volta à pasta e alterna para grade
    fireEvent.click(screen.getByRole("button", { name: "Voltar à pasta" }));
    fireEvent.click(screen.getByRole("button", { name: "Visualização em grade" }));
    expect(screen.getByRole("list")).toBeInTheDocument();

    // Edição direta do caminho via input
    fireEvent.click(screen.getByRole("button", { name: "Editar caminho" }));
    const pathInput = screen.getByLabelText("Caminho da pasta");
    fireEvent.change(pathInput, { target: { value: "C:\\Users" } });
    fireEvent.keyDown(pathInput, { key: "Enter" });

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_list_directory", {
        path: "C:\\Users",
        showHidden: false,
      });
    });
  });

  it("creates folder, renames safely, pins folder, opens terminal and moves to trash via confirmation", async () => {
    let entries: ExplorerEntry[] = [
      makeEntry({
        name: "Projetos",
        path: "C:\\Users\\dev\\Projetos",
        isDir: true,
        sizeBytes: null,
        extension: null,
      }),
      makeEntry({
        name: "rascunho.txt",
        path: "C:\\Users\\dev\\rascunho.txt",
        sizeBytes: 300,
        extension: "txt",
      }),
    ];
    let pins: PinnedFolder[] = [];

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess(pins)) as never;
      }
      if (command === "explorer_list_directory") {
        return Promise.resolve({
          path: "C:\\Users\\dev",
          parentPath: "C:\\Users",
          breadcrumbs: [
            { name: "C:", path: "C:\\" },
            { name: "Users", path: "C:\\Users" },
            { name: "dev", path: "C:\\Users\\dev" },
          ],
          entries,
          truncated: false,
          totalSeen: entries.length,
          dirCount: entries.filter(e => e.isDir).length,
          fileCount: entries.filter(e => !e.isDir).length,
        }) as never;
      }
      if (command === "explorer_create_folder") {
        const { name } = args as { parentPath: string; name: string };
        const created = makeEntry({
          name,
          path: `C:\\Users\\dev\\${name}`,
          isDir: true,
          sizeBytes: null,
          extension: null,
        });
        entries = [...entries, created];
        return Promise.resolve(created) as never;
      }
      if (command === "explorer_rename_entry") {
        const { path, newName } = args as { path: string; newName: string };
        const renamed = makeEntry({
          name: newName,
          path: `C:\\Users\\dev\\${newName}`,
          sizeBytes: 300,
          extension: "txt",
        });
        entries = entries.map(e => (e.path === path ? renamed : e));
        return Promise.resolve(renamed) as never;
      }
      if (command === "explorer_trash_entry") {
        const { path } = args as { path: string };
        entries = entries.filter(e => e.path !== path);
        return Promise.resolve(null) as never;
      }
      if (command === "explorer_toggle_pin") {
        const { path } = args as { path: string };
        if (pins.some(p => p.path === path)) {
          pins = pins.filter(p => p.path !== path);
        } else {
          pins = [...pins, { name: "Projetos", path, pinnedAtUnixMs: 1_760_000_000_000 }];
        }
        return Promise.resolve(pins) as never;
      }
      if (command === "explorer_open_in_terminal") {
        return Promise.resolve(null) as never;
      }
      if (command === "explorer_preview_file") {
        const { path } = args as { path: string };
        const name = path.split(/[\\/]/).pop() ?? path;
        const isDir = !name.includes(".");
        return Promise.resolve({
          path,
          name,
          isDir,
          isSymlink: false,
          isHidden: false,
          readonly: false,
          sizeBytes: isDir ? null : 300,
          modifiedUnixMs: 1_760_000_000_000,
          createdUnixMs: 1_760_000_000_000,
          extension: isDir ? null : "txt",
          kind: isDir ? "directory" : "text",
          textSnippet: isDir ? null : "abc",
          textTruncated: false,
          imageDataUrl: null,
          note: null,
        }) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);

    await waitFor(() => {
      expect(screen.getByText("rascunho.txt")).toBeInTheDocument();
    });

    // Criar nova pasta
    fireEvent.click(screen.getByRole("button", { name: /Nova pasta/i }));
    const folderInput = screen.getByLabelText("Nome da nova pasta");
    fireEvent.change(folderInput, { target: { value: "Relatorios" } });
    fireEvent.click(screen.getByRole("button", { name: "Criar pasta" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_create_folder", {
        parentPath: "C:\\Users\\dev",
        name: "Relatorios",
      });
    });

    // Menu de contexto em Projetos -> Fixar pasta
    fireEvent.contextMenu(within(screen.getByRole("table")).getByText("Projetos"));
    const menu = screen.getByRole("menu");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Fixar pasta" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_toggle_pin", {
        path: "C:\\Users\\dev\\Projetos",
      });
    });
    expect(screen.getByRole("button", { name: "Desafixar Projetos" })).toBeInTheDocument();

    // Seleciona rascunho.txt, abre no terminal, renomeia e move para Lixeira
    fireEvent.click(within(screen.getByRole("table")).getByText("rascunho.txt"));
    fireEvent.click(screen.getByRole("button", { name: "Terminal" }));
    expect(invoke).toHaveBeenCalledWith("explorer_open_in_terminal", {
      path: "C:\\Users\\dev\\rascunho.txt",
    });

    fireEvent.click(screen.getByRole("button", { name: "Renomear" }));
    const renameInput = screen.getByLabelText("Novo nome");
    fireEvent.change(renameInput, { target: { value: "final.txt" } });
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Renomear" }));

    await waitFor(() => {
      expect(within(screen.getByRole("table")).getByText("final.txt")).toBeInTheDocument();
    });

    // Mover para a Lixeira com confirmação explícita
    fireEvent.click(screen.getByRole("button", { name: "Lixeira" }));
    const trashDialog = screen.getByRole("dialog");
    expect(within(trashDialog).getByText(/não será apagado permanentemente/i)).toBeInTheDocument();
    fireEvent.click(within(trashDialog).getByRole("button", { name: "Mover para Lixeira" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_trash_entry", {
        path: "C:\\Users\\dev\\final.txt",
      });
    });
    await waitFor(() => {
      expect(within(screen.getByRole("table")).queryByText("final.txt")).not.toBeInTheDocument();
    });
  });
});

describe("FileExplorer network locations", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("lists network servers in the sidebar and browses shares read-only", async () => {
    const home: DirectoryListing = {
      path: "/home/dev",
      parentPath: "/home",
      breadcrumbs: [{ name: "dev", path: "/home/dev" }],
      entries: [makeEntry({ name: "notas.md", path: "/home/dev/notas.md", extension: "md" })],
      truncated: false,
      totalSeen: 1,
      dirCount: 0,
      fileCount: 1,
    };
    const dc: DirectoryListing = {
      path: "smb://DC",
      parentPath: "smb://",
      breadcrumbs: [
        { name: "Rede", path: "smb://" },
        { name: "DC", path: "smb://DC" },
      ],
      entries: [
        makeEntry({
          name: "Publico",
          path: "smb://DC/Publico",
          isDir: true,
          sizeBytes: null,
          extension: null,
          readonly: true,
        }),
      ],
      truncated: false,
      totalSeen: 1,
      dirCount: 1,
      fileCount: 0,
      isVirtual: true,
    };
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve({ ...makeQuickAccess(), defaultPath: "/home/dev" }) as never;
      }
      if (command === "explorer_get_network") {
        return Promise.resolve({
          discoveryAvailable: true,
          unavailableReason: null,
          locations: [{ path: "smb://DC", label: "DC", kind: "host", detail: "192.168.1.125" }],
        }) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        return Promise.resolve(path === "smb://DC" ? dc : home) as never;
      }
      if (command === "explorer_preview_file") {
        return Promise.reject("sem prévia") as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);

    const host = await screen.findByRole("button", { name: /DC\s*192\.168\.1\.125/ });
    expect(screen.getByRole("button", { name: /Rede local/ })).toBeInTheDocument();
    fireEvent.click(host);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_list_directory", {
        path: "smb://DC",
        showHidden: false,
      });
    });
    expect(await screen.findByText("Publico")).toBeInTheDocument();

    // Lista virtual: sem criar pasta nem busca recursiva; seleção sem lixeira/renomear.
    expect(screen.getByRole("button", { name: /Nova pasta/ })).toBeDisabled();
    expect(screen.getByRole("button", { name: /Subpastas/ })).toBeDisabled();
    fireEvent.click(screen.getByText("Publico"));
    expect(screen.queryByRole("button", { name: /^Lixeira$/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Renomear$/ })).not.toBeInTheDocument();
  });

  it("asks for credentials when a share requires a password and opens it after login", async () => {
    const home: DirectoryListing = {
      path: "/home/dev",
      parentPath: "/home",
      breadcrumbs: [{ name: "dev", path: "/home/dev" }],
      entries: [],
      truncated: false,
      totalSeen: 0,
      dirCount: 0,
      fileCount: 0,
    };
    const mounted: DirectoryListing = {
      path: "/run/user/1000/gvfs/smb-share:server=192.168.1.125,share=diretoria",
      parentPath: "smb://DC",
      breadcrumbs: [
        { name: "Rede", path: "smb://" },
        { name: "DC", path: "smb://DC" },
        {
          name: "Diretoria",
          path: "/run/user/1000/gvfs/smb-share:server=192.168.1.125,share=diretoria",
        },
      ],
      entries: [
        makeEntry({
          name: "ata.pdf",
          path: "/run/user/1000/gvfs/smb-share:server=192.168.1.125,share=diretoria/ata.pdf",
          extension: "pdf",
        }),
      ],
      truncated: false,
      totalSeen: 1,
      dirCount: 0,
      fileCount: 1,
    };
    let loggedIn = false;
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve({ ...makeQuickAccess(), defaultPath: "/home/dev" }) as never;
      }
      if (command === "explorer_get_network") {
        return Promise.resolve({
          discoveryAvailable: true,
          unavailableReason: null,
          locations: [],
        }) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        if (path !== "smb://DC/Diretoria") return Promise.resolve(home) as never;
        if (loggedIn) return Promise.resolve(mounted) as never;
        return Promise.reject(
          `PULSE_SMB_AUTH:${JSON.stringify({
            path: "smb://DC/Diretoria",
            host: "DC",
            share: "Diretoria",
            mode: "form",
            message: "\\\\DC\\Diretoria exige usuário e senha.",
            savedRejected: false,
            username: null,
            domain: null,
          })}`,
        ) as never;
      }
      if (command === "explorer_network_login") {
        loggedIn = true;
        return Promise.resolve({
          path: "smb://DC/Diretoria",
          remembered: true,
          note: null,
        }) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_list_directory", {
        path: "/home/dev",
        showHidden: false,
      });
    });

    fireEvent.click(await screen.findByRole("button", { name: "Editar caminho" }));
    const pathInput = screen.getByRole("textbox", { name: "Caminho da pasta" });
    fireEvent.change(pathInput, { target: { value: "smb://DC/Diretoria" } });
    fireEvent.keyDown(pathInput, { key: "Enter" });

    const dialog = await screen.findByRole("dialog", { name: /Entrar em \\\\DC\\Diretoria/ });
    expect(within(dialog).getByText(/exige usuário e senha/)).toBeInTheDocument();
    const enter = within(dialog).getByRole("button", { name: "Entrar" });
    expect(enter).toBeDisabled();

    fireEvent.change(within(dialog).getByLabelText("Usuário"), { target: { value: "ana" } });
    fireEvent.change(within(dialog).getByLabelText("Domínio"), { target: { value: "EMPRESA" } });
    fireEvent.change(within(dialog).getByLabelText("Senha"), { target: { value: "segredo" } });
    fireEvent.click(enter);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_network_login", {
        path: "smb://DC/Diretoria",
        username: "ana",
        domain: "EMPRESA",
        password: "segredo",
        remember: true,
      });
    });
    expect(await screen.findByText("ata.pdf")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText(/senha ficou guardada no cofre/)).toBeInTheDocument();
  });

  it("initiates native drag-out for files and reorders pinned folders", async () => {
    const listings = makeListings();
    const initialPins = [
      { name: "Alpha", path: "C:\\Alpha", pinnedAtUnixMs: 1 },
      { name: "Beta", path: "C:\\Beta", pinnedAtUnixMs: 2 },
    ];
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve({ ...makeQuickAccess(), pins: initialPins }) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        return Promise.resolve(listings[path] ?? listings["C:\\Users\\dev"]) as never;
      }
      if (command === "explorer_start_drag") {
        return Promise.resolve({ effect: "copy" }) as never;
      }
      if (command === "explorer_reorder_pins") {
        const { paths } = args as { paths: string[] };
        const byPath = new Map(initialPins.map(p => [p.path, p]));
        return Promise.resolve(paths.map(p => byPath.get(p)!)) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);
    const fileRow = (await screen.findByText("notas.md")).closest("tr")!;
    fireEvent.dragStart(fileRow);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_start_drag", {
        paths: ["C:\\Users\\dev\\notas.md"],
      });
    });

    const alphaBtn = screen.getByRole("button", { name: "Alpha" });
    fireEvent.keyDown(alphaBtn, { key: "ArrowDown", altKey: true });

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("explorer_reorder_pins", {
        paths: ["C:\\Beta", "C:\\Alpha"],
      });
    });
  });

  it("persists sort column and direction per folder across navigation and remounts", async () => {
    localStorage.clear();
    const listings = makeListings();
    listings["C:\\Users\\dev"].entries = [
      makeEntry({
        name: "antigo.txt",
        path: "C:\\Users\\dev\\antigo.txt",
        sizeBytes: 5000,
        modifiedUnixMs: 1_700_000_000_000,
      }),
      makeEntry({
        name: "recente.txt",
        path: "C:\\Users\\dev\\recente.txt",
        sizeBytes: 100,
        modifiedUnixMs: 1_760_000_000_000,
      }),
    ];
    listings["C:\\Users\\dev\\Projetos"].entries = [
      makeEntry({
        name: "pequeno.rs",
        path: "C:\\Users\\dev\\Projetos\\pequeno.rs",
        sizeBytes: 120,
        modifiedUnixMs: 1_760_000_000_000,
      }),
      makeEntry({
        name: "grande.rs",
        path: "C:\\Users\\dev\\Projetos\\grande.rs",
        sizeBytes: 9000,
        modifiedUnixMs: 1_700_000_000_000,
      }),
    ];
    listings["C:\\Users\\dev"].entries.unshift(
      makeEntry({
        name: "Projetos",
        path: "C:\\Users\\dev\\Projetos",
        isDir: true,
        sizeBytes: null,
        extension: null,
      }),
    );

    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess()) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        return Promise.resolve(listings[path] ?? listings["C:\\Users\\dev"]) as never;
      }
      return Promise.resolve(null) as never;
    });

    const { unmount } = render(<FileExplorer />);
    await screen.findByText("antigo.txt");

    // Ordena C:\Users\dev por Modificado (desc)
    fireEvent.click(screen.getByRole("button", { name: "Modificado" }));
    const modHeader = screen.getByRole("button", { name: "Modificado" }).closest("th")!;
    expect(modHeader).toHaveAttribute("aria-sort", "descending");
    const rowsBefore = screen.getAllByRole("row").slice(1);
    expect(within(rowsBefore[1]).getByText("recente.txt")).toBeInTheDocument();
    expect(within(rowsBefore[2]).getByText("antigo.txt")).toBeInTheDocument();

    // Abre Projetos: ainda não tem cache, abre no padrão Nome asc
    fireEvent.doubleClick(screen.getByText("Projetos"));
    await screen.findByText("pequeno.rs");
    expect(screen.getByRole("button", { name: "Nome" }).closest("th")).toHaveAttribute(
      "aria-sort",
      "ascending",
    );

    // Ordena Projetos por Tamanho (desc)
    fireEvent.click(screen.getByRole("button", { name: "Tamanho" }));
    expect(screen.getByRole("button", { name: "Tamanho" }).closest("th")).toHaveAttribute(
      "aria-sort",
      "descending",
    );
    const projRows = screen.getAllByRole("row").slice(1);
    expect(within(projRows[0]).getByText("grande.rs")).toBeInTheDocument();
    expect(within(projRows[1]).getByText("pequeno.rs")).toBeInTheDocument();

    // Volta para C:\Users\dev: restaura Modificado desc
    fireEvent.click(screen.getByRole("button", { name: "Voltar" }));
    await screen.findByText("recente.txt");
    expect(screen.getByRole("button", { name: "Modificado" }).closest("th")).toHaveAttribute(
      "aria-sort",
      "descending",
    );

    // Desmonta e remonta o explorador: já abre C:\Users\dev ordenado por Modificado desc
    unmount();
    render(<FileExplorer />);
    await screen.findByText("recente.txt");
    expect(screen.getByRole("button", { name: "Modificado" }).closest("th")).toHaveAttribute(
      "aria-sort",
      "descending",
    );
    const rowsAfterRemount = screen.getAllByRole("row").slice(1);
    expect(within(rowsAfterRemount[1]).getByText("recente.txt")).toBeInTheDocument();
    expect(within(rowsAfterRemount[2]).getByText("antigo.txt")).toBeInTheDocument();
  });

  it("navigates back and forward with Mouse 4/5 and browser history keys without leaking into modals", async () => {
    const listings = makeListings();
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess()) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        return Promise.resolve(listings[path] ?? listings["C:\\Users\\dev"]) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);
    await screen.findByText("notas.md");

    // Entra em Projetos
    fireEvent.doubleClick(screen.getByText("Projetos"));
    await screen.findByText("main.rs");

    // Mouse 4 (button 3) volta para C:\Users\dev e previne comportamento nativo
    const downBack = new MouseEvent("mousedown", { button: 3, bubbles: true, cancelable: true });
    fireEvent(window, downBack);
    expect(downBack.defaultPrevented).toBe(true);

    const upBack = new MouseEvent("mouseup", { button: 3, bubbles: true, cancelable: true });
    fireEvent(window, upBack);
    expect(upBack.defaultPrevented).toBe(true);
    await screen.findByText("notas.md");

    // Mouse 5 (button 4) avança de volta para Projetos
    const upForward = new MouseEvent("mouseup", { button: 4, bubbles: true, cancelable: true });
    fireEvent(window, upForward);
    expect(upForward.defaultPrevented).toBe(true);
    await screen.findByText("main.rs");

    // Teclas BrowserBack / BrowserForward também navegam
    fireEvent.keyDown(window, { key: "BrowserBack" });
    await screen.findByText("notas.md");
    fireEvent.keyDown(window, { key: "BrowserForward" });
    await screen.findByText("main.rs");

    // Alt+ArrowLeft volta e Alt+ArrowRight avança
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await screen.findByText("notas.md");
    fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
    await screen.findByText("main.rs");

    // Com diálogo aberto (Nova pasta), Mouse 4 não navega por baixo do modal
    fireEvent.click(screen.getByRole("button", { name: "Nova pasta" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    const callsBefore = vi.mocked(invoke).mock.calls.length;
    fireEvent(window, new MouseEvent("mouseup", { button: 3, bubbles: true, cancelable: true }));
    expect(vi.mocked(invoke).mock.calls.length).toBe(callsBefore);
    expect(screen.getByText("main.rs")).toBeInTheDocument();
  });

  it("atende o Voltar disparado no mesmo tique em que a pasta nova é pintada", async () => {
    // Regressão: o listener global do histórico era registrado por useEffect e re-registrado a
    // cada navegação, porque handleBack/handleForward fecham sobre history/historyIndex. Entre a
    // pintura da pasta nova e o flush dos efeitos passivos o handler vigente ainda era o antigo
    // (historyIndex 0), então o Voltar era engolido e o teste de Mouse 4/5 falhava esporádico no
    // runner do Windows. useLayoutEffect fecha essa janela antes da pintura.
    const listings = makeListings();
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess()) as never;
      }
      if (command === "explorer_list_directory") {
        const { path } = args as { path: string };
        return Promise.resolve(listings[path] ?? listings["C:\\Users\\dev"]) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<FileExplorer />);
    await screen.findByText("notas.md");

    let voltarDisparado = false;
    const observer = new MutationObserver(() => {
      if (voltarDisparado || !screen.queryByText("main.rs")) return;
      voltarDisparado = true;
      // dispatch cru (sem fireEvent): o fireEvent do RTL já envolve em act, que flusharia os
      // efeitos passivos antes de despachar e a corrida não seria exercitada.
      act(() => {
        window.dispatchEvent(
          new MouseEvent("mouseup", { button: 3, bubbles: true, cancelable: true }),
        );
      });
    });
    observer.observe(document.body, { childList: true, subtree: true });

    try {
      fireEvent.doubleClick(screen.getByText("Projetos"));
      await waitFor(() => expect(voltarDisparado).toBe(true));
      await waitFor(() => expect(screen.getByText("notas.md")).toBeInTheDocument());
    } finally {
      observer.disconnect();
    }
  });
});

describe("FileExplorer — zoom e agrupamento", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
  });

  it("aplica o zoom por teclado e o agrupamento, lembrando por pasta", async () => {
    const listings = makeListings();
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === "explorer_get_quick_access") {
        return Promise.resolve(makeQuickAccess()) as never;
      }
      if (command === "explorer_list_directory") {
        const path = (args as { path: string }).path;
        return Promise.resolve(listings[path]) as never;
      }
      return Promise.resolve(null) as never;
    });
    const view = render(<FileExplorer />);
    await screen.findByText("notas.md");

    fireEvent.keyDown(window, { key: "=", ctrlKey: true });
    fireEvent.keyDown(window, { key: "=", ctrlKey: true });
    expect(document.querySelector(".fe-grid")).toHaveClass("is-medium");
    fireEvent.change(screen.getByRole("combobox", { name: "Agrupar" }), {
      target: { value: "type" },
    });
    expect(screen.getByRole("button", { name: /Arquivos MD/ })).toBeInTheDocument();

    view.unmount();
    render(<FileExplorer />);
    await screen.findByText("notas.md");
    expect(document.querySelector(".fe-grid")).toHaveClass("is-medium");
    expect(screen.getByRole("combobox", { name: "Agrupar" })).toHaveValue("type");

    fireEvent.keyDown(window, { key: "0", ctrlKey: true });
    expect(screen.getByRole("table")).toBeInTheDocument();
  });
});
