import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";

import "./FileExplorer.css";
import { ExplorerActionBar } from "./explorer/ExplorerActionBar";
import { ExplorerBanners } from "./explorer/ExplorerBanners";
import { ExplorerContextMenu } from "./explorer/ExplorerContextMenu";
import { ExplorerDialogs } from "./explorer/ExplorerDialogs";
import { ExplorerEntries } from "./explorer/ExplorerEntries";
import { ExplorerPreview } from "./explorer/ExplorerPreview";
import { ExplorerSidebar } from "./explorer/ExplorerSidebar";
import { ExplorerTabs } from "./explorer/ExplorerTabs";
import { ExplorerToolbar } from "./explorer/ExplorerToolbar";
import { formatErrorMessage, isPathPinned, pathsEqual } from "./explorer/model";
import type { ContextMenuState, ExplorerEntry, QuickAccessData, StatusBanner } from "./explorer/types";
import { usePlatformCopy } from "./platform";
import { useExplorerActions } from "./explorer/useExplorerActions";
import { useExplorerDialogs } from "./explorer/useExplorerDialogs";
import { useExplorerTabs } from "./explorer/useExplorerTabs";
import { useFilePreview } from "./explorer/useFilePreview";

// Superfície pública preservada: tipos e formatadores seguem exportados por `./FileExplorer`.
export * from "./explorer/model";
export * from "./explorer/types";

