import "@testing-library/jest-dom/vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_BETA_FEATURES } from "../betaFeatures";
import { setPlatformForTests } from "../platform";
import { AssistantHub, hotkeyIsUsable, recommendedVoicePack } from "./AssistantHub";
import { AssistantFab } from "./AssistantFab";
import { DictationPanel } from "./DictationPanel";
import { MeetingPanel } from "./MeetingPanel";
import { AssistantOverlay, liveTail, overlayShowsCard, smoothLevel } from "./AssistantOverlay";
import {
  CONTEXT_LIMIT,
  formatBytes,
  formatContext,
  formatCost,
  parseList,
  type MeetingInfo,
  sanitizeHistory,
  sanitizeOverlayState,
  sanitizeUsageSummary,
  type AssistantStatus,
} from "./assistantApi";
import { parseBlocks, tokenizeInline } from "./MiniMarkdown";
import { UsagePanel } from "./UsagePanel";
import { VoiceModelSelector } from "./VoiceModelSelector";
import { AssistantHistory, suggestedStt, WakeTraining } from "./VoiceSettings";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));

function baseStatus(overrides: Partial<AssistantStatus> = {}): AssistantStatus {
  return {
    enabled: true,
    platformSupported: true,
    hostAvailable: true,
    hostRunning: false,
    hostError: null,
    keyConfigured: true,
    braveConfigured: false,
    listeningReady: false,
    voiceReady: false,
    hotkeyLabel: "Ctrl + Alt + Espaço",
    config: {
      hotkey: { ctrl: true, alt: true, shift: false, win: false, key: 0x20 },
      wakeWord: false,
      wakeName: "Pulse",
      wakeSamples: [],
      speakAnswers: true,
      followUp: true,
      speechRate: 1.05,
      voice: "supertonic-3",
      voiceSid: -1,
      sttModel: "",
      speechLanguage: "pt",
      model: "anthropic/claude-haiku-5.5",
      visionModel: "",
      privacy: {
        zeroDataRetention: true,
        denyDataCollection: true,
        allowedProviders: [],
        blockedProviders: [],
        allowFallbacks: true,
      },
      webSearch: "openrouter",
      dailyBudgetUsd: 0.5,
      monthlyBudgetUsd: 5,
      vault: { path: "", outputFolder: "Pulse", excludedFolders: [] },
      cardSeconds: 8,
      conversationIdleMinutes: 10,
      compactContext: true,
      memoryEnabled: true,
      memoryAutoCurate: true,
    },
    models: [
      { id: "silero-vad", kind: "vad", label: "Silero VAD", description: "Detecta fala", bytes: 2_000_000, installed: true },
      { id: "parakeet-ultra-int8", kind: "stt", label: "Ultra int8", description: "STT", bytes: 670_000_000, installed: false },
      { id: "parakeet-ultra-fp32", kind: "stt", label: "Ultra", description: "STT", bytes: 2_500_000_000, installed: false },
      { id: "supertonic-3", kind: "tts", label: "Supertonic 3", description: "Voz", bytes: 129_000_000, installed: false },
    ],
    downloads: [],
    vault: { configured: false, path: "", exists: false, indexing: false, lastReport: null, lastSyncMs: null, error: null },
    budget: null,
    ...overrides,
  };
}

describe("assistantApi helpers", () => {
  it("sanitizes overlay state from partial or broken payloads", () => {
    const s = sanitizeOverlayState({ phase: "weird", level: Number.NaN, chips: ["a", 3], costUsd: null });
    expect(s.phase).toBe("idle");
    expect(s.level).toBe(0);
    expect(s.chips).toEqual(["a"]);
    expect(s.costUsd).toBeNull();
    expect(sanitizeOverlayState({ phase: "answer", level: 4 }).level).toBe(1);
  });

  it("keeps unknown costs as null instead of zero", () => {
    const u = sanitizeUsageSummary({
      todayUsd: 0.01,
      avgPerQuestionUsd: null,
      byDay: [{ key: "2026-11-27", costUsd: Number.NaN, requests: 1 }, { key: "2026-11-28", costUsd: 0.02, requests: 2 }],
      recent: [{ tsMs: 1, model: "m", costUsd: null, promptTokens: undefined }],
    });
    expect(u.avgPerQuestionUsd).toBeNull();
    expect(u.byDay).toHaveLength(1);
    expect(u.recent[0].costUsd).toBeNull();
    expect(u.recent[0].promptTokens).toBeNull();
    expect(formatCost(null)).toBe("Indisponível");
    expect(formatCost(Number.NaN)).toBe("Indisponível");
    expect(formatCost(0.00042)).toContain("0,0004");
  });

  it("formats sizes and parses lists", () => {
    expect(formatBytes(null)).toBe("Indisponível");
    expect(formatBytes(64 * 1024 * 1024)).toBe("64 MB");
    expect(parseList(" anthropic, google-vertex\nanthropic ,, ")).toEqual(["anthropic", "google-vertex"]);
  });

  it("requires a modifier unless the key is a function key", () => {
    expect(hotkeyIsUsable({ ctrl: false, alt: false, shift: false, win: false, key: 0x20 })).toBe(false);
    expect(hotkeyIsUsable({ ctrl: false, alt: false, shift: false, win: false, key: 0x7a })).toBe(true);
    expect(hotkeyIsUsable({ ctrl: true, alt: false, shift: false, win: false, key: 0x41 })).toBe(true);
  });
});

