import { ArrowUpDown, ChevronDown, ChevronRight, Folder } from "lucide-react";
import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import type {
  DragEvent as ReactDragEvent,
  KeyboardEvent as ReactKeyboardEvent,
  MouseEvent as ReactMouseEvent,
} from "react";

import { StatePanel } from "../ui/StatePanel";
import { EntryThumbnail } from "./EntryThumbnail";
import { groupEntries } from "./grouping";
import { EntryGlyph } from "./icons";
import { canDragEntryOut, entryTypeLabel, formatExplorerDate, formatExplorerSize } from "./model";
import type {
  ExplorerEntry,
  ExplorerTab,
  GroupBy,
  IconSize,
  SortColumn,
  SortDirection,
  ViewMode,
} from "./types";

/** Roda acumulada que vale um degrau (um clique do mouse passa disso). */
const WHEEL_STEP = 40;

type Props = {
  activeTab: ExplorerTab;
  visibleEntries: ExplorerEntry[];
  viewMode: ViewMode;
  iconSize?: IconSize;
  groupBy?: GroupBy;
  onZoom?: (step: 1 | -1) => void;
  sortCol: SortColumn;
  sortDir: SortDirection;
  filterQuery: string;
  defaultPath: string | null;
  onSelectEntry: (path: string) => void;
  onOpenEntry: (entry: ExplorerEntry) => void;
  onSortClick: (column: SortColumn) => void;
  onContextMenu: (event: ReactMouseEvent, entry: ExplorerEntry) => void;
  onEntryKeyDown: (event: ReactKeyboardEvent, entry: ExplorerEntry) => void;
  onStartDrag?: (entry: ExplorerEntry) => void;
  onReload: () => void;
  onNavigate: (path: string) => void;
};

