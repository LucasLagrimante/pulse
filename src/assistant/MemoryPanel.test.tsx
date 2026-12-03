import "@testing-library/jest-dom/vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { sanitizeMemoryView, type AssistantConfig } from "./assistantApi";
import { curationMessage, MemoryPanel, memorySourceLabel } from "./MemoryPanel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const config = { memoryEnabled: true, memoryAutoCurate: true } as AssistantConfig;

type Item = { id: string; text: string; source: string };
const file = (items: Item[], limit: number) => ({
  items,
  used: items.reduce((n, i) => n + i.text.length, 0),
  limit,
  path: "/tmp/x.md",
});
const view = (soul: Item[], memory: Item[], pending = 0) => ({
  soul: file(soul, 1375),
  memory: file(memory, 2200),
  lastCurationMs: null,
  pendingConversations: pending,
  curating: false,
});

function openPanel() {
  const details = screen.getByText("Memória e alma").closest("details") as HTMLDetailsElement;
  details.open = true;
  fireEvent(details, new Event("toggle"));
}

describe("memory helpers", () => {
  it("sanitizes both files and drops malformed items", () => {
    const clean = sanitizeMemoryView({
      soul: { items: [{ id: "a", text: "Mora em Juiz de Fora." }, { id: 2, text: "x" }, null], limit: 1375 },
      memory: { items: [{ id: "b", text: "  " }], used: Number.NaN, limit: 2200 },
      lastCurationMs: Number.NaN,
      pendingConversations: -3,
    });
    expect(clean.soul.items).toHaveLength(1);
    expect(clean.soul.items[0].source).toBe("manual");
    expect(clean.soul.used).toBe("Mora em Juiz de Fora.".length);
    expect(clean.memory.items).toEqual([]);
    expect(clean.memory.used).toBe(0);
    expect(clean.lastCurationMs).toBeNull();
    expect(clean.pendingConversations).toBe(0);
    expect(sanitizeMemoryView(null).soul.limit).toBe(1);
  });

  it("describes curation results honestly", () => {
    expect(curationMessage({ conversations: 0 })).toMatch(/Nenhuma conversa nova/);
    expect(curationMessage({ conversations: 3, added: 0 })).toMatch(/não encontrei nada/);
    expect(curationMessage({ conversations: 3, added: 1, updated: 2, promoted: 1, removed: 0, skipped: 1 })).toBe(
      "Pronto: 1 item novo, 2 itens corrigidos, 1 item promovido à alma. 1 item ficou de fora por falta de espaço.",
    );
    expect(memorySourceLabel("curadoria")).toBe("Aprendido nas conversas");
    expect(memorySourceLabel("pedido")).toBe("Você pediu para lembrar");
  });
});