describe("MiniMarkdown", () => {
  it("tokenizes inline marks without HTML", () => {
    expect(tokenizeInline("a **b** *c* `d` [e](https://x.y) <i>")).toEqual([
      { type: "text", value: "a " },
      { type: "strong", value: "b" },
      { type: "text", value: " " },
      { type: "em", value: "c" },
      { type: "text", value: " " },
      { type: "code", value: "d" },
      { type: "text", value: " " },
      { type: "link", value: "e", href: "https://x.y" },
      { type: "text", value: " <i>" },
    ]);
  });

  it("groups paragraphs and short lists", () => {
    expect(parseBlocks("Um\ndois\n\n- a\n- b\n\n## Fim")).toEqual([
      { type: "p", text: "Um dois" },
      { type: "ul", items: ["a", "b"] },
      { type: "p", text: "**Fim**" },
    ]);
  });
});

describe("AssistantOverlay", () => {
  beforeEach(() => vi.clearAllMocks());

  it("smooths the voice level and keeps the tail of the live transcript", () => {
    expect(smoothLevel(0, 0.25)).toBeCloseTo(0.6);
    expect(smoothLevel(1, 0)).toBeCloseTo(0.75);
    expect(smoothLevel(0, Number.POSITIVE_INFINITY)).toBeLessThanOrEqual(1);
    expect(liveTail("curto")).toBe("curto");
    expect(liveTail("a".repeat(60) + " fim", 10)).toBe("…aaaaa fim");
  });

  it("keeps the card while a conversation is going on", () => {
    const listening = sanitizeOverlayState({
      phase: "listening",
      followUp: true,
      thread: [{ question: "q", answer: "a" }, { bad: 1 }],
    });
    expect(listening.thread).toEqual([{ question: "q", answer: "a" }]);
    expect(overlayShowsCard(listening)).toBe(true);
    expect(overlayShowsCard({ ...listening, phase: "idle" })).toBe(false);
  });

  it("shows the pill while listening and the card for answers", () => {
    const listening = sanitizeOverlayState({ phase: "listening" });
    expect(overlayShowsCard(listening)).toBe(false);
    expect(overlayShowsCard({ ...listening, phase: "thinking", transcript: "abre o spotify" })).toBe(true);
    expect(overlayShowsCard({ ...listening, phase: "answer" })).toBe(true);
    expect(overlayShowsCard({ ...listening, phase: "error" })).toBe(true);
  });

  it("uses the compact card instead of the pill outside Windows", async () => {
    setPlatformForTests("linux");
    try {
      let emit: ((e: { payload: unknown }) => void) | undefined;
      vi.mocked(listen).mockImplementation((_name, cb) => {
        emit = cb as typeof emit;
        return Promise.resolve(() => {});
      });
      vi.mocked(invoke).mockResolvedValue({ phase: "idle" });
      const { container } = render(<AssistantOverlay />);
      await waitFor(() => expect(emit).toBeDefined());
      act(() => emit?.({ payload: { phase: "listening" } }));
      expect(container.querySelector(".assistant-pill")).toBeNull();
      expect(container.querySelector(".assistant-card.is-compact .assistant-card-head")).not.toBeNull();
      expect(screen.getByRole("status", { name: "Pulse Assistente: Ouvindo" })).toBeInTheDocument();
    } finally {
      setPlatformForTests(null);
    }
  });

  it("renders the answer, chips and an unavailable cost honestly", async () => {
    let handler: ((e: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation((_name, cb) => {
      handler = cb as typeof handler;
      return Promise.resolve(() => {});
    });
    vi.mocked(invoke).mockResolvedValue({ phase: "idle" });
    render(<AssistantOverlay />);
    await waitFor(() => expect(handler).toBeDefined());
    act(() =>
      handler?.({
        payload: {
          phase: "answer",
          transcript: "olha minha tela",
          chips: ["📷 tela enviada"],
          display: "Use o **escudo**.",
          costUsd: null,
          note: "Pulse/Manual.md",
        },
      }),
    );
    expect(screen.getByText("“olha minha tela”")).toBeInTheDocument();
    expect(screen.getByText("📷 tela enviada")).toBeInTheDocument();
    expect(screen.getByText("escudo").tagName).toBe("STRONG");
    expect(screen.getByText("Custo indisponível")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Abrir no Obsidian" }));
    expect(invoke).toHaveBeenCalledWith("assistant_vault_open_note", { path: "Pulse/Manual.md" });
    fireEvent.click(screen.getByRole("button", { name: "Fechar" }));
    expect(invoke).toHaveBeenCalledWith("assistant_overlay_dismiss");
  });

  it("shows the switch-to-meeting button in the dictation pill and converts on click", async () => {
    const handlers: Record<string, (e: { payload: unknown }) => void> = {};
    vi.mocked(listen).mockImplementation((name, cb) => {
      handlers[name as string] = cb as (e: { payload: unknown }) => void;
      return Promise.resolve(() => {});
    });
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "dictation_get_state") {
        return Promise.resolve({
          phase: "listening",
          partial: "",
          level: 0.2,
          lastText: "",
          lastError: null,
          postProcessed: false,
        });
      }
      if (cmd === "meeting_get_status") {
        return Promise.resolve({
          phase: "idle",
          name: null,
          elapsedSecs: 0,
          micLevel: 0,
          systemLevel: 0,
          lines: 0,
          detectedCall: "Google Meet",
          inviteDismissed: false,
          inviteVisible: false,
          lastError: null,
        });
      }
      return Promise.resolve({ phase: "idle" });
    });

    render(<AssistantOverlay />);
    const btn = await screen.findByRole("button", { name: "Trocar para reunião" });
    expect(btn.className).toContain("is-suggest");
    fireEvent.click(btn);
    expect(invoke).toHaveBeenCalledWith("meeting_convert_from_dictation");
  });

  it("renders the meeting stopmenu with participants input and submits stop action", async () => {
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "meeting_get_status") {
        return Promise.resolve({
          phase: "stopmenu",
          name: "2026-12-04_13-00-00",
          elapsedSecs: 125,
          micLevel: 0,
          systemLevel: 0,
          lines: 4,
          detectedCall: null,
          inviteDismissed: true,
          inviteVisible: false,
          lastError: null,
        });
      }
      if (cmd === "dictation_get_state") return Promise.resolve({ phase: "idle", lastText: "" });
      return Promise.resolve({ phase: "idle" });
    });

    render(<AssistantOverlay />);
    const input = await screen.findByLabelText("Participantes da reunião");
    fireEvent.change(input, { target: { value: "Lucas, Ana" } });
    fireEvent.click(screen.getByRole("button", { name: "Finalizar, transcrever e resumir" }));
    expect(invoke).toHaveBeenCalledWith("meeting_stop", {
      action: "summarize",
      participants: "Lucas, Ana",
    });
  });

  it("renders post-meeting done card with saved participants and triggers AI summary", async () => {
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "meeting_get_status") {
        return Promise.resolve({
          phase: "done",
          name: null,
          elapsedSecs: 0,
          micLevel: 0,
          systemLevel: 0,
          lines: 0,
          detectedCall: null,
          inviteDismissed: true,
          inviteVisible: false,
          overlayCardName: "2026-12-04_13-00-00",
          overlayCardNote: "02:05 · 4 falas",
          overlayChained: false,
          lastError: null,
        });
      }
      if (cmd === "meeting_get_participants") return Promise.resolve(["Lucas", "Ana"]);
      if (cmd === "dictation_get_state") return Promise.resolve({ phase: "idle", lastText: "" });
      return Promise.resolve({ phase: "idle" });
    });

    render(<AssistantOverlay />);
    const input = await screen.findByLabelText("Participantes da reunião");
    await waitFor(() => expect(input).toHaveValue("Lucas, Ana"));
    fireEvent.click(screen.getByRole("button", { name: "Resumir com IA" }));
    expect(invoke).toHaveBeenCalledWith("meeting_summarize", {
      name: "2026-12-04_13-00-00",
      participants: "Lucas, Ana",
    });
  });
});