export function ExplorerEntries(props: Props) {
  const {
    activeTab,
    visibleEntries,
    viewMode,
    iconSize = "medium",
    groupBy = "none",
    onZoom,
    sortCol,
    sortDir,
    filterQuery,
    defaultPath,
    onSelectEntry,
    onOpenEntry,
    onSortClick,
    onContextMenu,
    onEntryKeyDown,
    onStartDrag,
    onReload,
    onNavigate,
  } = props;

  const handleDragStart = (event: ReactDragEvent, entry: ExplorerEntry) => {
    if (!canDragEntryOut(entry)) {
      event.preventDefault();
      return;
    }
    // Cancela o drag HTML5 padrão do WebView para delegar ao drag nativo do SO
    // (OLE CF_HDROP no Windows / text/uri-list GTK no Linux).
    event.preventDefault();
    onStartDrag?.(entry);
  };

  const scrollRef = useRef<HTMLDivElement | null>(null);

  // Ctrl + roda muda o tamanho. O `onWheel` do React é passivo e não permite
  // impedir o zoom da página, por isso o listener é nativo.
  useEffect(() => {
    const node = scrollRef.current;
    if (!node || !onZoom) return;
    let travelled = 0;
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey) return;
      event.preventDefault();
      travelled += event.deltaMode === 0 ? event.deltaY : event.deltaY * WHEEL_STEP;
      if (Math.abs(travelled) < WHEEL_STEP) return;
      // Roda para cima (delta negativo) aumenta, como no Explorador do Windows.
      onZoom(travelled < 0 ? 1 : -1);
      travelled = 0;
    };
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  }, [onZoom]);

  const groups = useMemo(
    () => (groupBy === "none" ? null : groupEntries(visibleEntries, groupBy, sortCol, sortDir)),
    [visibleEntries, groupBy, sortCol, sortDir],
  );

  // Grupos recolhidos valem só para a pasta e o critério atuais.
  const collapseScope = `${activeTab.id}|${activeTab.currentPath}|${groupBy}`;
  const [collapsed, setCollapsed] = useState<{ scope: string; keys: string[] }>({
    scope: collapseScope,
    keys: [],
  });
  const collapsedKeys = collapsed.scope === collapseScope ? collapsed.keys : [];
  const toggleGroup = (key: string) =>
    setCollapsed({
      scope: collapseScope,
      keys: collapsedKeys.includes(key)
        ? collapsedKeys.filter(item => item !== key)
        : [...collapsedKeys, key],
    });

  const renderGroupHeader = (key: string, label: string, count: number) => {
    const open = !collapsedKeys.includes(key);
    const Chevron = open ? ChevronDown : ChevronRight;
    return (
      <button
        type="button"
        className="fe-group-header"
        aria-expanded={open}
        onClick={() => toggleGroup(key)}
      >
        <Chevron size={13} aria-hidden="true" />
        <span>{label}</span>
        <span className="fe-group-count">{count}</span>
      </button>
    );
  };

  const renderRow = (entry: ExplorerEntry) => {
    const selected = activeTab.selectedPath === entry.path;
    const draggable = canDragEntryOut(entry);
    return (
      <tr
        key={entry.path}
        tabIndex={0}
        draggable={draggable}
        aria-selected={selected}
        className={`fe-row${selected ? " is-selected" : ""}${entry.isHidden ? " is-hidden-entry" : ""}`}
        onClick={() =>
          onSelectEntry(entry.path)
        }
        onDoubleClick={() => void onOpenEntry(entry)}
        onContextMenu={e => onContextMenu(e, entry)}
        onKeyDown={e => onEntryKeyDown(e, entry)}
        onDragStart={e => handleDragStart(e, entry)}
      >
        <td>
          <div className="fe-cell-name">
            <EntryGlyph entry={entry} />
            <div>
              <span className="fe-entry-name">{entry.name}</span>
              {activeTab.searchResults !== null && (
                <span className="fe-entry-subpath">{entry.path}</span>
              )}
            </div>
            {entry.isSymlink && <span className="fe-badge">Link</span>}
            {entry.isHidden && <span className="fe-badge">Oculto</span>}
          </div>
        </td>
        <td className="fe-cell-mono">{formatExplorerDate(entry.modifiedUnixMs)}</td>
        <td className="fe-cell-mono">{entryTypeLabel(entry)}</td>
        <td className="fe-cell-mono fe-cell-right">
          {entry.isDir ? "—" : formatExplorerSize(entry.sizeBytes)}
        </td>
      </tr>
    );
  };

  const renderCard = (entry: ExplorerEntry) => {
    const selected = activeTab.selectedPath === entry.path;
    const draggable = canDragEntryOut(entry);
    return (
      <button
        key={entry.path}
        type="button"
        role="listitem"
        draggable={draggable}
        aria-pressed={selected}
        className={`fe-card${selected ? " is-selected" : ""}${entry.isHidden ? " is-hidden-entry" : ""}`}
        onClick={() =>
          onSelectEntry(entry.path)
        }
        onDoubleClick={() => void onOpenEntry(entry)}
        onContextMenu={e => onContextMenu(e, entry)}
        onKeyDown={e => onEntryKeyDown(e, entry)}
        onDragStart={e => handleDragStart(e, entry)}
      >
        <EntryThumbnail entry={entry} size={iconSize} />
        <span className="fe-card-name" title={entry.name}>
          {entry.name}
        </span>
        <span className="fe-card-meta">
          {entry.isDir ? "Pasta" : formatExplorerSize(entry.sizeBytes)}
        </span>
      </button>
    );
  };

  return (
          <div className="fe-entries-scroll" ref={scrollRef}>
            {activeTab.loading ? (
              <StatePanel kind="loading" className="fe-empty-state" title="Lendo diretório…" />
            ) : activeTab.error ? (
              <StatePanel
                kind="error"
                className="fe-empty-state"
                title="Não foi possível ler a pasta"
                description={activeTab.error}
                actions={
                  <div className="fe-action-buttons">
                    <button type="button" className="fe-pill-btn" onClick={onReload}>
                      Tentar novamente
                    </button>
                    {defaultPath && (
                      <button
                        type="button"
                        className="fe-pill-btn"
                        onClick={() => onNavigate(defaultPath)}
                      >
                        Voltar para Início
                      </button>
                    )}
                  </div>
                }
              />
            ) : visibleEntries.length === 0 ? (
              <StatePanel
                kind="empty"
                className="fe-empty-state"
                icon={<Folder size={24} aria-hidden="true" />}
                title={
                  filterQuery.trim() !== "" || activeTab.searchResults !== null
                    ? "Nenhum item corresponde ao filtro informado."
                    : "Esta pasta está vazia."
                }
              />
            ) : viewMode === "list" ? (
              <table className="fe-table">
                <thead>
                  <tr>
                    <th aria-sort={sortCol === "name" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
                      <button
                        type="button"
                        className={`fe-sort-btn${sortCol === "name" ? " is-active" : ""}`}
                        onClick={() => onSortClick("name")}
                      >
                        <span>Nome</span>
                        <ArrowUpDown size={11} aria-hidden="true" />
                      </button>
                    </th>
                    <th aria-sort={sortCol === "modified" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
                      <button
                        type="button"
                        className={`fe-sort-btn${sortCol === "modified" ? " is-active" : ""}`}
                        onClick={() => onSortClick("modified")}
                      >
                        <span>Modificado</span>
                        <ArrowUpDown size={11} aria-hidden="true" />
                      </button>
                    </th>
                    <th aria-sort={sortCol === "type" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
                      <button
                        type="button"
                        className={`fe-sort-btn${sortCol === "type" ? " is-active" : ""}`}
                        onClick={() => onSortClick("type")}
                      >
                        <span>Tipo</span>
                        <ArrowUpDown size={11} aria-hidden="true" />
                      </button>
                    </th>
                    <th aria-sort={sortCol === "size" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
                      <button
                        type="button"
                        className={`fe-sort-btn is-right${sortCol === "size" ? " is-active" : ""}`}
                        onClick={() => onSortClick("size")}
                      >
                        <span>Tamanho</span>
                        <ArrowUpDown size={11} aria-hidden="true" />
                      </button>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {!groups && visibleEntries.map(renderRow)}
                  {groups?.map(group => (
                    <Fragment key={group.key}>
                      <tr className="fe-group-row">
                        <th colSpan={4} scope="colgroup">
                          {renderGroupHeader(group.key, group.label, group.entries.length)}
                        </th>
                      </tr>
                      {!collapsedKeys.includes(group.key) && group.entries.map(renderRow)}
                    </Fragment>
                  ))}
                </tbody>
              </table>
            ) : groups ? (
              groups.map(group => (
                <section key={group.key} className="fe-group">
                  {renderGroupHeader(group.key, group.label, group.entries.length)}
                  {!collapsedKeys.includes(group.key) && (
                    <div className={`fe-grid is-${iconSize}`} role="list" aria-label={group.label}>
                      {group.entries.map(renderCard)}
                    </div>
                  )}
                </section>
              ))
            ) : (
              <div className={`fe-grid is-${iconSize}`} role="list">
                {visibleEntries.map(renderCard)}
              </div>
            )}
          </div>
  );
}
