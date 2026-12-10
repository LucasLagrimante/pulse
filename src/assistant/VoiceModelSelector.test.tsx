import "@testing-library/jest-dom/vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { AssistantStatus } from "./assistantApi";
import { VoiceModelSelector } from "./VoiceModelSelector";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));

const status = {
  enabled: true,
  platformSupported: true,
  hostAvailable: true,
  hostRunning: false,
  hostError: null,
  keyConfigured: true,
  braveConfigured: false,
  listeningReady: true,
  voiceReady: true,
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
    sttModel: "parakeet-ultra-int8",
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
    { id: "parakeet-ultra-int8", kind: "stt", label: "Ultra int8", description: "STT", bytes: 670_000_000, installed: true },
    { id: "supertonic-3", kind: "tts", label: "Supertonic 3", description: "Voz", bytes: 129_000_000, installed: false },
  ],
  downloads: [],
  usage: null,
  history: [],
  voiceModelState: "ready",
  voiceModelError: null,
} as unknown as AssistantStatus;

/**
 * Popover do seletor de voz (P1-5): `Esc` era tratado no `keydown` do
 * documento escrito à mão e devolvia o foco ao gatilho. Agora é o `DialogA11y`
 * do popover que faz as duas coisas — o teste trava as duas.
 */
describe("VoiceModelSelector · teclado", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "assistant_get_status") return Promise.resolve(status);
      return Promise.resolve(undefined);
    });
  });

  it("fecha o popover no Esc e devolve o foco ao gatilho", async () => {
    render(<VoiceModelSelector onOpenAssistant={() => undefined} />);
    const gatilho = await screen.findByRole("button", { name: /Status do modelo/ });
    await waitFor(() => expect(gatilho).not.toBeDisabled());

    // O clique do jsdom não move o foco: quem abre pelo mouse já deixa o
    // gatilho focado no navegador, e é para ele que o hook devolve o foco.
    gatilho.focus();
    fireEvent.click(gatilho);
    expect(
      screen.getByRole("dialog", { name: "Selecionar modelo de reconhecimento de voz" }),
    ).toBeTruthy();
    fireEvent.keyDown(document, { key: "Escape" });

    expect(
      screen.queryByRole("dialog", { name: "Selecionar modelo de reconhecimento de voz" }),
    ).toBeNull();
    expect(gatilho).toHaveFocus();
  });
});
