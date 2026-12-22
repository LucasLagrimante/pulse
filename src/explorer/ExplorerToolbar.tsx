import {
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ChevronRight,
  Eye,
  EyeOff,
  FolderPlus,
  LayoutGrid,
  List,
  PanelRightClose,
  PanelRightOpen,
  Pencil,
  RefreshCw,
} from "lucide-react";
import type { KeyboardEvent as ReactKeyboardEvent, ReactNode, RefObject } from "react";

import { GROUP_OPTIONS } from "./folderViewCache";
import type { ExplorerTab, GroupBy, ViewMode } from "./types";

type ViewActionsProps = {
  activeTab: ExplorerTab;
  viewMode: ViewMode;
  groupBy: GroupBy;
  onGroupBy: (group: GroupBy) => void;
  showHidden: boolean;
  previewOpen: boolean;
  onViewMode: (mode: ViewMode) => void;
  onToggleHidden: () => void;
  onNewFolder: () => void;
  onTogglePreview: () => void;
};

export function ExplorerViewActions({
  activeTab,
  viewMode,
  groupBy,
  onGroupBy,
  showHidden,
  previewOpen,
  onViewMode,
  onToggleHidden,
  onNewFolder,
  onTogglePreview,
}: ViewActionsProps) {
  return (
    <div className="fe-toolbar-actions">
      <div className="fe-segmented" role="group" aria-label="Modo de visualização">
        <button
          type="button"
          className={`fe-seg-btn${viewMode === "list" ? " is-active" : ""}`}
          aria-label="Visualização em lista"
          aria-pressed={viewMode === "list"}
          title="Lista"
          onClick={() => onViewMode("list")}
        >
          <List size={14} aria-hidden="true" />
        </button>
        <button
          type="button"
          className={`fe-seg-btn${viewMode === "grid" ? " is-active" : ""}`}
          aria-label="Visualização em grade"
          aria-pressed={viewMode === "grid"}
          title="Ícones (Ctrl + roda do mouse muda o tamanho)"
          onClick={() => onViewMode("grid")}
        >
          <LayoutGrid size={14} aria-hidden="true" />
        </button>
      </div>

      <label className="fe-group-select">
        <span>Agrupar</span>
        <select value={groupBy} onChange={e => onGroupBy(e.target.value as GroupBy)}>
          {GROUP_OPTIONS.map(option => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      </label>

      <button
        type="button"
        className={`fe-pill-btn${showHidden ? " is-active" : ""}`}
        aria-pressed={showHidden}
        onClick={onToggleHidden}
      >
        {showHidden ? <Eye size={13} aria-hidden="true" /> : <EyeOff size={13} aria-hidden="true" />}
        <span>Ocultos</span>
      </button>

      <button
        type="button"
        className="fe-pill-btn"
        disabled={!activeTab.currentPath || activeTab.loading || activeTab.listing?.isVirtual === true}
        onClick={onNewFolder}
      >
        <FolderPlus size={13} aria-hidden="true" />
        <span>Nova pasta</span>
      </button>

      <button
        type="button"
        className={`fe-icon-btn${previewOpen ? " is-active" : ""}`}
        aria-label={previewOpen ? "Ocultar pré-visualização" : "Mostrar pré-visualização"}
        aria-pressed={previewOpen}
        title="Painel de pré-visualização"
        onClick={onTogglePreview}
      >
        {previewOpen ? (
          <PanelRightClose size={15} aria-hidden="true" />
        ) : (
          <PanelRightOpen size={15} aria-hidden="true" />
        )}
      </button>
    </div>
  );
}

type Props = {
  activeTab: ExplorerTab;
  editingPath: boolean;
  pathDraft: string;
  pathInputRef: RefObject<HTMLInputElement | null>;
  searchSlot?: ReactNode;
  onBack: () => void;
  onForward: () => void;
  onUp: () => void;
  onReload: () => void;
  onBeginPathEdit: () => void;
  onPathDraftChange: (value: string) => void;
  onPathKeyDown: (event: ReactKeyboardEvent<HTMLInputElement>) => void;
  onCancelPathEdit: () => void;
  onNavigate: (path: string) => void;
};

export function ExplorerToolbar(props: Props) {
  const {
    activeTab,
    editingPath,
    pathDraft,
    pathInputRef,
    searchSlot,
    onBack,
    onForward,
    onUp,
    onReload,
    onBeginPathEdit,
    onPathDraftChange,
    onPathKeyDown,
    onCancelPathEdit,
    onNavigate,
  } = props;

  return (
      <header className="fe-toolbar">
        <div className="fe-nav-buttons">
          <button
            type="button"
            className="fe-icon-btn"
            aria-label="Voltar"
            title="Voltar"
            disabled={activeTab.historyIndex <= 0}
            onClick={onBack}
          >
            <ArrowLeft size={15} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="fe-icon-btn"
            aria-label="Avançar"
            title="Avançar"
            disabled={activeTab.historyIndex >= activeTab.history.length - 1}
            onClick={onForward}
          >
            <ArrowRight size={15} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="fe-icon-btn"
            aria-label="Pasta acima"
            title="Pasta acima"
            disabled={!activeTab.listing?.parentPath}
            onClick={onUp}
          >
            <ArrowUp size={15} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="fe-icon-btn"
            aria-label="Recarregar"
            title="Recarregar pasta"
            disabled={!activeTab.currentPath || activeTab.loading}
            onClick={onReload}
          >
            <RefreshCw size={14} aria-hidden="true" />
          </button>
        </div>

        {/* Breadcrumbs clicáveis / Campo de caminho editável */}
        <div
          className="fe-path-bar"
          onClick={() => {
            if (!editingPath) onBeginPathEdit();
          }}
        >
          {editingPath ? (
            <input
              ref={pathInputRef}
              type="text"
              className="fe-path-input"
              aria-label="Caminho da pasta"
              value={pathDraft}
              onChange={e => onPathDraftChange(e.target.value)}
              onKeyDown={onPathKeyDown}
              onBlur={onCancelPathEdit}
            />
          ) : (
            <>
              <nav className="fe-breadcrumbs" aria-label="Caminho atual">
                {(activeTab.listing?.breadcrumbs ?? []).map((crumb, idx, arr) => {
                  const isLast = idx === arr.length - 1;
                  return (
                    <span key={crumb.path} className="fe-crumb-wrap">
                      {idx > 0 && <ChevronRight size={13} className="fe-crumb-sep" aria-hidden="true" />}
                      <button
                        type="button"
                        className={`fe-crumb-btn${isLast ? " is-last" : ""}`}
                        onClick={e => {
                          e.stopPropagation();
                          onNavigate(crumb.path);
                        }}
                      >
                        {crumb.name}
                      </button>
                    </span>
                  );
                })}
              </nav>
              <span className="fe-path-spacer" aria-hidden="true" />
              <button
                type="button"
                className="fe-path-edit-btn"
                aria-label="Editar caminho"
                title="Digitar caminho diretamente"
                onClick={e => {
                  e.stopPropagation();
                  onBeginPathEdit();
                }}
              >
                <Pencil size={12} aria-hidden="true" />
              </button>
            </>
          )}
        </div>

        {searchSlot}
      </header>
  );
}