describe("AssistantHub", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
  });

  it("explains unsupported platforms instead of pretending", async () => {
    vi.mocked(invoke).mockResolvedValue(baseStatus({ platformSupported: false, enabled: false }));
    render(<AssistantHub betaConfig={DEFAULT_BETA_FEATURES} onBetaConfigChange={() => {}} />);
    expect(await screen.findByText(/Indisponível nesta plataforma/)).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Ativar Pulse Assistente" })).toBeDisabled();
  });

  it("falls back to text mode without the voice host and shows the hotkey limitation", async () => {
    setPlatformForTests("linux");
    try {
      vi.mocked(invoke).mockResolvedValue(
        baseStatus({ hostAvailable: false, hotkeyNote: "Sessão Wayland: o atalho global pode não disparar." }),
      );
      render(<AssistantHub betaConfig={{ ...DEFAULT_BETA_FEATURES, pulseAssistant: true }} onBetaConfigChange={() => {}} />);
      expect(await screen.findByText(/O assistente funciona em modo texto/)).toBeInTheDocument();
      expect(screen.getByText("Indisponível nesta instalação · modo texto")).toBeInTheDocument();
      // A voz não bloqueia o passo a passo: o próximo é "Como chamar".
      expect(screen.getByRole("button", { name: /Como chamar/ })).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByText(/Sessão Wayland/)).toBeInTheDocument();
      expect(screen.getByText("Super")).toBeInTheDocument();
    } finally {
      setPlatformForTests(null);
    }
  });

  it("toggles the beta flag and downloads a local model", async () => {
    const onChange = vi.fn();
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "set_beta_feature_enabled") return Promise.resolve({ ...DEFAULT_BETA_FEATURES, pulseAssistant: true });
      if (cmd === "assistant_download_model") return Promise.resolve(baseStatus());
      return Promise.resolve(baseStatus({ enabled: false }));
    });
    render(<AssistantHub betaConfig={DEFAULT_BETA_FEATURES} onBetaConfigChange={onChange} />);
    fireEvent.click(await screen.findByRole("checkbox", { name: "Ativar Pulse Assistente" }));
    await waitFor(() => expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ pulseAssistant: true })));
    expect(invoke).toHaveBeenCalledWith("set_beta_feature_enabled", { feature: "pulseAssistant", enabled: true });
  });

  it("guides the setup: one click downloads the recommended voice pack", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "assistant_download_model") return Promise.resolve(baseStatus());
      return Promise.resolve(baseStatus());
    });
    render(<AssistantHub betaConfig={{ ...DEFAULT_BETA_FEATURES, pulseAssistant: true }} onBetaConfigChange={() => {}} />);
    const step = await screen.findByRole("button", { name: /Voz no seu computador/ });
    expect(step).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: /Testar/ })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: /Baixar pacote recomendado/ }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("assistant_download_model", { id: expect.stringMatching(/^parakeet-ultra/) }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("assistant_download_model", { id: "supertonic-3" }));
    expect(invoke).not.toHaveBeenCalledWith("assistant_download_model", { id: "silero-vad" });
  });

  it("picks the installed VAD, STT and the chosen voice for the pack", () => {
    expect(recommendedVoicePack(baseStatus(), 12, 8).map(m => m.id)).toEqual(["silero-vad", "parakeet-ultra-int8", "supertonic-3"]);
    expect(recommendedVoicePack(baseStatus(), 4, 8).map(m => m.id)).toEqual(["silero-vad", "parakeet-ultra-int8", "supertonic-3"]);
  });

  it("saves privacy changes through the config command", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string, args?: unknown) => {
      if (cmd === "assistant_save_config") {
        const config = (args as { config: AssistantStatus["config"] }).config;
        return Promise.resolve(baseStatus({ config }));
      }
      return Promise.resolve(baseStatus());
    });
    render(<AssistantHub betaConfig={{ ...DEFAULT_BETA_FEATURES, pulseAssistant: true }} onBetaConfigChange={() => {}} />);
    fireEvent.click(await screen.findByText("Privacidade e busca na web"));
    fireEvent.click(screen.getByRole("checkbox", { name: "Retenção zero de dados" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "assistant_save_config",
        expect.objectContaining({
          config: expect.objectContaining({ privacy: expect.objectContaining({ zeroDataRetention: false }) }),
        }),
      ),
    );
  });
});

