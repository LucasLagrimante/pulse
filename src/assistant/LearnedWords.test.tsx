import "@testing-library/jest-dom/vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  VOCABULARY_CHUNK_EVENT,
  VOCABULARY_PROGRESS_EVENT,
  type AssistantStatus,
  type LearnedVocabulary,
  type LearnStatus,
} from "./assistantApi";
import { LearnedWords } from "./LearnedWords";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));

function status(overrides: Partial<AssistantStatus> = {}): AssistantStatus {
  return {
    keyConfigured: true,
    config: { sttModel: "parakeet-ultra-int8" },
    models: [
      { id: "parakeet-ultra-int8", kind: "stt", label: "Parakeet Ultra (int8)", description: "", bytes: 1, installed: true },
      { id: "parakeet-ultra-fp32", kind: "stt", label: "Parakeet Ultra", description: "", bytes: 1, installed: true },
      { id: "whisper-turbo", kind: "stt", label: "Whisper Turbo", description: "", bytes: 1, installed: false },
    ],
    ...overrides,
  } as AssistantStatus;
}

const vocabulary: LearnedVocabulary = {
  models: {
    "parakeet-ultra-int8": {
      words: [
        { word: "Siplan", count: 1, heardAs: ["sisplan"], lastSeen: 10 },
        { word: "jqGrid", count: 4, heardAs: ["jay que grid"], lastSeen: 5 },
      ],
      suspects: [
        { heardAs: "planejá", count: 2, context: "o pessoal da planejá", lastSeen: 1, dismissed: false },
        { heardAs: "velho", count: 9, context: "", lastSeen: 1, dismissed: true },
      ],
    },
  },
  referenceModel: null,
};

const idle: LearnStatus = { running: false, progress: null, last: null, pending: 7, pendingMeetings: 2 };

function mockBackend(overrides: Record<string, unknown> = {}) {
  vi.mocked(invoke).mockImplementation((cmd: string) => {
    if (cmd in overrides) return Promise.resolve(overrides[cmd]);
    if (cmd === "vocabulary_get") return Promise.resolve(vocabulary);
    if (cmd === "vocabulary_status") return Promise.resolve(idle);
    return Promise.resolve(vocabulary);
  });
}

describe("LearnedWords", () => {
  beforeEach(() => vi.mocked(invoke).mockReset());

  it("lista as palavras do modelo em uso, das mais erradas para as menos", async () => {
    mockBackend();
    render(<LearnedWords status={status()} />);
    const model = await screen.findByRole("region", { name: "Palavras aprendidas de Parakeet Ultra (int8)" });
    const words = within(model)
      .getAllByText(/^(jqGrid|Siplan)$/)
      .map(el => el.textContent);
    expect(words).toEqual(["jqGrid", "Siplan"]);
    expect(within(model).getByText("em uso")).toBeInTheDocument();
    // Suspeito dispensado não aparece.
    expect(within(model).getByText("planejá")).toBeInTheDocument();
    expect(within(model).queryByText("velho")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Aprender agora" })).toBeEnabled();
    expect(screen.getByText(/Ainda não lidos: 7 ditados e 2 reuniões/)).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Automático (Parakeet Ultra)" })).toBeInTheDocument();
  });

  it("dispara o aprendizado e mostra o resumo da última execução", async () => {
    mockBackend({
      vocabulary_status: {
        ...idle,
        last: {
          report: {
            analyzed: 3,
            meetingLines: 120,
            learned: { "parakeet-ultra-int8": ["jqGrid"] },
            reinforced: {},
            suspects: {},
            withoutReference: [],
            cancelled: false,
          },
          error: null,
        },
      },
    });
    render(<LearnedWords status={status()} />);
    expect(await screen.findByText(/3 ditados lidos e 120 falas de reunião lidas\. Aprendidas: jqGrid\./)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Aprender agora/ }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("vocabulary_learn"));
    expect(screen.getByRole("button", { name: "Parar" })).toBeInTheDocument();
  });

  it("nomeia um suspeito e corrige a grafia de uma palavra", async () => {
    mockBackend();
    render(<LearnedWords status={status()} />);
    const input = await screen.findByLabelText("Grafia certa de planejá");
    fireEvent.change(input, { target: { value: "Planejar" } });
    fireEvent.click(screen.getByRole("button", { name: "Salvar a grafia de planejá" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("vocabulary_resolve_suspect", {
        modelId: "parakeet-ultra-int8",
        heardAs: "planejá",
        word: "Planejar",
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Corrigir a grafia de jqGrid" }));
    const edit = screen.getByLabelText("Nova grafia de jqGrid");
    fireEvent.change(edit, { target: { value: "JQGrid" } });
    fireEvent.keyDown(edit, { key: "Enter" });
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("vocabulary_rename_word", {
        modelId: "parakeet-ultra-int8",
        word: "jqGrid",
        newWord: "JQGrid",
      }),
    );
  });

  it("sem chave do OpenRouter, não deixa aprender e explica o porquê", async () => {
    mockBackend();
    render(<LearnedWords status={status({ keyConfigured: false })} />);
    expect(await screen.findByRole("button", { name: /Aprender agora/ })).toBeDisabled();
    expect(screen.getByText(/Configure a chave do OpenRouter/)).toBeInTheDocument();
  });

  it("sem segundo modelo de voz, avisa que compara só com o texto polido", async () => {
    mockBackend();
    const only = status();
    only.models = only.models.map(m => (m.id === "parakeet-ultra-fp32" ? { ...m, installed: false } : m));
    render(<LearnedWords status={only} />);
    expect(await screen.findByText(/compara só com o texto polido/)).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Automático (só texto polido)" })).toBeInTheDocument();
  });

  it("exibe resultados parciais a cada bloco enquanto ainda executa", async () => {
    const listeners = new Map<string, (ev: { payload: unknown }) => void>();
    vi.mocked(listen).mockImplementation((event, handler) => {
      listeners.set(event as string, handler as (ev: { payload: unknown }) => void);
      return Promise.resolve(() => {});
    });
    mockBackend();
    render(<LearnedWords status={status()} />);
    await screen.findByRole("button", { name: "Aprender agora" });

    act(() => {
      listeners.get(VOCABULARY_PROGRESS_EVENT)?.({
        payload: { phase: "comparing", done: 0, total: 1, block: 1, totalBlocks: 3 },
      });
    });
    expect(screen.getByText(/Bloco 1 de 3 · Comparando com a IA/)).toBeInTheDocument();

    act(() => {
      listeners.get(VOCABULARY_CHUNK_EVENT)?.({
        payload: {
          report: {
            analyzed: 15,
            meetingLines: 0,
            learned: { "parakeet-ultra-int8": ["Tauri"] },
            reinforced: {},
            suspects: {},
            withoutReference: [],
            cancelled: false,
          },
          pending: 20,
          pendingMeetings: 1,
        },
      });
    });
    expect(await screen.findByText(/Até agora: 15 ditados lidos\. Aprendidas: Tauri\./)).toBeInTheDocument();
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("vocabulary_get"));
  });
});
