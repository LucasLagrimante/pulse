import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AppWindow, Search, X } from "lucide-react";
import { type KeyboardEvent, memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { usePlatform } from "./platform";
import "./WindowSwitcher.css";

/** Janela como o Rust envia (`window_switcher::linux::SwitcherWindow`). */
export type SwitcherWindow = {
  id: number;
  title: string;
  appName: string;
  iconUrl: string | null;
  pid: number | null;
  minimized: boolean;
  current: boolean;
  otherDesktop: number | null;
};

export type SwitcherState = {
  open: boolean;
  sessionId: number;
  mode: "hold" | "search";
  windows: SwitcherWindow[];
  selected: number;
  columns: number;
};

export type SwitcherThumbnail = {
  id: number;
  dataUrl: string;
  width: number;
  height: number;
  stale: boolean;
  ageMs: number;
};

export type SwitcherMetrics = {
  pid: number;
  memoryBytes: number | null;
  cpuPercent: number | null;
  processes: number;
};

type Snapshot = {
  state: SwitcherState;
  thumbnails: SwitcherThumbnail[];
  metrics: SwitcherMetrics[];
};

const CLOSED: SwitcherState = { open: false, sessionId: 0, mode: "hold", windows: [], selected: 0, columns: 1 };

/** Sem acento e minúsculo, para a busca casar "codigo" com "Código". */
export function normalizeSearch(text: string): string {
  return text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().trim();
}

export function filterWindows(windows: SwitcherWindow[], query: string): SwitcherWindow[] {
  const needle = normalizeSearch(query);
  if (!needle) return windows;
  const terms = needle.split(/\s+/);
  return windows.filter(w => {
    const hay = normalizeSearch(`${w.title} ${w.appName}`);
    return terms.every(term => hay.includes(term));
  });
}

export function formatMemory(bytes: number | null | undefined): string | null {
  if (bytes == null || typeof bytes !== "number" || Number.isNaN(bytes) || bytes <= 0) return null;
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) return `${(mb / 1024).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} GB`;
  return `${Math.round(mb).toLocaleString("pt-BR")} MB`;
}

export function formatCpu(pct: number | null | undefined): string | null {
  if (pct == null || typeof pct !== "number" || Number.isNaN(pct)) return null;
  if (pct < 0.1) return "<0,1%";
  return `${pct.toLocaleString("pt-BR", { maximumFractionDigits: pct < 10 ? 1 : 0 })}%`;
}

function processesLabel(count: number | null | undefined): string {
  const n = count != null && count > 0 ? count : 1;
  return `Memória do app (${n} ${n === 1 ? "processo" : "processos"})`;
}

function wrap(index: number, len: number): number {
  return len === 0 ? 0 : ((index % len) + len) % len;
}

type CardProps = {
  win: SwitcherWindow;
  index: number;
  selected: boolean;
  thumb: SwitcherThumbnail | undefined;
  metrics: SwitcherMetrics | undefined;
  onHover: (index: number) => void;
  onPick: (id: number) => void;
  onClose: (id: number) => void;
};

const SwitcherCard = memo(function SwitcherCard({
  win,
  index,
  selected,
  thumb,
  metrics,
  onHover,
  onPick,
  onClose,
}: CardProps) {
  const ref = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const node = ref.current;
    if (selected && node && typeof node.scrollIntoView === "function") node.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const cpu = formatCpu(metrics?.cpuPercent);
  const ram = formatMemory(metrics?.memoryBytes);
  const measuring = win.pid != null && metrics == null;
  const thumbNote = thumb?.stale
    ? win.minimized
      ? "Última imagem antes de minimizar"
      : "Imagem anterior"
    : null;

  return (
    <button
      ref={ref}
      type="button"
      role="option"
      aria-selected={selected}
      className={`ws-card${selected ? " is-selected" : ""}${win.minimized ? " is-minimized" : ""}`}
      onMouseEnter={() => onHover(index)}
      onClick={() => onPick(win.id)}
      onAuxClick={event => {
        if (event.button === 1) {
          event.preventDefault();
          onClose(win.id);
        }
      }}
      title={win.title}
    >
      <span className="ws-thumb">
        {thumb ? (
          <img className="ws-thumb-img" src={thumb.dataUrl} alt="" draggable={false} />
        ) : (
          <span className="ws-thumb-empty">
            {win.iconUrl ? (
              <img className="ws-thumb-icon" src={win.iconUrl} alt="" draggable={false} />
            ) : (
              <AppWindow className="ws-thumb-icon" aria-hidden="true" />
            )}
            <small>{win.minimized ? "Minimizada" : "Sem prévia"}</small>
          </span>
        )}
        {thumbNote && <span className="ws-thumb-note">{thumbNote}</span>}
        <span
          className="ws-close"
          role="button"
          tabIndex={-1}
          aria-label={`Fechar ${win.title}`}
          title="Fechar janela (Q)"
          onClick={event => {
            event.stopPropagation();
            onClose(win.id);
          }}
        >
          <X size={13} aria-hidden="true" />
        </span>
      </span>
      <span className="ws-meta">
        {win.iconUrl ? (
          <img className="ws-app-icon" src={win.iconUrl} alt="" draggable={false} />
        ) : (
          <span className="ws-app-icon ws-app-initial" aria-hidden="true">
            {win.appName.slice(0, 1).toUpperCase()}
          </span>
        )}
        <span className="ws-text">
          <strong>{win.title}</strong>
          <span>{win.appName}</span>
        </span>
      </span>
      <span className="ws-chips">
        {cpu && <span className="ws-chip" title="CPU do app (todos os processos)">CPU {cpu}</span>}
        {ram && <span className="ws-chip" title={processesLabel(metrics?.processes)}>{ram}</span>}
        {measuring && <span className="ws-chip is-muted">medindo…</span>}
        {win.pid == null && <span className="ws-chip is-muted" title="A janela não informa o processo (_NET_WM_PID)">uso indisponível</span>}
        {win.otherDesktop != null && <span className="ws-chip is-info">Área {win.otherDesktop}</span>}
        {win.current && <span className="ws-chip is-accent">atual</span>}
      </span>
    </button>
  );
});

