import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  dictationText,
  formatDuration,
  formatWhen,
  meetingAudioFile,
  recentDictations,
  recentMeetings,
  ShellTranscriptsPanel,
} from "./ShellTranscriptsPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

const now = new Date(2026, 11, 15, 15, 0).getTime();

const dictation = (id: number, createdAtMs: number, finalText: string, rawText = "bruto", hasAudio = false) => ({
  id,
  createdAtMs,
  rawText,
  finalText,
  postProcessed: finalText !== "",
  promptName: null,
  model: null,
  audioMs: 1000,
  sttMs: 200,
  pasted: true,
  hasAudio,
});

const meeting = (name: string, timestampMs: number, state: string, preview = "", files: string[] = []) => ({
  name,
  timestampMs,
  durationSecs: 1500,
  speakers: [],
  lines: 10,
  preview,
  state,
  files,
  participants: [],
});

describe("helpers de transcrições", () => {
  it("usa o texto pós-processado e cai no bruto sem inventar texto", () => {
    expect(dictationText({ finalText: "  limpo ", rawText: "bruto" })).toBe("limpo");
    expect(dictationText({ finalText: "", rawText: " bruto " })).toBe("bruto");
  });

  it("ordena do mais recente, descarta vazios, malformados e gravação em curso", () => {
    const list = recentDictations([dictation(1, 10, "a"), null, dictation(2, 30, "", ""), dictation(3, 20, "c")]);
    expect(list.map(e => e.id)).toEqual([3, 1]);
    const meetings = recentMeetings([meeting("a", 1, "transcribed"), meeting("b", 3, "recording"), meeting("c", 2, "summarized")]);
    expect(meetings.map(m => m.name)).toEqual(["c", "a"]);
    expect(recentDictations("x")).toEqual([]);
  });

  it("formata data relativa e duração", () => {
    const today = new Date(now);
    expect(formatWhen(new Date(2026, 11, 15, 9, 5).getTime(), today)).toBe("hoje 09:05");
    expect(formatWhen(new Date(2026, 11, 14, 22, 0).getTime(), today)).toBe("ontem 22:00");
    expect(formatWhen(new Date(2026, 11, 2, 8, 0).getTime(), today)).toBe("02/12 08:00");
    expect(formatDuration(1500)).toBe("25 min");
    expect(formatDuration(3900)).toBe("1 h 05");
    expect(formatDuration(0)).toBeNull();
  });

  it("escolhe o primeiro arquivo WAV da reunião quando existir", () => {
    expect(meetingAudioFile(["transcript.md", "outros-001.wav", "eu-001.wav"])).toBe("eu-001.wav");
    expect(meetingAudioFile(["transcript.md", "resumo.md"])).toBeNull();
    expect(meetingAudioFile(null)).toBeNull();
  });
});

describe("ShellTranscriptsPanel", () => {
  const writeText = vi.fn(() => Promise.resolve());

  beforeEach(() => {
    vi.clearAllMocks();
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "dictation_list_history") return Promise.resolve([dictation(7, now - 60_000, "Texto do ditado", "bruto", true)]) as never;
      if (command === "meeting_list") {
        return Promise.resolve([
          meeting("2026-12-15_10-00", now - 3_600_000, "summarized", "Pauta da sprint", ["transcript-final.md", "eu-001.wav"]),
        ]) as never;
      }
      if (command === "meeting_get_transcript") return Promise.resolve("Transcrição completa") as never;
      if (command === "meeting_read_summary") return Promise.resolve("Resumo da reunião") as never;
      return Promise.resolve(null) as never;
    });
  });

  afterEach(() => {
    Reflect.deleteProperty(navigator, "clipboard");
  });

  it("copia o ditado, a transcrição e o resumo da reunião", async () => {
    render(<ShellTranscriptsPanel isForeground />);
    fireEvent.click(await screen.findByText("Texto do ditado"));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("Texto do ditado"));

    fireEvent.click(screen.getByText("Pauta da sprint"));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("Transcrição completa"));
    expect(invoke).toHaveBeenCalledWith("meeting_get_transcript", { name: "2026-12-15_10-00" });

    await waitFor(() => expect(screen.getByText("Copiar resumo").closest("button")).not.toBeDisabled());
    fireEvent.click(screen.getByText("Copiar resumo"));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("Resumo da reunião"));
  });

  it("abre a pasta e o áudio original de ditados e reuniões", async () => {
    render(<ShellTranscriptsPanel isForeground />);
    const openFolderHeader = await screen.findByLabelText("Abrir pasta dos ditados");
    fireEvent.click(openFolderHeader);
    expect(invoke).toHaveBeenCalledWith("dictation_open_folder", { id: null });

    const audioButtons = screen.getAllByText("Abrir áudio");
    expect(audioButtons).toHaveLength(2);
    fireEvent.click(audioButtons[0]);
    expect(invoke).toHaveBeenCalledWith("dictation_open_audio", { id: 7 });
    fireEvent.click(audioButtons[1]);
    expect(invoke).toHaveBeenCalledWith("meeting_open_file", { name: "2026-12-15_10-00", file: "eu-001.wav" });

    const folderButtons = screen.getAllByText("Abrir pasta");
    expect(folderButtons).toHaveLength(2);
    fireEvent.click(folderButtons[0]);
    expect(invoke).toHaveBeenCalledWith("dictation_open_folder", { id: 7 });
    fireEvent.click(folderButtons[1]);
    expect(invoke).toHaveBeenCalledWith("meeting_open_folder", { name: "2026-12-15_10-00" });
  });

  it("mostra estado vazio e erro sem derrubar o painel", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "dictation_list_history") return Promise.resolve([]) as never;
      if (command === "meeting_list") return Promise.reject("pasta inacessível") as never;
      return Promise.resolve(null) as never;
    });
    render(<ShellTranscriptsPanel isForeground />);
    expect(await screen.findByText("Nenhum ditado ainda.")).toBeInTheDocument();
    expect(screen.getByText("Reuniões indisponíveis: pasta inacessível")).toBeInTheDocument();

    fireEvent.click(screen.getByText("Abrir histórico completo"));
    expect(invoke).toHaveBeenCalledWith("show_main_module", { module: "Assistente" });
  });
});
