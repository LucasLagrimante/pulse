import { FolderSearch, Loader2, Search, X } from "lucide-react";
import type { KeyboardEvent as ReactKeyboardEvent, RefObject } from "react";

import { folderTitleFromPath } from "./model";
import type { ExplorerTab, SearchScope } from "./types";

type Props = {
  activeTab: ExplorerTab;
  filterQuery: string;
  searchScope: SearchScope;
  canDeepSearch: boolean;
  inputRef: RefObject<HTMLInputElement | null>;
  onFilterChange: (value: string) => void;
  onSearchKeyDown: (event: ReactKeyboardEvent<HTMLInputElement>) => void;
  onClearSearch: () => void;
  onScopeChange: (scope: SearchScope) => void;
};

/**
 * Busca em destaque, em linha própria e na largura toda: casa **parte do nome**
 * (sem caixa e sem acento) e, no escopo "Subpastas", consulta a árvore inteira
 * enquanto o usuário digita.
 */
export function ExplorerSearchBar({
  activeTab,
  filterQuery,
  searchScope,
  canDeepSearch,
  inputRef,
  onFilterChange,
  onSearchKeyDown,
  onClearSearch,
  onScopeChange,
}: Props) {
  const folder = folderTitleFromPath(activeTab.currentPath);
  const deep = searchScope === "deep" && canDeepSearch;
  const placeholder = deep
    ? `Buscar por parte do nome em "${folder}" e subpastas…  (ex.: relat, nota fiscal, ext:pdf)`
    : `Filtrar "${folder}" por parte do nome…`;
  const hasQuery = filterQuery.trim() !== "";

  let status: string | null = null;
  if (activeTab.searchLoading) {
    status = "Buscando…";
  } else if (deep && activeTab.searchResults !== null && hasQuery) {
    const total = activeTab.searchTotal;
    status = `${total} ${total === 1 ? "resultado" : "resultados"}${activeTab.searchPartial ? " · parcial" : ""}`;
  }

  return (
    <div className="fe-searchbar" role="search">
      <label className={`fe-searchbar-field${hasQuery ? " has-query" : ""}`}>
        <Search size={18} className="fe-searchbar-icon" aria-hidden="true" />
        <input
          ref={inputRef}
          type="search"
          className="fe-searchbar-input"
          aria-label="Buscar arquivos e pastas"
          placeholder={placeholder}
          value={filterQuery}
          spellCheck={false}
          autoComplete="off"
          onChange={e => onFilterChange(e.target.value)}
          onKeyDown={onSearchKeyDown}
        />
        {status && (
          <span className="fe-searchbar-status" role="status">
            {activeTab.searchLoading && <Loader2 size={13} className="fe-spin" aria-hidden="true" />}
            {status}
          </span>
        )}
        {(hasQuery || activeTab.searchResults !== null) && (
          <button
            type="button"
            className="fe-searchbar-clear"
            aria-label="Limpar busca"
            title="Limpar busca (Esc)"
            onClick={onClearSearch}
          >
            <X size={14} aria-hidden="true" />
          </button>
        )}
        {!hasQuery && (
          <kbd className="fe-searchbar-kbd" aria-hidden="true">
            Ctrl F
          </kbd>
        )}
      </label>

      <div className="fe-segmented fe-search-scope" role="group" aria-label="Onde buscar">
        <button
          type="button"
          className={`fe-scope-btn${deep ? " is-active" : ""}`}
          aria-pressed={deep}
          disabled={!canDeepSearch}
          title={canDeepSearch ? "Buscar nesta pasta e em todas as subpastas" : "Abra uma pasta para buscar nas subpastas"}
          onClick={() => onScopeChange("deep")}
        >
          <FolderSearch size={14} aria-hidden="true" />
          <span>Subpastas</span>
        </button>
        <button
          type="button"
          className={`fe-scope-btn${!deep ? " is-active" : ""}`}
          aria-pressed={!deep}
          title="Filtrar só os itens desta pasta"
          onClick={() => onScopeChange("folder")}
        >
          <span>Só esta pasta</span>
        </button>
      </div>
    </div>
  );
}