describe("DictationPanel", () => {
  beforeEach(() => vi.clearAllMocks());

  const mockPaste = (support: unknown) =>
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "dictation_paste_support") return Promise.resolve(support);
      if (cmd === "dictation_get_state") return Promise.resolve({ phase: "idle", lastText: "" });
      if (cmd === "dictation_list_history") return Promise.resolve([]);
      return Promise.resolve({ models: [] });
    });

  it("mostra aviso fixo com o comando quando falta ferramenta de colagem", async () => {
    mockPaste({
      autoPaste: false,
      clipboard: true,
      missing: ["xdotool"],
      installCommand: "sudo apt install xdotool",
      session: "x11",
    });
    render(<DictationPanel status={baseStatus()} onSaveConfig={async () => {}} />);
    expect(await screen.findByText("Colagem automática desativada.")).toBeInTheDocument();
    expect(screen.getByText("sudo apt install xdotool")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copiar comando" })).toBeInTheDocument();
  });

  it("não mostra aviso quando a colagem automática funciona", async () => {
    mockPaste({ autoPaste: true, clipboard: true, missing: [], installCommand: null, session: "x11" });
    render(<DictationPanel status={baseStatus()} onSaveConfig={async () => {}} />);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("dictation_paste_support"));
    expect(screen.queryByText("Colagem automática desativada.")).not.toBeInTheDocument();
  });

  it("mostra falha com nova tentativa quando o histórico não carrega, em vez do estado vazio", async () => {
    let fail = true;
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "dictation_list_history") {
        if (fail) return Promise.reject("permissão negada ao ler os ditados");
        return Promise.resolve([
          {
            id: 1,
            createdAtMs: 1_700_000_000_000,
            rawText: "olá",
            finalText: "Olá mundo",
            postProcessed: false,
            promptName: null,
            model: null,
            audioMs: 1200,
            sttMs: 300,
            pasted: false,
          },
        ]);
      }
      if (cmd === "dictation_get_state") return Promise.resolve({ phase: "idle", lastText: "" });
      if (cmd === "dictation_paste_support") {
        return Promise.resolve({ autoPaste: true, clipboard: true, missing: [], installCommand: null, session: "x11" });
      }
      return Promise.resolve({ models: [] });
    });
    render(<DictationPanel status={baseStatus()} onSaveConfig={async () => {}} />);

    expect(await screen.findByText("permissão negada ao ler os ditados")).toBeInTheDocument();
    expect(screen.queryByText("Nenhum ditado registrado ainda.")).not.toBeInTheDocument();
    expect(screen.queryByText(/^Histórico \(/)).not.toBeInTheDocument();

    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Tentar de novo" }));

    expect(await screen.findByText("Olá mundo")).toBeInTheDocument();
    expect(screen.getByText("Histórico (1)")).toBeInTheDocument();
    expect(screen.queryByText("permissão negada ao ler os ditados")).not.toBeInTheDocument();
  });

  it("mostra falha quando o estado do ditado ou a lista de modelos não carregam", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "dictation_get_state") return Promise.reject("microfone sem permissão");
      if (cmd === "assistant_list_models") return Promise.reject(new Error("catálogo fora do ar"));
      if (cmd === "dictation_list_history") return Promise.resolve([]);
      if (cmd === "dictation_paste_support") {
        return Promise.resolve({ autoPaste: true, clipboard: true, missing: [], installCommand: null, session: "x11" });
      }
      return Promise.resolve({ models: [] });
    });
    render(<DictationPanel status={baseStatus()} onSaveConfig={async () => {}} />);

    expect(await screen.findByText("microfone sem permissão")).toBeInTheDocument();
    expect(await screen.findByText("catálogo fora do ar")).toBeInTheDocument();
    expect(screen.getByText("Nenhum ditado registrado ainda.")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Tentar de novo" })).toHaveLength(2);
  });
});