/** Pulse Alt+Tab: painel da janela `window-switcher` (Linux X11). */
export function WindowSwitcher() {
  // Windows: janela opaca do tamanho do painel (sem a folga da sombra).
  const rootClass = usePlatform().os === "windows" ? "ws-root ws-root--windows" : "ws-root";
  const [state, setState] = useState<SwitcherState>(CLOSED);
  const [thumbs, setThumbs] = useState<Map<number, SwitcherThumbnail>>(() => new Map());
  const [metrics, setMetrics] = useState<Map<number, SwitcherMetrics>>(() => new Map());
  const [query, setQuery] = useState("");
  const [searchIndex, setSearchIndex] = useState(0);
  const sessionRef = useRef(0);
  const modeRef = useRef<SwitcherState["mode"]>("hold");
  const inputRef = useRef<HTMLInputElement>(null);

  /** Sessão nova zera miniaturas, métricas e busca (qualquer evento pode chegar primeiro). */
  const enterSession = useCallback((sessionId: number) => {
    if (sessionId === sessionRef.current) return;
    sessionRef.current = sessionId;
    setThumbs(new Map());
    setMetrics(new Map());
    setQuery("");
  }, []);

  const mergeThumbs = useCallback((sessionId: number, list: SwitcherThumbnail[]) => {
    if (sessionId < sessionRef.current) return;
    enterSession(sessionId);
    setThumbs(prev => {
      const next = new Map(prev);
      for (const thumb of list) next.set(thumb.id, thumb);
      return next;
    });
  }, [enterSession]);

  const mergeMetrics = useCallback((sessionId: number, list: SwitcherMetrics[]) => {
    if (sessionId < sessionRef.current) return;
    enterSession(sessionId);
    setMetrics(new Map(list.map(m => [m.pid, m])));
  }, [enterSession]);

  const applyState = useCallback((next: SwitcherState) => {
    if (next.open) {
      if (next.sessionId < sessionRef.current) return;
      enterSession(next.sessionId);
    }
    // Ao entrar na busca, parte da janela que estava selecionada.
    const nextMode = next.open ? next.mode : "hold";
    if (nextMode === "search" && modeRef.current !== "search") setSearchIndex(next.selected);
    modeRef.current = nextMode;
    setState(next);
  }, [enterSession]);

  useEffect(() => {
    let disposed = false;
    const unlisten: Array<() => void> = [];
    void invoke<Snapshot | null>("window_switcher_snapshot")
      .then(snapshot => {
        if (disposed || !snapshot) return;
        applyState(snapshot.state);
        if (snapshot.state.open) {
          mergeThumbs(snapshot.state.sessionId, snapshot.thumbnails);
          mergeMetrics(snapshot.state.sessionId, snapshot.metrics);
        }
      })
      .catch(() => undefined);
    void Promise.all([
      listen<SwitcherState>("pulse://switcher-state", event => applyState(event.payload)),
      listen<{ sessionId: number; thumbnails: SwitcherThumbnail[] }>("pulse://switcher-thumbs", event =>
        mergeThumbs(event.payload.sessionId, event.payload.thumbnails),
      ),
      listen<{ sessionId: number; metrics: SwitcherMetrics[] }>("pulse://switcher-metrics", event =>
        mergeMetrics(event.payload.sessionId, event.payload.metrics),
      ),
    ]).then(fns => {
      if (disposed) fns.forEach(fn => fn());
      else unlisten.push(...fns);
    }).catch(() => undefined);
    return () => {
      disposed = true;
      unlisten.forEach(fn => fn());
    };
  }, [applyState, mergeMetrics, mergeThumbs]);

  const searching = state.open && state.mode === "search";
  const visible = useMemo(
    () => (searching ? filterWindows(state.windows, query) : state.windows),
    [searching, state.windows, query],
  );
  const selectedIndex = searching ? Math.min(searchIndex, Math.max(visible.length - 1, 0)) : state.selected;

  useEffect(() => {
    if (searching) inputRef.current?.focus();
  }, [searching]);

  const handleHover = useCallback(
    (index: number) => {
      if (searching) {
        setSearchIndex(index);
      } else {
        void invoke("window_switcher_select", { sessionId: state.sessionId, index }).catch(() => undefined);
      }
    },
    [searching, state.sessionId],
  );

  const handlePick = useCallback(
    (windowId: number) => {
      void invoke("window_switcher_commit", { sessionId: state.sessionId, windowId }).catch(() => undefined);
    },
    [state.sessionId],
  );

  const handleClose = useCallback(
    (windowId: number) => {
      void invoke("window_switcher_close_window", { sessionId: state.sessionId, windowId }).catch(() => undefined);
    },
    [state.sessionId],
  );

  const handleSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    const len = visible.length;
    const cols = Math.max(state.columns, 1);
    let next: number | null = null;
    if (event.key === "ArrowRight" || (event.key === "Tab" && !event.shiftKey)) next = wrap(selectedIndex + 1, len);
    else if (event.key === "ArrowLeft" || (event.key === "Tab" && event.shiftKey)) next = wrap(selectedIndex - 1, len);
    else if (event.key === "ArrowDown") next = selectedIndex + cols < len ? selectedIndex + cols : selectedIndex;
    else if (event.key === "ArrowUp") next = selectedIndex - cols >= 0 ? selectedIndex - cols : selectedIndex;
    else if (event.key === "Enter") {
      event.preventDefault();
      const target = visible[selectedIndex];
      if (target) handlePick(target.id);
      return;
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (query) setQuery("");
      else void invoke("window_switcher_cancel", { sessionId: state.sessionId }).catch(() => undefined);
      return;
    }
    if (next != null) {
      event.preventDefault();
      setSearchIndex(next);
    }
  };

  if (!state.open) {
    return <div className={rootClass} aria-hidden="true" />;
  }

  const metricsFor = (win: SwitcherWindow) => (win.pid != null ? metrics.get(win.pid) : undefined);

  return (
    <div className={rootClass}>
      <section className="ws-panel" aria-label="Pulse Alt+Tab">
        <header className="ws-header">
          {searching ? (
            <label className="ws-search">
              <Search size={15} aria-hidden="true" />
              <input
                ref={inputRef}
                value={query}
                placeholder="Buscar janela por título ou app…"
                aria-label="Buscar janela"
                onChange={event => {
                  setQuery(event.target.value);
                  setSearchIndex(0);
                }}
                onKeyDown={handleSearchKey}
                spellCheck={false}
              />
            </label>
          ) : (
            <div className="ws-title">
              <strong>{visible[selectedIndex]?.title ?? "Janelas"}</strong>
              <span>{visible[selectedIndex]?.appName}</span>
            </div>
          )}
          <span className="ws-count">
            {visible.length === state.windows.length
              ? `${state.windows.length} ${state.windows.length === 1 ? "janela" : "janelas"}`
              : `${visible.length} de ${state.windows.length}`}
          </span>
        </header>

        {visible.length === 0 ? (
          <p className="ws-empty">Nenhuma janela corresponde à busca.</p>
        ) : (
          <div
            className="ws-grid"
            role="listbox"
            aria-label="Janelas abertas"
            style={{ ["--ws-cols" as string]: String(Math.max(state.columns, 1)) }}
          >
            {visible.map((win, index) => (
              <SwitcherCard
                key={win.id}
                win={win}
                index={index}
                selected={index === selectedIndex}
                thumb={thumbs.get(win.id)}
                metrics={metricsFor(win)}
                onHover={handleHover}
                onPick={handlePick}
                onClose={handleClose}
              />
            ))}
          </div>
        )}

        <footer className="ws-hints">
          {searching ? (
            <>
              <span><kbd>↑↓←→</kbd> navegar</span>
              <span><kbd>Enter</kbd> abrir</span>
              <span><kbd>Esc</kbd> {query ? "limpar" : "fechar"}</span>
            </>
          ) : (
            <>
              <span><kbd>Tab</kbd> próxima</span>
              <span><kbd>Shift</kbd>+<kbd>Tab</kbd> anterior</span>
              <span><kbd>Q</kbd> fechar janela</span>
              <span><kbd>Espaço</kbd> buscar</span>
              <span><kbd>Esc</kbd> cancelar</span>
            </>
          )}
        </footer>
      </section>
    </div>
  );
}
