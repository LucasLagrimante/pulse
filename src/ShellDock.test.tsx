import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ShellDock } from "./ShellDock";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

const SNAPSHOT = {
  supported: true,
  theme: "dark",
  iconSize: 48,
  magnification: true,
  autoHide: false,
  windowsUnavailable: false,
  items: [
    {
      key: "/usr/share/applications/org.kde.dolphin.desktop",
      name: "Dolphin",
      title: "Home",
      iconId: "system-file-manager",
      desktopPath: "/usr/share/applications/org.kde.dolphin.desktop",
      pinned: true,
      running: true,
      active: true,
      minimized: false,
      windowCount: 2,
      windowIds: [1, 2],
    },
    {
      key: "class:mystery",
      name: "mystery",
      title: "mystery",
      iconId: "class:mystery",
      desktopPath: null,
      pinned: false,
      running: true,
      active: false,
      minimized: false,
      windowCount: 1,
      windowIds: [3],
    },
  ],
};

describe("ShellDock", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot") return Promise.resolve(SNAPSHOT) as never;
      if (command === "get_shell_dock_icons") {
        return Promise.resolve({ "system-file-manager": "data:image/png;base64,AAAA", "class:mystery": null }) as never;
      }
      return Promise.resolve(undefined) as never;
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  it("mostra os itens, o botão Arquivos e informa o tamanho da janela", async () => {
    render(<ShellDock />);
    expect(await screen.findByRole("button", { name: "Dolphin" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Abrir Pulse Arquivos" })).toBeInTheDocument();
    // Sem ícone no tema: cai na inicial colorida.
    expect(await screen.findByText("M")).toBeInTheDocument();
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        "shell_dock_set_layout",
        expect.objectContaining({ height: 129, reserve: 72 }),
      );
    });
  });

  it("botão direito abre o menu em HTML, cresce a janela e executa a ação", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot") return Promise.resolve(SNAPSHOT) as never;
      if (command === "get_shell_dock_icons") return Promise.resolve({}) as never;
      if (command === "shell_dock_context_menu") {
        return Promise.resolve([
          { label: "Nova janela", action: "launch" },
          { label: "Fechar todas as janelas", action: "close" },
        ]) as never;
      }
      return Promise.resolve(undefined) as never;
    });
    render(<ShellDock />);
    fireEvent.contextMenu(await screen.findByRole("button", { name: "Dolphin" }));
    const entry = await screen.findByRole("menuitem", { name: "Fechar todas as janelas" });
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        "shell_dock_set_layout",
        expect.objectContaining({ menuOpen: true, height: 129 + 2 * 32 + 2 * 6 + 6 }),
      );
    });
    fireEvent.click(entry);
    expect(invoke).toHaveBeenCalledWith("shell_dock_menu_action", {
      key: "/usr/share/applications/org.kde.dolphin.desktop",
      action: "close",
    });
    await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
  });

  it("ações nativas do app ficam numa seção separada e o menu congela a ampliação", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot") return Promise.resolve(SNAPSHOT) as never;
      if (command === "get_shell_dock_icons") return Promise.resolve({}) as never;
      if (command === "shell_dock_context_menu") {
        return Promise.resolve([
          { label: "Nova janela anônima", action: "app:1", group: "app" },
          { label: "Nova janela", action: "launch", group: "dock" },
          { label: "Fechar janela", action: "close", group: "dock" },
        ]) as never;
      }
      return Promise.resolve(undefined) as never;
    });
    const { container } = render(<ShellDock />);
    fireEvent.contextMenu(await screen.findByRole("button", { name: "Dolphin" }));
    const native = await screen.findByRole("menuitem", { name: "Nova janela anônima" });
    expect(container.querySelectorAll(".shell-dock-menu-separator")).toHaveLength(1);
    expect(container.querySelector(".shell-dock")).toHaveClass("has-menu");
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        "shell_dock_set_layout",
        expect.objectContaining({ menuOpen: true, height: 129 + 3 * 32 + 9 + 2 * 6 + 6 }),
      );
    });
    fireEvent.click(native);
    expect(invoke).toHaveBeenCalledWith("shell_dock_menu_action", {
      key: "/usr/share/applications/org.kde.dolphin.desktop",
      action: "app:1",
    });
  });

  it("clique ativa o app e botão direito pede o menu de contexto", async () => {
    render(<ShellDock />);
    const dolphin = await screen.findByRole("button", { name: "Dolphin" });
    fireEvent.click(dolphin);
    expect(invoke).toHaveBeenCalledWith("shell_dock_activate", {
      key: "/usr/share/applications/org.kde.dolphin.desktop",
    });
    fireEvent.contextMenu(dolphin);
    expect(invoke).toHaveBeenCalledWith("shell_dock_context_menu", {
      key: "/usr/share/applications/org.kde.dolphin.desktop",
    });
  });

  it("o botão Arquivos abre o explorador do Pulse", async () => {
    render(<ShellDock />);
    fireEvent.click(await screen.findByRole("button", { name: "Abrir Pulse Arquivos" }));
    expect(invoke).toHaveBeenCalledWith("show_files_window", { initialPath: null });
  });

  it("mostra o motivo quando a leitura da Dock falha em vez de uma pílula vazia", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot") {
        return Promise.reject("A leitura da Dock falhou: panic na coleta") as never;
      }
      return Promise.resolve(undefined) as never;
    });
    render(<ShellDock />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Dock indisponível");
    expect(alert).toHaveAttribute("title", expect.stringContaining("panic na coleta"));
  });
});