describe("MeetingPanel", () => {
  beforeEach(() => vi.clearAllMocks());

  const meeting: MeetingInfo = {
    name: "2026-12-30-09-00",
    timestampMs: 1_700_000_000_000,
    durationSecs: 600,
    speakers: ["Lucas"],
    lines: 4,
    preview: "Falamos do ciclo",
    state: "transcribed",
    files: [],
    participants: ["Lucas"],
  };

  it("mostra falha com nova tentativa quando o histórico de reuniões não carrega", async () => {
    let fail = true;
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "meeting_list") {
        if (fail) return Promise.reject("pasta de reuniões inacessível");
        return Promise.resolve([meeting]);
      }
      if (cmd === "meeting_get_status") return Promise.resolve({ phase: "idle", elapsedSecs: 0, lines: 0, lastError: null });
      if (cmd === "meeting_get_participants") return Promise.resolve([]);
      return Promise.resolve({ models: [] });
    });
    render(<MeetingPanel status={baseStatus()} onSaveConfig={async () => {}} />);

    expect(await screen.findByText("pasta de reuniões inacessível")).toBeInTheDocument();
    expect(screen.queryByText("Nenhuma reunião gravada ainda.")).not.toBeInTheDocument();
    expect(screen.queryByText(/^Histórico de reuniões \(/)).not.toBeInTheDocument();

    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Tentar de novo" }));

    expect(await screen.findByText("· 4 falas")).toBeInTheDocument();
    expect(screen.getByText("Histórico de reuniões (1)")).toBeInTheDocument();
    expect(screen.queryByText("pasta de reuniões inacessível")).not.toBeInTheDocument();
  });

  it("mostra falha quando o estado da gravação ou a lista de modelos não carregam", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "meeting_get_status") return Promise.reject("serviço de reunião caído");
      if (cmd === "assistant_list_models") return Promise.reject("catálogo fora do ar");
      if (cmd === "meeting_list") return Promise.resolve([]);
      return Promise.resolve({ models: [] });
    });
    render(<MeetingPanel status={baseStatus()} onSaveConfig={async () => {}} />);

    expect(await screen.findByText("serviço de reunião caído")).toBeInTheDocument();
    expect(await screen.findByText("catálogo fora do ar")).toBeInTheDocument();
    expect(screen.getByText("Nenhuma reunião gravada ainda.")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Tentar de novo" })).toHaveLength(2);
  });
});

