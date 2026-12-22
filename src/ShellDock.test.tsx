import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ShellDock } from "./ShellDock";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

// jsdom não implementa PointerEvent: sem ele `clientX`/`pointerId` se perdem no fireEvent.
if (typeof window.PointerEvent === "undefined") {
  class PointerEventPolyfill extends MouseEvent {
    readonly pointerId: number;
    readonly isPrimary: boolean;
    constructor(type: string, init: PointerEventInit = {}) {
      super(type, init);
      this.pointerId = init.pointerId ?? 0;
      this.isPrimary = init.isPrimary ?? false;
    }
  }
  window.PointerEvent = PointerEventPolyfill as unknown as typeof PointerEvent;
}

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

  it("arrastar um fixado reordena, salva a ordem e não abre o app", async () => {
    const firefox = {
      ...SNAPSHOT.items[0],
      key: "/usr/share/applications/firefox.desktop",
      name: "Firefox",
      title: "Firefox",
      iconId: "firefox",
      desktopPath: "/usr/share/applications/firefox.desktop",
      running: false,
      active: false,
      windowCount: 0,
      windowIds: [],
    };
    const snapshot = { ...SNAPSHOT, items: [SNAPSHOT.items[0], firefox, SNAPSHOT.items[1]] };
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot") return Promise.resolve(snapshot) as never;
      if (command === "get_shell_dock_icons") return Promise.resolve({}) as never;
      return Promise.resolve(undefined) as never;
    });
    // jsdom não faz layout: cada ícone ganha uma posição pela ordem atual no DOM.
    const rectSpy = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const all = Array.from(document.querySelectorAll("[data-dock-key]"));
      const index = all.indexOf(this);
      const left = index < 0 ? 0 : index * 60;
      return { left, right: left + 48, top: 0, bottom: 48, width: 48, height: 48, x: left, y: 0, toJSON: () => ({}) };
    });
    try {
      render(<ShellDock />);
      const dolphin = await screen.findByRole("button", { name: "Dolphin" });
      await screen.findByRole("button", { name: "Firefox" });
      fireEvent.pointerDown(dolphin, { button: 0, isPrimary: true, pointerId: 1, clientX: 24 });
      fireEvent.pointerMove(window, { pointerId: 1, clientX: 110 });
      fireEvent.pointerUp(window, { pointerId: 1, clientX: 110 });
      fireEvent.click(dolphin);
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith("shell_dock_reorder", {
          keys: [firefox.key, SNAPSHOT.items[0].key, "class:mystery"],
        });
      });
      expect(invoke).not.toHaveBeenCalledWith("shell_dock_activate", expect.anything());
      const order = screen.getAllByRole("button").map(button => button.getAttribute("aria-label"));
      expect(order.indexOf("Firefox")).toBeLessThan(order.indexOf("Dolphin"));
    } finally {
      rectSpy.mockRestore();
    }
  });

  it("arrastar um widget muda a ordem, salva e não abre o popup", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot")
        return Promise.resolve({ ...SNAPSHOT, widgets: ["clock", "trash"] }) as never;
      if (command === "get_shell_dock_icons") return Promise.resolve({}) as never;
      return Promise.resolve(undefined) as never;
    });
    // jsdom não faz layout: cada widget ganha uma posição pela ordem atual no DOM.
    const rectSpy = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const index = Array.from(document.querySelectorAll("[data-widget]")).indexOf(this);
      const left = index < 0 ? 0 : index * 80;
      return { left, right: left + 70, top: 0, bottom: 48, width: 70, height: 48, x: left, y: 0, toJSON: () => ({}) };
    });
    try {
      const { container } = render(<ShellDock />);
      const clock = await waitFor(() => {
        const element = container.querySelector<HTMLElement>('[data-widget="clock"]');
        expect(element).not.toBeNull();
        return element!;
      });
      fireEvent.pointerDown(clock, { button: 0, isPrimary: true, pointerId: 1, clientX: 35 });
      fireEvent.pointerMove(window, { pointerId: 1, clientX: 150 });
      fireEvent.pointerUp(window, { pointerId: 1, clientX: 150 });
      fireEvent.click(clock);
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith("update_dock_settings", {
          patch: { dockWidgets: ["trash", "clock"] },
        });
      });
      expect(invoke).not.toHaveBeenCalledWith("shell_dock_toggle_popup", expect.anything());
      const order = Array.from(container.querySelectorAll<HTMLElement>("[data-widget]"), el => el.dataset.widget);
      expect(order).toEqual(["trash", "clock"]);
    } finally {
      rectSpy.mockRestore();
    }
  });

  it("um clique sem arrastar continua abrindo o app", async () => {
    render(<ShellDock />);
    const dolphin = await screen.findByRole("button", { name: "Dolphin" });
    fireEvent.pointerDown(dolphin, { button: 0, isPrimary: true, pointerId: 1, clientX: 24 });
    fireEvent.pointerUp(window, { pointerId: 1, clientX: 26 });
    fireEvent.click(dolphin);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("shell_dock_activate", { key: SNAPSHOT.items[0].key });
    });
    expect(invoke).not.toHaveBeenCalledWith("shell_dock_reorder", expect.anything());
  });

  it("abre os popups de cotas e GitHub e sinaliza PR travada", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_dock_snapshot") {
        return Promise.resolve({ ...SNAPSHOT, widgets: ["quotas", "github"] }) as never;
      }
      if (command === "get_shell_dock_widgets") {
        return Promise.resolve({
          quotas: {
            rows: [{ gauge: { name: "Claude 5h", value: "12%", remainingPercent: 12 }, severity: 1 }],
            tooltip: "Claude 5h 12%",
          },
          github: { openPrs: 2, reviewRequests: 1, severity: 2, tooltip: "2 PRs abertas" },
        }) as never;
      }
      return Promise.resolve(command === "get_shell_dock_icons" ? {} : undefined) as never;
    });
    const { container } = render(<ShellDock />);
    fireEvent.click(await screen.findByRole("button", { name: "Claude 5h 12%" }));
    expect(invoke).toHaveBeenCalledWith("shell_dock_toggle_popup", expect.objectContaining({ mode: "quotas" }));
    fireEvent.click(screen.getByRole("button", { name: "2 PRs abertas" }));
    expect(invoke).toHaveBeenCalledWith("shell_dock_toggle_popup", expect.objectContaining({ mode: "github" }));
    expect(container.querySelector(".shell-dock-github-dot.is-alert")).not.toBeNull();
    expect(container.querySelector(".shell-dock-meter-track i.is-alert")).not.toBeNull();
  });
});