describe("MemoryPanel", () => {
  beforeEach(() => vi.clearAllMocks());

  it("shows soul and memory with their usage, and adds, edits and deletes items", async () => {
    let soul: Item[] = [{ id: "a1", text: "Mora em Juiz de Fora.", source: "curadoria" }];
    let memory: Item[] = [];
    vi.mocked(invoke).mockImplementation((cmd: string, args?: unknown) => {
      const a = (args ?? {}) as Record<string, string>;
      if (cmd === "assistant_memory_add") memory = [...memory, { id: "m1", text: a.text, source: "manual" }];
      if (cmd === "assistant_memory_update") soul = soul.map(i => (i.id === a.id ? { ...i, text: a.text, source: "manual" } : i));
      if (cmd === "assistant_memory_delete") soul = soul.filter(i => i.id !== a.id);
      return Promise.resolve(view(soul, memory, 2));
    });
    render(<MemoryPanel config={config} busy={false} onSave={() => {}} />);
    openPanel();
    const alma = await screen.findByRole("region", { name: "Alma" });
    expect(within(alma).getByText("Mora em Juiz de Fora.")).toBeInTheDocument();
    expect(within(alma).getByText("21 / 1.375 caracteres")).toBeInTheDocument();
    expect(screen.getByText(/2 trocas novas nesta sessão/)).toBeInTheDocument();

    const mem = screen.getByRole("region", { name: "Memória" });
    expect(within(mem).getByText("0 / 2.200 caracteres")).toBeInTheDocument();
    fireEvent.change(within(mem).getByRole("textbox", { name: "Novo item: Memória" }), {
      target: { value: "Está migrando para o Linux." },
    });
    fireEvent.click(within(mem).getByRole("button", { name: "Adicionar" }));
    expect(await within(mem).findByText("Está migrando para o Linux.")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("assistant_memory_add", { kind: "memoria", text: "Está migrando para o Linux." });
    await waitFor(() => expect(within(mem).getByRole("textbox", { name: "Novo item: Memória" })).toHaveValue(""));

    fireEvent.click(within(alma).getByRole("button", { name: "Editar: Mora em Juiz de Fora." }));
    fireEvent.change(within(alma).getByRole("textbox", { name: "Editar item" }), {
      target: { value: "Mora em Juiz de Fora (MG)." },
    });
    fireEvent.click(within(alma).getByRole("button", { name: "Salvar" }));
    await waitFor(() => expect(within(alma).queryByRole("textbox", { name: "Editar item" })).toBeNull());
    expect(within(alma).getByText("Mora em Juiz de Fora (MG).")).toBeInTheDocument();
    expect(within(alma).getByText("Escrito por você")).toBeInTheDocument();

    fireEvent.click(within(alma).getByRole("button", { name: "Apagar: Mora em Juiz de Fora (MG)." }));
    expect(await within(alma).findByText("Vazia.")).toBeInTheDocument();
  });

  it("clears only one file after confirmation", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) =>
      Promise.resolve(
        cmd === "assistant_memory_clear"
          ? view([{ id: "a1", text: "Mora em JF.", source: "manual" }], [])
          : view([{ id: "a1", text: "Mora em JF.", source: "manual" }], [{ id: "m1", text: "Viaja amanhã.", source: "pedido" }]),
      ),
    );
    render(<MemoryPanel config={config} busy={false} onSave={() => {}} />);
    openPanel();
    const mem = await screen.findByRole("region", { name: "Memória" });
    fireEvent.click(await within(mem).findByRole("button", { name: "Apagar tudo" }));
    fireEvent.click(within(mem).getByRole("button", { name: "Confirmar" }));
    expect(await within(mem).findByText("Vazia.")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("assistant_memory_clear", { kind: "memoria" });
    expect(screen.getByText("Mora em JF.")).toBeInTheDocument();
  });

  it("runs the curation from the button and reports the result", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) =>
      Promise.resolve(
        cmd === "assistant_memory_curate"
          ? { conversations: 1, added: 1, updated: 0, promoted: 0, removed: 0, skipped: 0 }
          : view([], [], 1),
      ),
    );
    render(<MemoryPanel config={config} busy={false} onSave={() => {}} />);
    openPanel();
    const button = await screen.findByRole("button", { name: /Aprender com as conversas/ });
    await waitFor(() => expect(button).toBeEnabled());
    fireEvent.click(button);
    expect(await screen.findByText("Pronto: 1 item novo.")).toBeInTheDocument();
  });

  it("disables learning when there is nothing new or memory is off", async () => {
    vi.mocked(invoke).mockResolvedValue(view([], [], 0));
    const onSave = vi.fn();
    render(<MemoryPanel config={{ ...config, memoryEnabled: false }} busy={false} onSave={onSave} />);
    openPanel();
    expect(await screen.findAllByText("Vazia.")).toHaveLength(2);
    expect(screen.getByRole("button", { name: /Aprender com as conversas/ })).toBeDisabled();
    expect(screen.getByRole("checkbox", { name: "Aprender sozinho quando a conversa parar" })).toBeDisabled();
    fireEvent.click(screen.getByRole("checkbox", { name: "Usar a memória nas respostas" }));
    expect(onSave).toHaveBeenCalledWith({ memoryEnabled: true });
  });
});
