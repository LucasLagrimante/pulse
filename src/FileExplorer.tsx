import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";

import "./FileExplorer.css";
import { ExplorerActionBar } from "./explorer/ExplorerActionBar";
import { ExplorerBanners } from "./explorer/ExplorerBanners";
import { ExplorerContextMenu } from "./explorer/ExplorerContextMenu";
import { ExplorerDialogs } from "./explorer/ExplorerDialogs";
import { ExplorerEntries } from "./explorer/ExplorerEntries";
import { ExplorerNetworkLogin } from "./explorer/ExplorerNetworkLogin";
import type { NetworkLoginInput } from "./explorer/ExplorerNetworkLogin";
import { ExplorerPreview } from "./explorer/ExplorerPreview";
import { ExplorerSearchBar } from "./explorer/ExplorerSearchBar";
import { ExplorerSidebar } from "./explorer/ExplorerSidebar";
import { ExplorerTabs } from "./explorer/ExplorerTabs";
import { ExplorerToolbar, ExplorerViewActions } from "./explorer/ExplorerToolbar";
import { quantia } from "./appShared";
import { formatErrorMessage, isNetworkPath, isPathPinned, pathsEqual } from "./explorer/model";
import type {
  ContextMenuState,
  ExplorerEntry,
  NetworkAuthRequest,
  NetworkLoginOutcome,
  NetworkOverview,
  QuickAccessData,
  StatusBanner,
} from "./explorer/types";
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
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const draggingEntryRef = useRef<ExplorerEntry | null>(null);

  const [quickAccess, setQuickAccess] = useState<QuickAccessData | null>(null);
  const [editingPath, setEditingPath] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [previewOpen, setPreviewOpen] = useState(true);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [banner, setBanner] = useState<StatusBanner | null>(null);
  const [network, setNetwork] = useState<NetworkOverview | null>(null);
  const [networkLoading, setNetworkLoading] = useState(false);
  const [authRequest, setAuthRequest] = useState<NetworkAuthRequest | null>(null);
  const [authBusy, setAuthBusy] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);

  const handleAuthRequired = useCallback((request: NetworkAuthRequest) => {
    setAuthError(null);
    setAuthRequest(request);
  }, []);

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
    handleScopeChange,
    searchScope,
    canDeepSearch,
    handleSelectEntry,
    handleSortClick,
    visibleEntries,
    viewMode,
    setViewMode,
    setViewLevel,
    zoomView,
    iconSize,
    groupBy,
    setGroupBy,
    showHidden,
    sortCol,
    sortDir,
    filterQuery,
  } = useExplorerTabs({
    onBanner: setBanner,
    defaultPath: quickAccess?.defaultPath ?? "",
    onResetTransient: resetTransient,
    onAuthRequired: handleAuthRequired,
  });

  const reload = useCallback(
    (options: { selectPath: string | null }) =>
      loadDirectoryIntoTab(activeTab.id, activeTab.currentPath, {
        pushHistory: false,
        selectPath: options.selectPath,
      }),
    [activeTab.id, activeTab.currentPath, loadDirectoryIntoTab],
  );

  const {
    handleOpenEntry,
    handleOpenInTerminal,
    handleCopyPath,
    handleTogglePin,
    handleReorderPins,
    handlePinAt,
    handleStartDrag,
  } = useExplorerActions({ navigateTo, onBanner: setBanner, onPinsUpdated: setQuickAccess });

  const startEntryDrag = useCallback(
    (entry: ExplorerEntry) => {
      draggingEntryRef.current = entry;
      void handleStartDrag(entry).finally(() => {
        if (draggingEntryRef.current?.path === entry.path) {
          draggingEntryRef.current = null;
        }
      });
    },
    [handleStartDrag],
  );

  const getDraggingFolderPath = useCallback(() => {
    const entry = draggingEntryRef.current;
    return entry && entry.isDir ? entry.path : null;
  }, []);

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

  // Locais de rede: descoberta própria (mDNS/SMB pode levar ~2s), sem atrasar a primeira pasta.
  const loadNetwork = useCallback(async (refresh: boolean) => {
    setNetworkLoading(true);
    try {
      const data = await invoke<NetworkOverview>("explorer_get_network", { refresh });
      setNetwork(data ?? null);
    } catch (err) {
      setNetwork({
        discoveryAvailable: false,
        unavailableReason: formatErrorMessage(err, "Não foi possível consultar a rede."),
        locations: [],
      });
    } finally {
      setNetworkLoading(false);
    }
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => void loadNetwork(false), 400);
    return () => window.clearTimeout(timer);
  }, [loadNetwork]);

  // Ctrl+F (ou "/" fora de campos de texto) leva direto à busca.
  useEffect(() => {
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const typing =
        !!target &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);
      const ctrlF = (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f";
      if (ctrlF || (e.key === "/" && !typing)) {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Ctrl + "+" / "−" / "0": mesmo zoom da roda do mouse, pelo teclado.
  // Layout effect pelo mesmo motivo do histórico: zoomView/setViewLevel fecham sobre a pasta
  // ativa, e o efeito passivo deixa a tecla cair no handler do render anterior.
  useLayoutEffect(() => {
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      if (e.key === "+" || e.key === "=") zoomView(1);
      else if (e.key === "-") zoomView(-1);
      else if (e.key === "0") setViewLevel("list");
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [zoomView, setViewLevel]);

  // Botões laterais do mouse (Mouse 4 = Voltar, Mouse 5 = Avançar) e atalhos nativos de histórico.
  // Layout effect de propósito: os handlers fecham sobre o histórico da aba, e um efeito passivo
  // deixa uma janela entre a pintura da pasta nova e o re-registro em que o Voltar/Avançar cai
  // no handler antigo (histórico ainda sem a entrada nova) e é engolido.
  useLayoutEffect(() => {
    const modalOpen = authRequest !== null || dialogs.dialog !== null;

    const onMouseDown = (e: globalThis.MouseEvent) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    };

    const onMouseUp = (e: globalThis.MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      if (modalOpen) return;
      if (e.button === 3) {
        handleBack();
      } else {
        handleForward();
      }
    };

    const onAuxClick = (e: globalThis.MouseEvent) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    };

    const onHistoryKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "BrowserBack" || e.key === "BrowserForward") {
        e.preventDefault();
        if (modalOpen) return;
        if (e.key === "BrowserBack") handleBack();
        else handleForward();
        return;
      }

      if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      const target = e.target as HTMLElement | null;
      const typing =
        !!target &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);
      if (typing) return;

      e.preventDefault();
      if (modalOpen) return;
      if (e.key === "ArrowLeft") handleBack();
      else handleForward();
    };

    window.addEventListener("mousedown", onMouseDown, { capture: true });
    window.addEventListener("mouseup", onMouseUp, { capture: true });
    window.addEventListener("auxclick", onAuxClick, { capture: true });
    window.addEventListener("keydown", onHistoryKeyDown);
    return () => {
      window.removeEventListener("mousedown", onMouseDown, { capture: true });
      window.removeEventListener("mouseup", onMouseUp, { capture: true });
      window.removeEventListener("auxclick", onAuxClick, { capture: true });
      window.removeEventListener("keydown", onHistoryKeyDown);
    };
  }, [authRequest, dialogs.dialog, handleBack, handleForward]);

  // Foca e seleciona input de caminho ao entrar em modo de edição
  useEffect(() => {
    if (editingPath) {
      pathInputRef.current?.focus();
      pathInputRef.current?.select();
    }
  }, [editingPath]);

  // Fecha menu de contexto ao clicar fora ou pressionar Escape
  // Também em layout effect: o listener só existe enquanto o menu está aberto, então tem de
  // estar de pé antes de o menu aparecer na tela.
  useLayoutEffect(() => {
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

  const submitNetworkLogin = async (input: NetworkLoginInput) => {
    if (!authRequest || authBusy) return;
    setAuthBusy(true);
    setAuthError(null);
    try {
      const outcome = await invoke<NetworkLoginOutcome>("explorer_network_login", {
        path: authRequest.path,
        username: input.username,
        domain: input.domain,
        password: input.password,
        remember: input.remember,
      });
      setAuthRequest(null);
      setBanner({
        tone: "info",
        text:
          outcome.note ??
          (outcome.remembered
            ? "Conectado. A senha ficou guardada no cofre de senhas do sistema."
            : "Conectado. A senha vale até fechar o Pulse."),
      });
      navigateTo(outcome.path || authRequest.path);
      void loadNetwork(false);
    } catch (err) {
      setAuthError(formatErrorMessage(err, "Não foi possível entrar no compartilhamento."));
    } finally {
      setAuthBusy(false);
    }
  };

  const handleForgetPassword = async (path: string) => {
    try {
      const removed = await invoke<boolean>("explorer_network_forget", { path });
      setBanner({
        tone: "info",
        text: removed
          ? "Senha esquecida. Um compartilhamento já aberto continua acessível até você sair da sessão."
          : "Não havia senha salva para este local.",
      });
    } catch (err) {
      setBanner({
        tone: "error",
        text: formatErrorMessage(err, "Não foi possível esquecer a senha."),
      });
    }
  };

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
      if (searchScope === "deep" && canDeepSearch) void handleDeepSearch();
    } else if (e.key === "Escape") {
      e.preventDefault();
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
      <div className="fe-header-top">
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

        <ExplorerViewActions
          activeTab={activeTab}
          viewMode={viewMode}
          groupBy={groupBy}
          onGroupBy={setGroupBy}
          showHidden={showHidden}
          previewOpen={previewOpen}
          onViewMode={setViewMode}
          onToggleHidden={handleToggleHidden}
          onNewFolder={dialogs.openCreateFolder}
          onTogglePreview={() => setPreviewOpen(prev => !prev)}
        />
      </div>

      <ExplorerToolbar
        activeTab={activeTab}
        editingPath={editingPath}
        pathDraft={pathDraft}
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
        searchSlot={
          <ExplorerSearchBar
            activeTab={activeTab}
            filterQuery={filterQuery}
            searchScope={searchScope}
            canDeepSearch={canDeepSearch}
            inputRef={searchInputRef}
            onFilterChange={handleFilterChange}
            onSearchKeyDown={handleSearchKeyDown}
            onClearSearch={handleClearSearch}
            onScopeChange={handleScopeChange}
          />
        }
      />

      <div className="fe-body">
        <ExplorerSidebar
          quickAccess={quickAccess}
          network={network}
          networkLoading={networkLoading}
          currentPath={activeTab.currentPath}
          onNavigate={navigateTo}
          onTogglePin={path => void handleTogglePin(path)}
          onReorderPins={(ordered, previous) => void handleReorderPins(ordered, previous)}
          onPinAt={(path, index) => void handlePinAt(path, index)}
          getDraggingFolderPath={getDraggingFolderPath}
          onRefreshNetwork={() => void loadNetwork(true)}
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
            virtualLocation={activeTab.listing?.isVirtual === true}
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
            iconSize={iconSize}
            groupBy={groupBy}
            onZoom={zoomView}
            sortCol={sortCol}
            sortDir={sortDir}
            filterQuery={filterQuery}
            defaultPath={quickAccess?.defaultPath ?? null}
            onSelectEntry={handleSelectEntry}
            onOpenEntry={entry => void handleOpenEntry(entry)}
            onSortClick={handleSortClick}
            onContextMenu={handleEntryContextMenu}
            onEntryKeyDown={handleEntryKeyDown}
            onStartDrag={startEntryDrag}
            onReload={handleReload}
            onNavigate={navigateTo}
          />

          <footer className="fe-statusbar">
            <span>{quantia(visibleEntries.length, "item exibido", "itens exibidos")}</span>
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
          virtualLocation={activeTab.listing?.isVirtual === true}
          onForgetPassword={
            isNetworkPath(contextMenu.entry.path)
              ? path => void handleForgetPassword(path)
              : undefined
          }
          onClose={() => setContextMenu(null)}
        />
      )}

      {authRequest && (
        <ExplorerNetworkLogin
          key={authRequest.path}
          request={authRequest}
          busy={authBusy}
          error={authError}
          onSubmit={input => void submitNetworkLogin(input)}
          onCancel={() => {
            setAuthRequest(null);
            setAuthError(null);
          }}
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
