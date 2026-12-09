import { invoke } from "@tauri-apps/api/core";
import { Disc3, Music2, Pause, Play, SkipBack, SkipForward } from "lucide-react";
import { type KeyboardEvent, type PointerEvent, useCallback, useEffect, useRef, useState } from "react";
import "./ShellMediaPanel.css";

export type ShellMediaPlayer = {
  id: string;
  playerName: string;
  title: string;
  artist: string | null;
  album: string | null;
  artDataUrl: string | null;
  status: "playing" | "paused" | "stopped";
  positionMs: number | null;
  durationMs: number | null;
  canGoNext: boolean;
  canGoPrevious: boolean;
  canPlayPause: boolean;
  canSeek: boolean;
};

export type ShellMediaSnapshot = {
  supported: boolean;
  activePlayer: ShellMediaPlayer | null;
  players: ShellMediaPlayer[];
};

const POLL_MS = 2000;
const SEEK_STEP_MS = 5000;

const str = (v: unknown) => (typeof v === "string" ? v.trim() : "");
const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null);

function parsePlayer(raw: unknown): ShellMediaPlayer | null {
  if (raw == null || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const id = str(r.id);
  const title = str(r.title);
  if (!id || !title) return null;
  const art = str(r.artDataUrl);
  const status = r.status === "playing" ? "playing" : r.status === "paused" ? "paused" : "stopped";
  return {
    id,
    playerName: str(r.playerName) || "Player",
    title,
    artist: str(r.artist) || null,
    album: str(r.album) || null,
    artDataUrl: art.startsWith("data:image/") ? art : null,
    status,
    positionMs: num(r.positionMs),
    durationMs: num(r.durationMs),
    canGoNext: r.canGoNext === true,
    canGoPrevious: r.canGoPrevious === true,
    canPlayPause: r.canPlayPause !== false,
    canSeek: r.canSeek === true,
  };
}

export function parseShellMediaSnapshot(value: unknown): ShellMediaSnapshot | null {
  if (value == null || typeof value !== "object") return null;
  const raw = value as Record<string, unknown>;
  const players = Array.isArray(raw.players)
    ? raw.players.map(parsePlayer).filter((p): p is ShellMediaPlayer => p != null)
    : [];
  const activePlayer = parsePlayer(raw.activePlayer) ?? players[0] ?? null;
  return {
    supported: raw.supported === true,
    activePlayer,
    players,
  };
}

export function formatMediaTime(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return "—:—";
  const totalSeconds = Math.floor(ms / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const mm = hours > 0 ? String(minutes).padStart(2, "0") : String(minutes);
  const ss = String(seconds).padStart(2, "0");
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

export function clampSeekRatio(clientX: number, rect: { left: number; width: number }): number {
  if (!Number.isFinite(rect.width) || rect.width <= 0) return 0;
  const ratio = (clientX - rect.left) / rect.width;
  return Math.min(1, Math.max(0, ratio));
}

export function ShellMediaPanel({ isForeground }: { isForeground: boolean | null }) {
  const [snapshot, setSnapshot] = useState<ShellMediaSnapshot | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [pulsingBtn, setPulsingBtn] = useState<string | null>(null);
  const [dragMs, setDragMs] = useState<number | null>(null);
  const [livePositionMs, setLivePositionMs] = useState<number | null>(null);
  const [openKey, setOpenKey] = useState(0);
  const trackRef = useRef<HTMLDivElement | null>(null);
  const draggingRef = useRef(false);
  const disposedRef = useRef(false);

  const load = useCallback(() => {
    return invoke<unknown>("get_shell_media_state")
      .then(value => {
        if (disposedRef.current) return;
        const parsed = parseShellMediaSnapshot(value);
        setSnapshot(parsed);
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    disposedRef.current = false;
    return () => {
      disposedRef.current = true;
    };
  }, []);

  useEffect(() => {
    if (isForeground === true) {
      setOpenKey(k => k + 1);
    }
    if (isForeground === false) return undefined;
    void load();
    const timer = window.setInterval(() => void load(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [isForeground, load]);

  const currentPlayer: ShellMediaPlayer | null = (() => {
    if (!snapshot) return null;
    if (selectedId) {
      const found = snapshot.players.find(p => p.id === selectedId);
      if (found) return found;
    }
    return snapshot.activePlayer ?? snapshot.players[0] ?? null;
  })();

  // Sincroniza posição local com a leitura mais recente do backend.
  useEffect(() => {
    if (!draggingRef.current) {
      setLivePositionMs(currentPlayer?.positionMs ?? null);
    }
  }, [currentPlayer?.id, currentPlayer?.positionMs]);

  // Interpola o progresso a cada 1s enquanto o player estiver tocando.
  useEffect(() => {
    if (isForeground === false || currentPlayer?.status !== "playing" || currentPlayer.positionMs == null) {
      return undefined;
    }
    const maxMs = currentPlayer.durationMs;
    const timer = window.setInterval(() => {
      if (draggingRef.current) return;
      setLivePositionMs(prev => {
        if (prev == null) return prev;
        const next = prev + 1000;
        return maxMs != null ? Math.min(maxMs, next) : next;
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [isForeground, currentPlayer?.status, currentPlayer?.durationMs, currentPlayer?.positionMs]);

  const triggerPulse = (key: string) => {
    setPulsingBtn(key);
    window.setTimeout(() => {
      setPulsingBtn(prev => (prev === key ? null : prev));
    }, 280);
  };

  const sendCommand = (action: "play_pause" | "next" | "previous" | "seek", positionMs?: number) => {
    if (!currentPlayer) return;
    if (action !== "seek") triggerPulse(action);
    setBusyAction(action);
    invoke<unknown>("shell_media_command", {
      playerId: currentPlayer.id,
      action,
      positionMs: positionMs ?? null,
    })
      .then(value => {
        if (disposedRef.current) return;
        const parsed = parseShellMediaSnapshot(value);
        if (parsed) setSnapshot(parsed);
      })
      .catch(() => undefined)
      .finally(() => {
        if (!disposedRef.current) setBusyAction(null);
      });
  };

  const ratioToMs = (clientX: number): number | null => {
    if (!trackRef.current || currentPlayer?.durationMs == null) return null;
    const rect = trackRef.current.getBoundingClientRect();
    return Math.round(clampSeekRatio(clientX, rect) * currentPlayer.durationMs);
  };

  const handleTrackPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (!currentPlayer?.canSeek || currentPlayer.durationMs == null) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    draggingRef.current = true;
    const ms = ratioToMs(event.clientX);
    if (ms != null) setDragMs(ms);
  };

  const handleTrackPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    const ms = ratioToMs(event.clientX);
    if (ms != null) setDragMs(ms);
  };

  const handleTrackPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    const ms = ratioToMs(event.clientX) ?? dragMs;
    setDragMs(null);
    if (ms != null) {
      setLivePositionMs(ms);
      sendCommand("seek", ms);
    }
  };

  const handleTrackKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!currentPlayer?.canSeek || currentPlayer.durationMs == null) return;
    const base = livePositionMs ?? currentPlayer.positionMs ?? 0;
    let next: number | null = null;
    if (event.key === "ArrowRight") next = Math.min(currentPlayer.durationMs, base + SEEK_STEP_MS);
    else if (event.key === "ArrowLeft") next = Math.max(0, base - SEEK_STEP_MS);
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = currentPlayer.durationMs;
    if (next == null) return;
    event.preventDefault();
    setLivePositionMs(next);
    sendCommand("seek", next);
  };

  if (!snapshot) {
    return (
      <section className="shell-media" aria-label="Tocador de mídia">
        <div className="shell-media-empty">
          <Music2 size={20} aria-hidden="true" />
          <span>Verificando tocadores ativos…</span>
        </div>
      </section>
    );
  }

  if (!currentPlayer) {
    return (
      <section key={openKey} className="shell-media is-entering" aria-label="Tocador de mídia">
        <div className="shell-media-empty">
          <Music2 size={22} aria-hidden="true" />
          <strong>Nenhuma mídia em reprodução</strong>
          <span>Inicie uma música ou vídeo para controlar direto da Barra Superior.</span>
        </div>
      </section>
    );
  }

  const isPlaying = currentPlayer.status === "playing";
  const displayPosMs = dragMs ?? livePositionMs;
  const durationMs = currentPlayer.durationMs;
  const progressPct =
    durationMs != null && durationMs > 0 && displayPosMs != null
      ? Math.min(100, Math.max(0, (displayPosMs / durationMs) * 100))
      : 0;

  return (
    <section
      key={openKey}
      className={`shell-media is-entering${isPlaying ? " is-playing" : ""}`}
      aria-label="Tocador de mídia"
    >
      <div className="shell-media-aura" aria-hidden="true" />

      {snapshot.players.length > 1 && (
        <div className="shell-media-switcher" role="tablist" aria-label="Tocadores ativos">
          {snapshot.players.map(player => {
            const active = player.id === currentPlayer.id;
            return (
              <button
                key={player.id}
                type="button"
                role="tab"
                aria-selected={active}
                className={`shell-media-pill${active ? " is-active" : ""}`}
                onClick={() => setSelectedId(player.id)}
              >
                <span className={`shell-media-dot${player.status === "playing" ? " is-live" : ""}`} aria-hidden="true" />
                <span>{player.playerName}</span>
              </button>
            );
          })}
        </div>
      )}

      <div className="shell-media-hero">
        <div className={`shell-media-art${isPlaying ? " is-playing" : ""}`}>
          {currentPlayer.artDataUrl ? (
            <img src={currentPlayer.artDataUrl} alt={`Capa de ${currentPlayer.title}`} draggable={false} />
          ) : (
            <div className="shell-media-art-fallback" aria-hidden="true">
              <Disc3 size={32} className="shell-media-disc" />
            </div>
          )}
        </div>

        <div className="shell-media-meta">
          <div className="shell-media-source">
            <span className={`shell-media-eq${isPlaying ? " is-playing" : ""}`} aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
            <span>{currentPlayer.playerName}</span>
            <span className="shell-media-state-tag">{isPlaying ? "Tocando" : "Pausado"}</span>
          </div>
          <h3 className="shell-media-title" title={currentPlayer.title}>
            {currentPlayer.title}
          </h3>
          {currentPlayer.artist && (
            <p className="shell-media-artist" title={currentPlayer.artist}>
              {currentPlayer.artist}
            </p>
          )}
          {currentPlayer.album && (
            <p className="shell-media-album" title={currentPlayer.album}>
              {currentPlayer.album}
            </p>
          )}
        </div>
      </div>

      <div className="shell-media-progress">
        <div
          ref={trackRef}
          className={`shell-media-track${currentPlayer.canSeek ? " is-seekable" : ""}${dragMs != null ? " is-dragging" : ""}`}
          role="slider"
          tabIndex={currentPlayer.canSeek ? 0 : -1}
          aria-label="Posição da faixa"
          aria-valuemin={0}
          aria-valuemax={durationMs ?? 0}
          aria-valuenow={displayPosMs ?? 0}
          aria-valuetext={`${formatMediaTime(displayPosMs)} de ${formatMediaTime(durationMs)}`}
          aria-disabled={!currentPlayer.canSeek}
          onPointerDown={handleTrackPointerDown}
          onPointerMove={handleTrackPointerMove}
          onPointerUp={handleTrackPointerUp}
          onPointerCancel={handleTrackPointerUp}
          onKeyDown={handleTrackKeyDown}
        >
          <div className="shell-media-track-fill" style={{ width: `${progressPct}%` }} />
          {currentPlayer.canSeek && (
            <span className="shell-media-track-thumb" style={{ left: `${progressPct}%` }} aria-hidden="true" />
          )}
        </div>
        <div className="shell-media-times">
          <span>{formatMediaTime(displayPosMs)}</span>
          <span>{formatMediaTime(durationMs)}</span>
        </div>
      </div>

      <div className="shell-media-controls">
        <button
          type="button"
          className={`shell-media-btn${pulsingBtn === "previous" ? " is-pulsing" : ""}`}
          title="Faixa anterior"
          aria-label="Faixa anterior"
          disabled={!currentPlayer.canGoPrevious || busyAction === "previous"}
          onClick={() => sendCommand("previous")}
        >
          <SkipBack size={18} aria-hidden="true" />
        </button>

        <button
          type="button"
          className={`shell-media-btn shell-media-btn-primary${isPlaying ? " is-playing" : ""}${
            pulsingBtn === "play_pause" ? " is-pulsing" : ""
          }`}
          title={isPlaying ? "Pausar" : "Reproduzir"}
          aria-label={isPlaying ? "Pausar" : "Reproduzir"}
          disabled={!currentPlayer.canPlayPause || busyAction === "play_pause"}
          onClick={() => sendCommand("play_pause")}
        >
          {isPlaying ? <Pause size={20} aria-hidden="true" /> : <Play size={20} aria-hidden="true" />}
        </button>

        <button
          type="button"
          className={`shell-media-btn${pulsingBtn === "next" ? " is-pulsing" : ""}`}
          title="Próxima faixa"
          aria-label="Próxima faixa"
          disabled={!currentPlayer.canGoNext || busyAction === "next"}
          onClick={() => sendCommand("next")}
        >
          <SkipForward size={18} aria-hidden="true" />
        </button>
      </div>
    </section>
  );
}
