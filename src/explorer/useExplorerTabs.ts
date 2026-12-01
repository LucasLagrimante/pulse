import { invoke } from "@tauri-apps/api/core";
import { useCallback, useMemo, useRef, useState } from "react";

import { folderTitleFromPath, formatErrorMessage, pathsEqual, sortExplorerEntries } from "./model";
import type {
  DirectoryListing,
  ExplorerEntry,
  ExplorerTab,
  SortColumn,
  SortDirection,
  StatusBanner,
  ViewMode,
} from "./types";

type Options = {
  onBanner: (banner: StatusBanner) => void;
  defaultPath: string;
  /** Chamado antes de navegar: o shell fecha a edição de caminho e o menu de contexto. */
  onResetTransient: () => void;
};

function createTab(id: string, startPath: string): ExplorerTab {
  return {
    id,
    title: folderTitleFromPath(startPath),
    currentPath: startPath,
    history: startPath ? [startPath] : [],
    historyIndex: startPath ? 0 : -1,
    listing: null,
    loading: true,
    error: null,
    selectedPath: null,
    searchResults: null,
    searchLoading: false,
    searchQueryApplied: null,
  };
}

/**
 * Estado de abas e navegação do Explorador: carregamento de diretório, histórico,
 * filtro/ordenação e pesquisa recursiva. Toda a comunicação com o backend passa por aqui.
 */
