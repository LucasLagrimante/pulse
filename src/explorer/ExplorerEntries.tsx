import { ArrowUpDown, Folder } from "lucide-react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";

import { StatePanel } from "../ui/StatePanel";
import { EntryGlyph } from "./icons";
import { entryTypeLabel, formatExplorerDate, formatExplorerSize } from "./model";
import type { ExplorerEntry, ExplorerTab, SortColumn, SortDirection, ViewMode } from "./types";

type Props = {
  activeTab: ExplorerTab;
  visibleEntries: ExplorerEntry[];
  viewMode: ViewMode;
  sortCol: SortColumn;
  sortDir: SortDirection;
  filterQuery: string;
  defaultPath: string | null;
  onSelectEntry: (path: string) => void;
  onOpenEntry: (entry: ExplorerEntry) => void;
  onSortClick: (column: SortColumn) => void;
  onContextMenu: (event: ReactMouseEvent, entry: ExplorerEntry) => void;
  onEntryKeyDown: (event: ReactKeyboardEvent, entry: ExplorerEntry) => void;
  onReload: () => void;
  onNavigate: (path: string) => void;
};

export function ExplorerEntries(props: Props) {
  const {
    activeTab,
    visibleEntries,
    viewMode,
    sortCol,
    sortDir,
    filterQuery,
    defaultPath,
    onSelectEntry,
    onOpenEntry,
    onSortClick,
    onContextMenu,
    onEntryKeyDown,
    onReload,
    onNavigate,
  } = props;

  return (
          <div className="fe-entries-scroll">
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
                  {visibleEntries.map(entry => {
                    const selected = activeTab.selectedPath === entry.path;
                    return (
                      <tr
                        key={entry.path}
                        tabIndex={0}
                        aria-selected={selected}
                        className={`fe-row${selected ? " is-selected" : ""}${entry.isHidden ? " is-hidden-entry" : ""}`}
                        onClick={() =>
                          onSelectEntry(entry.path)
                        }
                        onDoubleClick={() => void onOpenEntry(entry)}
                        onContextMenu={e => onContextMenu(e, entry)}
                        onKeyDown={e => onEntryKeyDown(e, entry)}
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
                  })}
                </tbody>
              </table>
            ) : (
              <div className="fe-grid" role="list">
                {visibleEntries.map(entry => {
                  const selected = activeTab.selectedPath === entry.path;
                  return (
                    <button
                      key={entry.path}
                      type="button"
                      role="listitem"
                      aria-pressed={selected}
                      className={`fe-card${selected ? " is-selected" : ""}${entry.isHidden ? " is-hidden-entry" : ""}`}
                      onClick={() =>
                        onSelectEntry(entry.path)
                      }
                      onDoubleClick={() => void onOpenEntry(entry)}
                      onContextMenu={e => onContextMenu(e, entry)}
                      onKeyDown={e => onEntryKeyDown(e, entry)}
                    >
                      <EntryGlyph entry={entry} size={28} />
                      <span className="fe-card-name" title={entry.name}>
                        {entry.name}
                      </span>
                      <span className="fe-card-meta">
                        {entry.isDir ? "Pasta" : formatExplorerSize(entry.sizeBytes)}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
  );
}
