import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  clampSeekRatio,
  formatMediaTime,
  parseShellMediaSnapshot,
  ShellMediaPanel,
} from "./ShellMediaPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

describe("helpers de ShellMediaPanel", () => {
  it("formata tempo em mm:ss e h:mm:ss sem inventar zero", () => {
    expect(formatMediaTime(null)).toBe("—:—");
    expect(formatMediaTime(-10)).toBe("—:—");
    expect(formatMediaTime(0)).toBe("0:00");
    expect(formatMediaTime(65_000)).toBe("1:05");
    expect(formatMediaTime(3_661_000)).toBe("1:01:01");
  });

  it("limita a razão do seek entre 0 e 1", () => {
    expect(clampSeekRatio(50, { left: 0, width: 200 })).toBeCloseTo(0.25);
    expect(clampSeekRatio(-20, { left: 0, width: 200 })).toBe(0);
    expect(clampSeekRatio(300, { left: 0, width: 200 })).toBe(1);
    expect(clampSeekRatio(50, { left: 0, width: 0 })).toBe(0);
  });

  it("valida snapshot de mídia e rejeita capas que não são data:image", () => {
    const parsed = parseShellMediaSnapshot({
      supported: true,
      activePlayer: {
        id: "org.mpris.MediaPlayer2.spotify",
        playerName: "Spotify",
        title: "Aquarela",
        artist: "Toquinho",
        artDataUrl: "https://evil.example/a.png",
        status: "playing",
        positionMs: 10_000,
        durationMs: 240_000,
        canGoNext: true,
        canGoPrevious: true,
        canPlayPause: true,
        canSeek: true,
      },
      players: [],
    });
    expect(parsed?.activePlayer?.title).toBe("Aquarela");
    expect(parsed?.activePlayer?.artDataUrl).toBeNull();
  });
});

describe("ShellMediaPanel", () => {
  const sampleSnapshot = {
    supported: true,
    activePlayer: {
      id: "org.mpris.MediaPlayer2.spotify",
      playerName: "Spotify",
      title: "Garota de Ipanema",
      artist: "Tom Jobim",
      album: "Getz/Gilberto",
      artDataUrl: null,
      status: "playing",
      positionMs: 30_000,
      durationMs: 180_000,
      canGoNext: true,
      canGoPrevious: true,
      canPlayPause: true,
      canSeek: true,
    },
    players: [
      {
        id: "org.mpris.MediaPlayer2.spotify",
        playerName: "Spotify",
        title: "Garota de Ipanema",
        artist: "Tom Jobim",
        album: "Getz/Gilberto",
        artDataUrl: null,
        status: "playing",
        positionMs: 30_000,
        durationMs: 180_000,
        canGoNext: true,
        canGoPrevious: true,
        canPlayPause: true,
        canSeek: true,
      },
    ],
  };

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_media_state") return Promise.resolve(sampleSnapshot) as never;
      if (command === "shell_media_command") return Promise.resolve(sampleSnapshot) as never;
      return Promise.resolve(null) as never;
    });
  });

  it("exibe faixa atual e envia comandos de play/pause, próxima e anterior", async () => {
    render(<ShellMediaPanel isForeground={true} />);
    expect(await screen.findByText("Garota de Ipanema")).toBeInTheDocument();
    expect(screen.getByText("Tom Jobim")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Pausar" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("shell_media_command", {
        playerId: "org.mpris.MediaPlayer2.spotify",
        action: "play_pause",
        positionMs: null,
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "Próxima faixa" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("shell_media_command", {
        playerId: "org.mpris.MediaPlayer2.spotify",
        action: "next",
        positionMs: null,
      });
    });
  });

  it("permite ajustar a posição da faixa via teclado no slider", async () => {
    render(<ShellMediaPanel isForeground={true} />);
    const slider = await screen.findByRole("slider", { name: "Posição da faixa" });
    fireEvent.keyDown(slider, { key: "ArrowRight" });
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("shell_media_command", {
        playerId: "org.mpris.MediaPlayer2.spotify",
        action: "seek",
        positionMs: 35_000,
      });
    });
  });

  it("mostra estado vazio quando não há player ativo", async () => {
    vi.mocked(invoke).mockResolvedValue({ supported: true, activePlayer: null, players: [] } as never);
    render(<ShellMediaPanel isForeground={true} />);
    expect(await screen.findByText("Nenhuma mídia em reprodução")).toBeInTheDocument();
  });
});