export function useExplorerTabs({ onBanner, defaultPath, onResetTransient }: Options) {
  const tabCounterRef = useRef(2);
  const tabRequestSeqRef = useRef<Record<string, number>>({});

  const [tabs, setTabs] = useState<ExplorerTab[]>([
    {
      id: "tab-1",
      title: "Início",
      currentPath: "",
      history: [],
      historyIndex: -1,
      listing: null,
      loading: true,
      error: null,
      selectedPath: null,
      searchResults: null,
      searchLoading: false,
      searchQueryApplied: null,
    },
  ]);
  const [activeTabId, setActiveTabId] = useState<string>("tab-1");
  const [viewMode, setViewMode] = useState<ViewMode>("list");
  const [showHidden, setShowHidden] = useState(false);
  const [sortCol, setSortCol] = useState<SortColumn>("name");
  const [sortDir, setSortDir] = useState<SortDirection>("asc");
  const [filterQuery, setFilterQuery] = useState("");

  const activeTab = useMemo(
    () => tabs.find(t => t.id === activeTabId) ?? tabs[0],
    [tabs, activeTabId],
  );

  const updateTab = useCallback((tabId: string, updater: (prev: ExplorerTab) => ExplorerTab) => {
    setTabs(prev => prev.map(tab => (tab.id === tabId ? updater(tab) : tab)));
  }, []);

  const loadDirectoryIntoTab = useCallback(
    async (
      tabId: string,
      targetPath: string,
      options: { pushHistory: boolean; hiddenOverride?: boolean; selectPath?: string | null },
    ) => {
      const nextSeq = (tabRequestSeqRef.current[tabId] ?? 0) + 1;
      tabRequestSeqRef.current[tabId] = nextSeq;

      const hiddenFlag = options.hiddenOverride ?? showHidden;

      updateTab(tabId, prev => ({
        ...prev,
        loading: true,
        error: null,
        searchResults: null,
        searchQueryApplied: null,
      }));

      try {
        const listing = await invoke<DirectoryListing>("explorer_list_directory", {
          path: targetPath,
          showHidden: hiddenFlag,
        });
        if (tabRequestSeqRef.current[tabId] !== nextSeq) return;

        updateTab(tabId, prev => {
          let nextHistory = prev.history;
          let nextIndex = prev.historyIndex;

          if (options.pushHistory) {
            const head = prev.history.slice(0, prev.historyIndex + 1);
            if (head.length === 0 || !pathsEqual(head[head.length - 1], listing.path)) {
              nextHistory = [...head, listing.path];
              nextIndex = nextHistory.length - 1;
            } else {
              nextHistory = head;
              nextIndex = head.length - 1;
            }
          } else if (prev.history.length === 0) {
            nextHistory = [listing.path];
            nextIndex = 0;
          }

          return {
            ...prev,
            title: folderTitleFromPath(listing.path),
            currentPath: listing.path,
            history: nextHistory,
            historyIndex: nextIndex,
            listing,
            loading: false,
            error: null,
            selectedPath:
              options.selectPath !== undefined
                ? options.selectPath
                : prev.currentPath === listing.path
                  ? prev.selectedPath
                  : null,
          };
        });
      } catch (err) {
        if (tabRequestSeqRef.current[tabId] !== nextSeq) return;
        const message = formatErrorMessage(err, "Não foi possível abrir esta pasta.");
        updateTab(tabId, prev => ({
          ...prev,
          loading: false,
          error: message,
        }));
      }
    },
    [showHidden, updateTab],
  );

  const navigateTo = useCallback(
    (targetPath: string) => {
      setFilterQuery("");
      onResetTransient();
      void loadDirectoryIntoTab(activeTab.id, targetPath, {
        pushHistory: true,
        selectPath: null,
      });
    },
    [activeTab.id, loadDirectoryIntoTab, onResetTransient],
  );

  const handleBack = () => {
    if (activeTab.historyIndex <= 0) return;
    const nextIndex = activeTab.historyIndex - 1;
    const target = activeTab.history[nextIndex];
    updateTab(activeTab.id, prev => ({ ...prev, historyIndex: nextIndex }));
    setFilterQuery("");
    onResetTransient();
    void loadDirectoryIntoTab(activeTab.id, target, { pushHistory: false, selectPath: null });
  };

  const handleForward = () => {
    if (activeTab.historyIndex >= activeTab.history.length - 1) return;
    const nextIndex = activeTab.historyIndex + 1;
    const target = activeTab.history[nextIndex];
    updateTab(activeTab.id, prev => ({ ...prev, historyIndex: nextIndex }));
    setFilterQuery("");
    onResetTransient();
    void loadDirectoryIntoTab(activeTab.id, target, { pushHistory: false, selectPath: null });
  };

  const handleUp = () => {
    const parent = activeTab.listing?.parentPath;
    if (!parent) return;
    navigateTo(parent);
  };

  const handleReload = useCallback(() => {
    if (!activeTab.currentPath) return;
    void loadDirectoryIntoTab(activeTab.id, activeTab.currentPath, {
      pushHistory: false,
      selectPath: activeTab.selectedPath,
    });
  }, [activeTab.currentPath, activeTab.id, activeTab.selectedPath, loadDirectoryIntoTab]);

  const handleToggleHidden = () => {
    const next = !showHidden;
    setShowHidden(next);
    if (activeTab.currentPath) {
      void loadDirectoryIntoTab(activeTab.id, activeTab.currentPath, {
        pushHistory: false,
        hiddenOverride: next,
        selectPath: activeTab.selectedPath,
      });
    }
  };

  const handleNewTab = () => {
    const id = `tab-${tabCounterRef.current++}`;
    const startPath = activeTab.currentPath || defaultPath || "";
    setTabs(prev => [...prev, createTab(id, startPath)]);
    setActiveTabId(id);
    setFilterQuery("");
    onResetTransient();
    void loadDirectoryIntoTab(id, startPath, { pushHistory: true });
  };

  const handleCloseTab = (tabId: string) => {
    if (tabs.length <= 1) return;
    const idx = tabs.findIndex(t => t.id === tabId);
    const nextTabs = tabs.filter(t => t.id !== tabId);
    setTabs(nextTabs);
    if (activeTabId === tabId) {
      const fallback = nextTabs[Math.max(0, idx - 1)] ?? nextTabs[0];
      setActiveTabId(fallback.id);
    }
  };

  const handleDeepSearch = async () => {
    const q = filterQuery.trim();
    if (!q || !activeTab.currentPath) return;
    const tabId = activeTab.id;
    updateTab(tabId, prev => ({ ...prev, searchLoading: true, error: null }));
    try {
      const results = await invoke<ExplorerEntry[]>("explorer_search_in_dir", {
        root: activeTab.currentPath,
        query: q,
        maxResults: 200,
      });
      updateTab(tabId, prev => ({
        ...prev,
        searchResults: results,
        searchLoading: false,
        searchQueryApplied: q,
        selectedPath: null,
      }));
    } catch (err) {
      updateTab(tabId, prev => ({
        ...prev,
        searchLoading: false,
      }));
      onBanner({
        tone: "error",
        text: formatErrorMessage(err, "Falha ao pesquisar nas subpastas."),
      });
    }
  };

  const handleClearSearch = () => {
    setFilterQuery("");
    updateTab(activeTab.id, prev => ({
      ...prev,
      searchResults: null,
      searchQueryApplied: null,
      searchLoading: false,
    }));
  };

  const handleFilterChange = (value: string) => {
    setFilterQuery(value);
    if (value.trim() === "" && activeTab.searchResults !== null) {
      updateTab(activeTab.id, prev => ({
        ...prev,
        searchResults: null,
        searchQueryApplied: null,
      }));
    }
  };

  const handleSelectEntry = (path: string) => {
    updateTab(activeTab.id, prev => ({ ...prev, selectedPath: path }));
  };

  const handleSortClick = (column: SortColumn) => {
    if (sortCol === column) {
      setSortDir(prev => (prev === "asc" ? "desc" : "asc"));
    } else {
      setSortCol(column);
      setSortDir(column === "modified" || column === "size" ? "desc" : "asc");
    }
  };

  const visibleEntries = useMemo(() => {
    const base = activeTab.searchResults ?? activeTab.listing?.entries ?? [];
    const needle = filterQuery.trim().toLowerCase();
    const filtered =
      activeTab.searchResults != null || needle === ""
        ? base
        : base.filter(e => e.name.toLowerCase().includes(needle));
    return sortExplorerEntries(filtered, sortCol, sortDir);
  }, [activeTab.listing?.entries, activeTab.searchResults, filterQuery, sortCol, sortDir]);

  return {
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
  };
}