export function FileExplorer() {
  const pc = usePlatformCopy();
  const pathInputRef = useRef<HTMLInputElement | null>(null);

  const [quickAccess, setQuickAccess] = useState<QuickAccessData | null>(null);
  const [editingPath, setEditingPath] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [previewOpen, setPreviewOpen] = useState(true);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [banner, setBanner] = useState<StatusBanner | null>(null);

  const resetTransient = useCallback(() => {
    setEditingPath(false);
    setContextMenu(null);
  }, []);

  const {
    tabs,
    activeTab,
    activeTabId,
    setActiveTabId,
    updateTab,
    loadDirectoryIntoTab,
    navigateTo,
    handleBack,
    handleForward,
    handleUp,
    handleReload,
    handleToggleHidden,
    handleNewTab,
    handleCloseTab,
    handleDeepSearch,
    handleClearSearch,
    handleFilterChange,
    handleSelectEntry,
    handleSortClick,
    visibleEntries,
    viewMode,
    setViewMode,
    showHidden,
    sortCol,
    sortDir,
    filterQuery,
  } = useExplorerTabs({
    onBanner: setBanner,
    defaultPath: quickAccess?.defaultPath ?? "",
    onResetTransient: resetTransient,
  });

  const reload = useCallback(
    (options: { selectPath: string | null }) =>
      loadDirectoryIntoTab(activeTab.id, activeTab.currentPath, {
        pushHistory: false,
        selectPath: options.selectPath,
      }),
    [activeTab.id, activeTab.currentPath, loadDirectoryIntoTab],
  );

  const { handleOpenEntry, handleOpenInTerminal, handleCopyPath, handleTogglePin } =
    useExplorerActions({ navigateTo, onBanner: setBanner, onPinsUpdated: setQuickAccess });

  const dialogs = useExplorerDialogs({
    currentPath: activeTab.currentPath,
    reload,
    onBanner: setBanner,
  });

  const selectedEntry = useMemo(() => {
    if (!activeTab?.selectedPath) return null;
    const pool = activeTab.searchResults ?? activeTab.listing?.entries ?? [];
    return pool.find(e => e.path === activeTab.selectedPath) ?? null;
  }, [activeTab]);

  const { preview, previewLoading, previewError } = useFilePreview(selectedEntry, previewOpen);

  // Carregamento inicial de Acesso Rápido + primeira pasta
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      let initialPath = "";
      try {
        const data = await invoke<QuickAccessData>("explorer_get_quick_access");
        if (cancelled) return;
        setQuickAccess(data);
        initialPath = data.defaultPath ?? "";
      } catch (err) {
        if (!cancelled) {
          setBanner({
            tone: "error",
            text: formatErrorMessage(err, "Não foi possível consultar unidades e pastas rápidas."),
          });
        }
      }
      if (!cancelled) {
        await loadDirectoryIntoTab("tab-1", initialPath, { pushHistory: true });
      }
    })();
    return () => {
      cancelled = true;
    };
    // Executado apenas na montagem inicial
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Foca e seleciona input de caminho ao entrar em modo de edição
  useEffect(() => {
    if (editingPath) {
      pathInputRef.current?.focus();
      pathInputRef.current?.select();
    }
  }, [editingPath]);

  // Fecha menu de contexto ao clicar fora ou pressionar Escape
  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [contextMenu]);

  const beginPathEdit = () => {
    setPathDraft(activeTab.currentPath);
    setEditingPath(true);
  };

  const commitPathEdit = () => {
    const next = pathDraft.trim();
    setEditingPath(false);
    if (next && !pathsEqual(next, activeTab.currentPath)) {
      navigateTo(next);
    }
  };

  const handlePathKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      e.preventDefault();
      commitPathEdit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      setEditingPath(false);
    }
  };

  const handleSearchKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" && filterQuery.trim() !== "") {
      e.preventDefault();
      void handleDeepSearch();
    } else if (e.key === "Escape") {
      handleClearSearch();
    }
  };

  const handleEntryContextMenu = (e: ReactMouseEvent, entry: ExplorerEntry) => {
    e.preventDefault();
    e.stopPropagation();
    updateTab(activeTab.id, prev => ({ ...prev, selectedPath: entry.path }));
    const maxX = typeof window !== "undefined" ? Math.max(12, window.innerWidth - 230) : e.clientX;
    const maxY = typeof window !== "undefined" ? Math.max(12, window.innerHeight - 260) : e.clientY;
    setContextMenu({
      x: Math.min(e.clientX, maxX),
      y: Math.min(e.clientY, maxY),
      entry,
    });
  };

  const handleEntryKeyDown = (e: ReactKeyboardEvent, entry: ExplorerEntry) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void handleOpenEntry(entry);
    } else if (e.key === "F2") {
      e.preventDefault();
      dialogs.openRename(entry);
    } else if (e.key === "Delete") {
      e.preventDefault();
      dialogs.openTrash(entry);
    }
  };

  const currentFolderPinned = useMemo(
    () => (quickAccess ? isPathPinned(quickAccess.pins, activeTab.currentPath) : false),
    [quickAccess, activeTab.currentPath],
  );

  const selectedEntryPinned = useMemo(
    () =>
      quickAccess && selectedEntry?.isDir
        ? isPathPinned(quickAccess.pins, selectedEntry.path)
        : false,
    [quickAccess, selectedEntry],
  );

  return (
    <section className="fe-root" aria-label={pc.fileManagerTitle}>
      <ExplorerTabs
        tabs={tabs}
        activeTabId={activeTabId}
        onSelect={tabId => {
          setActiveTabId(tabId);
          resetTransient();
        }}
        onClose={handleCloseTab}
        onNew={handleNewTab}
      />

      <ExplorerToolbar
        activeTab={activeTab}
        viewMode={viewMode}
        showHidden={showHidden}
        previewOpen={previewOpen}
        editingPath={editingPath}
        pathDraft={pathDraft}
        filterQuery={filterQuery}
        pathInputRef={pathInputRef}
        onBack={handleBack}
        onForward={handleForward}
        onUp={handleUp}
        onReload={handleReload}
        onBeginPathEdit={beginPathEdit}
        onPathDraftChange={setPathDraft}
        onPathKeyDown={handlePathKeyDown}
        onCancelPathEdit={() => setEditingPath(false)}
        onNavigate={navigateTo}
        onFilterChange={handleFilterChange}
        onSearchKeyDown={handleSearchKeyDown}
        onClearSearch={handleClearSearch}
        onDeepSearch={() => void handleDeepSearch()}
        onViewMode={setViewMode}
        onToggleHidden={handleToggleHidden}
        onNewFolder={dialogs.openCreateFolder}
        onTogglePreview={() => setPreviewOpen(prev => !prev)}
      />

      <div className="fe-body">
        <ExplorerSidebar
          quickAccess={quickAccess}
          currentPath={activeTab.currentPath}
          onNavigate={navigateTo}
          onTogglePin={path => void handleTogglePin(path)}
        />

        <main className="fe-main">
          <ExplorerActionBar
            activeTab={activeTab}
            selectedEntry={selectedEntry}
            selectedEntryPinned={selectedEntryPinned}
            currentFolderPinned={currentFolderPinned}
            onOpenEntry={entry => void handleOpenEntry(entry)}
            onOpenInTerminal={path => void handleOpenInTerminal(path)}
            onCopyPath={path => void handleCopyPath(path)}
            onTogglePin={path => void handleTogglePin(path)}
            onRename={dialogs.openRename}
            onTrash={dialogs.openTrash}
          />

          <ExplorerBanners
            activeTab={activeTab}
            banner={banner}
            onClearSearch={handleClearSearch}
            onDismissBanner={() => setBanner(null)}
          />

          <ExplorerEntries
            activeTab={activeTab}
            visibleEntries={visibleEntries}
            viewMode={viewMode}
            sortCol={sortCol}
            sortDir={sortDir}
            filterQuery={filterQuery}
            defaultPath={quickAccess?.defaultPath ?? null}
            onSelectEntry={handleSelectEntry}
            onOpenEntry={entry => void handleOpenEntry(entry)}
            onSortClick={handleSortClick}
            onContextMenu={handleEntryContextMenu}
            onEntryKeyDown={handleEntryKeyDown}
            onReload={handleReload}
            onNavigate={navigateTo}
          />

          <footer className="fe-statusbar">
            <span>{visibleEntries.length} item(ns) exibido(s)</span>
            <span>{activeTab.currentPath || "—"}</span>
          </footer>
        </main>

        <ExplorerPreview
          previewOpen={previewOpen}
          selectedEntry={selectedEntry}
          previewLoading={previewLoading}
          previewError={previewError}
          preview={preview}
          onClose={() => setPreviewOpen(false)}
        />
      </div>

      {contextMenu && (
        <ExplorerContextMenu
          contextMenu={contextMenu}
          quickAccess={quickAccess}
          onOpenEntry={(entry, forceSystemOpen) => void handleOpenEntry(entry, forceSystemOpen)}
          onOpenInTerminal={path => void handleOpenInTerminal(path)}
          onCopyPath={path => void handleCopyPath(path)}
          onTogglePin={path => void handleTogglePin(path)}
          onRename={dialogs.openRename}
          onTrash={dialogs.openTrash}
          onClose={() => setContextMenu(null)}
        />
      )}

      {dialogs.dialog && (
        <ExplorerDialogs
          dialog={dialogs.dialog}
          dialogBusy={dialogs.dialogBusy}
          dialogError={dialogs.dialogError}
          currentPath={activeTab.currentPath}
          modalInputRef={dialogs.modalInputRef}
          onChangeName={dialogs.changeName}
          onClose={dialogs.closeDialog}
          onSubmit={() => void dialogs.submitDialog()}
        />
      )}
    </section>
  );
}