describe("AssistantFab", () => {
  beforeEach(() => vi.clearAllMocks());

  it("calls the assistant like the global hotkey and shows failures", async () => {
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
    vi.mocked(invoke).mockRejectedValueOnce("Ative o Pulse Assistente primeiro.");
    render(<AssistantFab />);
    fireEvent.click(screen.getByRole("button", { name: "Falar com o assistente" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("assistant_toggle_listening"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Ative o Pulse Assistente primeiro.");
  });
});

describe("UsagePanel", () => {
  beforeEach(() => vi.clearAllMocks());

  it("shows an empty state instead of zeroed KPIs when nothing was used", async () => {
    vi.mocked(invoke).mockResolvedValue({ todayUsd: 0, requests30: 0, recent: [], byDay: [] });
    render(<UsagePanel config={baseStatus().config} budget={null} busy={false} onSave={() => {}} />);
    expect(await screen.findByText(/Nenhuma pergunta registrada/)).toBeInTheDocument();
    expect(screen.queryByText("HOJE")).not.toBeInTheDocument();
  });

  it("reports average cost as unavailable and counts unknown costs separately", async () => {
    vi.mocked(invoke).mockResolvedValue({
      todayUsd: 0.012,
      monthUsd: 0.2,
      last7Usd: 0.1,
      last30Usd: 0.2,
      questions30: 3,
      requests30: 5,
      unknownCost30: 2,
      avgPerQuestionUsd: null,
      byDay: [],
      byModel: [{ key: "anthropic/claude-haiku-5.5", costUsd: 0.2, requests: 5 }],
      byKind: [{ key: "vision", costUsd: 0.05, requests: 1 }],
      recent: [{ tsMs: Date.now(), model: "anthropic/claude-haiku-5.5", kind: "chat", costUsd: null, ok: true, latencyMs: 1200 }],
    });
    render(<UsagePanel config={baseStatus().config} budget={{ blocked: false, warning: true, message: "80% do orçamento" }} busy={false} onSave={() => {}} />);
    expect(await screen.findByText("POR PERGUNTA (MÉDIA)")).toBeInTheDocument();
    expect(screen.getAllByText("Indisponível").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText(/2 requisições sem custo/)).toBeInTheDocument();
    expect(screen.getByText("Visão (print)")).toBeInTheDocument();
    expect(screen.getByText("80% do orçamento")).toBeInTheDocument();
  });
});

describe("Contexto, voz e treino do nome", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
  });

  it("formats and sanitizes the context budget without inventing usage", () => {
    expect(formatContext(12_345, 32_000, false)).toBe("12,3 mil / 32 mil tokens");
    expect(formatContext(800, 32_000, true)).toBe("~800 / 32 mil tokens");
    const s = sanitizeOverlayState({ phase: "answer", contextTokens: "x", contextLimit: null });
    expect(s.contextTokens).toBe(0);
    expect(s.contextLimit).toBe(CONTEXT_LIMIT);
    expect(s.compacted).toBe(false);
  });

  it("shows the context meter and starts a new conversation from the card", async () => {
    let emit: ((e: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation((_name, cb) => {
      emit = cb as typeof emit;
      return Promise.resolve(() => {});
    });
    vi.mocked(invoke).mockResolvedValue({ phase: "idle" });
    render(<AssistantOverlay />);
    await waitFor(() => expect(emit).toBeDefined());
    act(() =>
      emit?.({
        payload: {
          phase: "answer",
          display: "Pronto.",
          thread: [{ question: "oi", answer: "olá" }],
          contextTokens: 26_000,
          contextLimit: 32_000,
        },
      }),
    );
    expect(await screen.findByText(/26 mil \/ 32 mil tokens/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Nova conversa" }));
    expect(invoke).toHaveBeenCalledWith("assistant_new_conversation");
  });

  it("suggests full-precision recognition only on machines with 8+ cores", () => {
    expect(suggestedStt(12)).toBe("parakeet-ultra-int8");
    expect(suggestedStt(4)).toBe("parakeet-ultra-int8");
    expect(suggestedStt(null)).toBe("parakeet-ultra-int8");
    expect(suggestedStt(16, 4)).toBe("parakeet-ultra-int8");
  });

  it("learns the name variants from recordings and saves only the text", async () => {
    const onSave = vi.fn();
    vi.mocked(invoke).mockResolvedValue({ text: "Rei Paus", alias: "paus", recognized: false });
    render(<WakeTraining config={baseStatus().config} busy={false} ready onSave={onSave} />);
    fireEvent.click(screen.getByRole("button", { name: /Gravar 1 de/ }));
    await waitFor(() =>
      expect(onSave).toHaveBeenCalledWith({ wakeSamples: [{ text: "Rei Paus", alias: "paus" }] }),
    );
    expect(invoke).toHaveBeenCalledWith("assistant_calibrate_wake");
  });

  it("lists saved recordings literally and deletes one at a time", () => {
    const onSave = vi.fn();
    const config = {
      ...baseStatus().config,
      wakeSamples: [
        { text: "Rei Pulse.", alias: "pulse" },
        { text: "Paus.", alias: "paus" },
      ],
    };
    render(<WakeTraining config={config} busy={false} ready onSave={onSave} />);
    expect(screen.getByText("Rei Pulse.")).toBeInTheDocument();
    expect(screen.getByText(/também vale “paus”/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Apagar a gravação 1" }));
    expect(onSave).toHaveBeenCalledWith({ wakeSamples: [{ text: "Paus.", alias: "paus" }] });
  });
});

describe("Resposta completa e histórico", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
  });

  it("keeps history entries only when question and answer are text", () => {
    const entries = sanitizeHistory([
      { atMs: 1000, question: "oi", answer: "olá" },
      { atMs: 2000, question: 3, answer: "x" },
      null,
    ]);
    expect(entries).toEqual([{ atMs: 1000, question: "oi", answer: "olá" }]);
    expect(sanitizeHistory("nope")).toEqual([]);
    expect(sanitizeOverlayState({ fullDisplay: 42 }).fullDisplay).toBe("");
  });

  it("offers the full answer only when the card is cut, and toggles it", async () => {
    let emit: ((e: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation((_name, cb) => {
      emit = cb as typeof emit;
      return Promise.resolve(() => {});
    });
    vi.mocked(invoke).mockResolvedValue({ phase: "idle" });
    const { container } = render(<AssistantOverlay />);
    await waitFor(() => expect(emit).toBeDefined());
    const full = "Primeiro parágrafo.\n\nSegundo.\n\nTerceiro, só na versão completa.";
    act(() =>
      emit?.({ payload: { phase: "answer", display: "Primeiro parágrafo.\n\nSegundo.", fullDisplay: full } }),
    );
    const toggle = await screen.findByRole("button", { name: "Ver completa" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText(/só na versão completa/)).not.toBeInTheDocument();
    fireEvent.click(toggle);
    expect(screen.getByRole("button", { name: "Resumir" })).toHaveAttribute("aria-expanded", "true");
    expect(container.querySelector(".assistant-card-body.is-expanded")).not.toBeNull();
    expect(screen.getByText(/só na versão completa/)).toBeInTheDocument();
  });

  it("does not offer expansion when the answer was not cut", async () => {
    let emit: ((e: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation((_name, cb) => {
      emit = cb as typeof emit;
      return Promise.resolve(() => {});
    });
    vi.mocked(invoke).mockResolvedValue({ phase: "idle" });
    render(<AssistantOverlay />);
    await waitFor(() => expect(emit).toBeDefined());
    act(() => emit?.({ payload: { phase: "answer", display: "Curta.", fullDisplay: "Curta." } }));
    expect(await screen.findByText("Curta.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Ver completa" })).not.toBeInTheDocument();
  });

  it("lists the session history with full answers and clears it", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "assistant_history")
        return Promise.resolve([{ atMs: 0, question: "abre o Spotify", answer: "Abri o Spotify." }]);
      return Promise.resolve(undefined);
    });
    render(<AssistantHistory />);
    fireEvent.click(screen.getByText("Histórico desta sessão"));
    expect(await screen.findByText("abre o Spotify")).toBeInTheDocument();
    expect(screen.getByText("Abri o Spotify.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Apagar histórico" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("assistant_clear_history"));
    expect(await screen.findByText("Nenhuma pergunta nesta sessão ainda.")).toBeInTheDocument();
  });
});

describe("VoiceModelSelector", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
  });

  it("reflete os 3 estados reais (unloaded, loading, ready) e troca entre modelos instalados", async () => {
    const listeners = new Map<string, (e: { payload: unknown }) => void>();
    vi.mocked(listen).mockImplementation((name, cb) => {
      listeners.set(name, cb as (e: { payload: unknown }) => void);
      return Promise.resolve(() => {});
    });

    const initial = baseStatus({
      listeningReady: true,
      voiceModelState: "unloaded",
      config: { ...baseStatus().config, sttModel: "parakeet-ultra-int8" },
      models: [
        { id: "silero-vad", kind: "vad", label: "Silero VAD", description: "VAD", bytes: 2_000_000, installed: true },
        { id: "parakeet-ultra-int8", kind: "stt", label: "Parakeet Ultra (int8)", description: "Rápido na CPU", bytes: 670_000_000, installed: true },
        { id: "whisper-turbo", kind: "stt", label: "Whisper Turbo", description: "Idioma fixo", bytes: 564_000_000, installed: true },
        { id: "parakeet-ultra-fp32", kind: "stt", label: "Parakeet FP32", description: "Não instalado", bytes: 2_500_000_000, installed: false },
      ],
    });

    const switched = {
      ...initial,
      voiceModelState: "loading" as const,
      config: { ...initial.config, sttModel: "whisper-turbo" },
    };

    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "assistant_get_status") return Promise.resolve(initial);
      if (cmd === "assistant_select_stt_model") return Promise.resolve(switched);
      if (cmd === "assistant_unload_memory") return Promise.resolve(true);
      return Promise.resolve(undefined);
    });

    const { container } = render(<VoiceModelSelector />);

    // Estado 1: descarregado (cinza)
    const trigger = await screen.findByRole("button", { name: /Parakeet Ultra \(int8\) — Em espera/ });
    expect(container.querySelector(".voice-model-dot.is-unloaded")).not.toBeNull();

    // Abre o popover: só lista os 2 modelos STT instalados (exclui FP32 não instalado e VAD)
    fireEvent.click(trigger);
    expect(screen.getByRole("option", { name: /Parakeet Ultra \(int8\)/ })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /Whisper Turbo/ })).toBeInTheDocument();
    expect(screen.queryByText("Parakeet FP32")).not.toBeInTheDocument();

    // Troca para Whisper Turbo -> entra em estado 2: carregando (âmbar)
    fireEvent.click(screen.getByRole("option", { name: /Whisper Turbo/ }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("assistant_select_stt_model", { id: "whisper-turbo", preload: true }),
    );
    expect(container.querySelector(".voice-model-dot.is-loading")).not.toBeNull();
    expect(screen.getByText(/Carregando Whisper Turbo/)).toBeInTheDocument();

    // Host termina de carregar -> estado 3: ativo (verde)
    act(() => {
      listeners.get("pulse://assistant-model-state")?.({ payload: { state: "ready", error: null } });
    });
    expect(container.querySelector(".voice-model-dot.is-ready")).not.toBeNull();

    // Reabre popover: mostra badge "Ativo" e botão "Descarregar RAM"
    fireEvent.click(screen.getByRole("button", { name: /Whisper Turbo — Ativo na memória/ }));
    expect(screen.getByText("Ativo")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Descarregar RAM" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("assistant_unload_memory"));
    expect(container.querySelector(".voice-model-dot.is-unloaded")).not.toBeNull();
  });

  it("mostra estado sem modelo e atalho para baixar quando nenhum STT está instalado", async () => {
    const onOpenAssistant = vi.fn();
    vi.mocked(invoke).mockResolvedValue(baseStatus({ listeningReady: false, voiceModelState: "unloaded" }));
    const { container } = render(<VoiceModelSelector onOpenAssistant={onOpenAssistant} />);

    const trigger = await screen.findByRole("button", { name: /Nenhum modelo de voz instalado/ });
    expect(container.querySelector(".voice-model-dot.is-none")).not.toBeNull();
    expect(screen.getByRole("button", { name: /Responder pelo nome indisponível/ })).toBeDisabled();
    fireEvent.click(trigger);
    fireEvent.click(screen.getByRole("button", { name: "Baixar modelos" }));
    expect(onOpenAssistant).toHaveBeenCalledTimes(1);
  });

  it("permite ativar e desativar o responder pelo nome pelo atalho e pelo popover", async () => {
    const initial = baseStatus({
      listeningReady: true,
      voiceModelState: "ready",
      config: { ...baseStatus().config, sttModel: "parakeet-ultra-int8", wakeWord: false, wakeName: "Pulse" },
      models: [
        { id: "silero-vad", kind: "vad", label: "Silero VAD", description: "VAD", bytes: 2_000_000, installed: true },
        { id: "parakeet-ultra-int8", kind: "stt", label: "Parakeet Ultra (int8)", description: "Rápido", bytes: 670_000_000, installed: true },
      ],
    });
    const enabled = { ...initial, config: { ...initial.config, wakeWord: true } };

    vi.mocked(invoke).mockImplementation((cmd: string, args?: unknown) => {
      if (cmd === "assistant_get_status") return Promise.resolve(initial);
      if (cmd === "assistant_save_config") {
        const cfg = (args as { config: AssistantStatus["config"] }).config;
        return Promise.resolve({ ...initial, config: cfg });
      }
      return Promise.resolve(undefined);
    });

    render(<VoiceModelSelector />);

    // Ativa pelo botão de atalho rápido (microfone ao lado)
    const wakeBtn = await screen.findByRole("button", { name: /Responder pelo nome desligado/ });
    expect(wakeBtn).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(wakeBtn);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("assistant_save_config", {
        config: expect.objectContaining({ wakeWord: true }),
      }),
    );
    expect(await screen.findByRole("button", { name: /Responder pelo nome ativo/ })).toHaveAttribute("aria-pressed", "true");

    // Desativa pelo switch dentro do popover
    fireEvent.click(screen.getByRole("button", { name: /Parakeet Ultra \(int8\) — Ativo na memória/ }));
    const wakeSwitch = screen.getByRole("switch", { name: /Responder pelo nome/ });
    expect(wakeSwitch).toHaveAttribute("aria-checked", "true");
    fireEvent.click(wakeSwitch);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("assistant_save_config", {
        config: expect.objectContaining({ wakeWord: false }),
      }),
    );
    expect(enabled.config.wakeWord).toBe(true);
  });
});

