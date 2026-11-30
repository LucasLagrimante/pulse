import { useCallback, useRef, useState, type CSSProperties, type RefObject } from "react";

/** Colunas da árvore da Análise de disco, na ordem do cabeçalho e das linhas. */
export const DISK_TREE_COLUMNS = [
  { id: "name", label: "NOME", className: "tree-col-name", min: 120, fallback: 300 },
  { id: "type", label: "TIPO", className: "tree-col-type", min: 56, fallback: 75 },
  { id: "size", label: "TAMANHO", className: "tree-col-size", min: 64, fallback: 100 },
  { id: "percent", label: "% TOTAL", className: "tree-col-percent", min: 64, fallback: 110 },
  { id: "files", label: "ARQUIVOS", className: "tree-col-count", min: 56, fallback: 70 },
  { id: "folders", label: "PASTAS", className: "tree-col-count", min: 50, fallback: 60 },
  { id: "date", label: "ÚLTIMA MODIFICAÇÃO", className: "tree-col-date", min: 90, fallback: 120 },
  { id: "actions", label: "AÇÕES", className: "tree-col-actions", min: 90, fallback: 145 },
] as const;

export type DiskTreeColumnId = (typeof DISK_TREE_COLUMNS)[number]["id"];
type ColumnWidths = Partial<Record<DiskTreeColumnId, number>>;

type TreeMode = "tree" | "split";
/** Larguras salvas por modo: o dividido é estreito e não deve afetar a Tree Window. */
const storageKey = (mode: TreeMode) => `pulse.diskAnalyzer.columnWidths.${mode}`;
/** Chave antiga, compartilhada entre os modos (descartada). */
const LEGACY_STORAGE_KEY = "pulse.diskAnalyzer.columnWidths";
const MAX_WIDTH = 900;
const KEY_STEP = 16;
/** No modo dividido só as 4 primeiras colunas aparecem (App.css). */
const SPLIT_VISIBLE = 4;

function clampWidth(id: DiskTreeColumnId, width: number): number {
  const col = DISK_TREE_COLUMNS.find(c => c.id === id);
  return Math.round(Math.min(MAX_WIDTH, Math.max(col?.min ?? 40, width)));
}

function readWidths(mode: TreeMode): ColumnWidths {
  try {
    localStorage.removeItem(LEGACY_STORAGE_KEY);
    const raw = localStorage.getItem(storageKey(mode));
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (parsed == null || typeof parsed !== "object") return {};
    const out: ColumnWidths = {};
    for (const col of DISK_TREE_COLUMNS) {
      const v = (parsed as Record<string, unknown>)[col.id];
      if (typeof v === "number" && Number.isFinite(v)) out[col.id] = clampWidth(col.id, v);
    }
    return out;
  } catch {
    return {};
  }
}

function saveWidths(mode: TreeMode, widths: ColumnWidths) {
  try {
    if (Object.keys(widths).length === 0) localStorage.removeItem(storageKey(mode));
    else localStorage.setItem(storageKey(mode), JSON.stringify(widths));
  } catch {
    /* armazenamento indisponível: as larguras valem só nesta sessão */
  }
}

/**
 * Larguras ajustáveis das colunas da árvore (arrastar a borda do cabeçalho).
 */
export function useDiskTreeColumns(headerRef: RefObject<HTMLDivElement | null>, split: boolean) {
  const mode: TreeMode = split ? "split" : "tree";
  const [byMode, setByMode] = useState<Record<TreeMode, ColumnWidths>>(() => ({
    tree: readWidths("tree"),
    split: readWidths("split"),
  }));
  const widths = byMode[mode];
  const setWidths = useCallback(
    (next: ColumnWidths) => setByMode(prev => ({ ...prev, [mode]: next })),
    [mode],
  );
  const drag = useRef<{ id: DiskTreeColumnId; startX: number; startWidth: number; base: ColumnWidths } | null>(null);

  const visible = split ? DISK_TREE_COLUMNS.slice(0, SPLIT_VISIBLE) : DISK_TREE_COLUMNS;

  /** Larguras atuais na tela, para o primeiro ajuste não fazer o layout saltar. */
  const snapshot = useCallback((): ColumnWidths => {
    const cells = headerRef.current?.children;
    const out: ColumnWidths = { ...widths };
    DISK_TREE_COLUMNS.forEach((col, i) => {
      if (out[col.id] != null) return;
      const w = (cells?.[i] as HTMLElement | undefined)?.getBoundingClientRect().width ?? 0;
      if (w > 0) out[col.id] = clampWidth(col.id, w);
    });
    return out;
  }, [headerRef, widths]);

  const commit = useCallback(
    (next: ColumnWidths) => {
      setWidths(next);
      saveWidths(mode, next);
    },
    [mode, setWidths],
  );

  const custom = Object.keys(widths).length > 0;
  const style: CSSProperties | undefined = custom
    ? ({
        "--tree-cols": visible.map(c => `${widths[c.id] ?? c.fallback}px`).join(" "),
      } as CSSProperties)
    : undefined;

  const resizerProps = (id: DiskTreeColumnId, label: string) => ({
    className: "tree-col-resizer",
    role: "separator" as const,
    "aria-orientation": "vertical" as const,
    "aria-label": `Redimensionar coluna ${label} (Duplo clique restaura)`,
    "aria-valuenow": widths[id],
    tabIndex: 0,
    title: "Arraste para ajustar a largura · Duplo clique restaura",
    onClick: (e: React.MouseEvent) => e.stopPropagation(),
    onPointerDown: (e: React.PointerEvent<HTMLDivElement>) => {
      e.preventDefault();
      e.stopPropagation();
      e.currentTarget.setPointerCapture(e.pointerId);
      const base = snapshot();
      const col = DISK_TREE_COLUMNS.find(c => c.id === id);
      drag.current = { id, startX: e.clientX, startWidth: base[id] ?? col?.fallback ?? 100, base };
    },
    onPointerMove: (e: React.PointerEvent<HTMLDivElement>) => {
      const d = drag.current;
      if (!d || d.id !== id) return;
      setWidths({ ...d.base, [id]: clampWidth(id, d.startWidth + e.clientX - d.startX) });
    },
    onPointerUp: (e: React.PointerEvent<HTMLDivElement>) => {
      const d = drag.current;
      if (!d || d.id !== id) return;
      drag.current = null;
      e.currentTarget.releasePointerCapture(e.pointerId);
      commit({ ...d.base, [id]: clampWidth(id, d.startWidth + e.clientX - d.startX) });
    },
    onPointerCancel: () => {
      drag.current = null;
      setWidths(readWidths(mode));
    },
    onDoubleClick: (e: React.MouseEvent) => {
      e.stopPropagation();
      const next = { ...widths };
      delete next[id];
      commit(next);
    },
    onKeyDown: (e: React.KeyboardEvent) => {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      const base = snapshot();
      const current = base[id] ?? DISK_TREE_COLUMNS.find(c => c.id === id)?.fallback ?? 100;
      commit({ ...base, [id]: clampWidth(id, current + (e.key === "ArrowRight" ? KEY_STEP : -KEY_STEP)) });
    },
  });

  return { custom, style, resizerProps };
}