describe("AssistantHub · abas", () => {
  it("troca de aba, lembra a escolha e mostra a configuração ao lado", async () => {
    window.localStorage.removeItem("pulse.assistant.tab");
    vi.mocked(listen).mockImplementation(() => Promise.resolve(() => {}));
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "dictation_list_history") return Promise.resolve([]);
      if (cmd === "vocabulary_get") return Promise.resolve({ models: {}, referenceModel: null });
      if (cmd === "vocabulary_status") return Promise.resolve({ running: false, progress: null, last: null, pending: 0 });
      if (cmd === "dictation_get_state") return Promise.resolve({ phase: "idle" });
      if (cmd === "dictation_paste_support" || cmd === "assistant_list_models") return Promise.resolve(null);
      return Promise.resolve(baseStatus());
    });
    render(<AssistantHub betaConfig={{ ...DEFAULT_BETA_FEATURES, pulseAssistant: true }} onBetaConfigChange={() => {}} />);
    const assistantTab = await screen.findByRole("tab", { name: /Assistente/ });
    expect(assistantTab).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("complementary", { name: "Configuração do assistente" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /Ditado/ }));
    expect(screen.getByRole("tab", { name: /Ditado/ })).toHaveAttribute("aria-selected", "true");
    expect(window.localStorage.getItem("pulse.assistant.tab")).toBe("dictation");
    const aside = await screen.findByRole("complementary", { name: "Configuração do ditado" });
    expect(within(aside).getByRole("checkbox", { name: "Atalho global de ditado" })).toBeInTheDocument();
    // Palavras aprendidas começam desligadas e não dependem do polimento com IA.
    const learned = within(aside).getByRole("checkbox", { name: "Palavras aprendidas" });
    expect(learned).not.toBeChecked();
    expect(within(aside).getByRole("checkbox", { name: "Polimento com IA" })).not.toBeChecked();
    expect(screen.queryByText("Nenhuma palavra aprendida ainda.")).not.toBeInTheDocument();
    fireEvent.click(learned);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "assistant_save_config",
        expect.objectContaining({
          config: expect.objectContaining({
            dictation: expect.objectContaining({ learnedWordsEnabled: true, postProcessEnabled: false }),
          }),
        }),
      ),
    );

    // A reunião usa a mesma lista e o mesmo interruptor.
    fireEvent.click(screen.getByRole("tab", { name: /Reuniões/ }));
    const meetingAside = await screen.findByRole("complementary", { name: "Configuração de reuniões" });
    const meetingLearned = within(meetingAside).getByRole("checkbox", { name: "Palavras aprendidas nas reuniões" });
    expect(meetingLearned).not.toBeChecked();
    vi.mocked(invoke).mockClear();
    fireEvent.click(meetingLearned);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "assistant_save_config",
        expect.objectContaining({
          config: expect.objectContaining({ dictation: expect.objectContaining({ learnedWordsEnabled: true }) }),
        }),
      ),
    );
    window.localStorage.removeItem("pulse.assistant.tab");
  });
});
