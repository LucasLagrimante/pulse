import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  getFolderSort,
  loadFolderSortCache,
  saveFolderSortCache,
  setFolderSort,
  type FolderSortCache,
} from "./folderSortCache";
import {
  getFolderView,
  loadFolderViewCache,
  saveFolderViewCache,
  setFolderView,
  stepViewLevel,
  type FolderView,
} from "./folderViewCache";
import {
  folderTitleFromPath,
  formatErrorMessage,
  matchesSearchQuery,
  parseNetworkAuthRequest,
  pathsEqual,
  sortExplorerEntries,
} from "./model";
import type {
  DirectoryListing,
  ExplorerTab,
  GroupBy,
  IconSize,
  NetworkAuthRequest,
  SearchOutcome,
  SearchScope,
  SortColumn,
  SortDirection,
  StatusBanner,
  ViewLevel,
  ViewMode,
} from "./types";

/** Espera após a última tecla antes de consultar as subpastas. */
export const SEARCH_DEBOUNCE_MS = 260;
/** Mínimo de caracteres para a busca recursiva automática (Enter ignora o mínimo). */
export const SEARCH_MIN_CHARS = 2;
const SEARCH_MAX_RESULTS = 300;

type Options = {
  onBanner: (banner: StatusBanner) => void;
  defaultPath: string;
  /** Chamado antes de navegar: o shell fecha a edição de caminho e o menu de contexto. */
  onResetTransient: () => void;
  /** Servidor/compartilhamento pediu usuário e senha: o shell abre o login. */
  onAuthRequired?: (request: NetworkAuthRequest) => void;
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
    searchTotal: 0,
    searchPartial: false,
  };
}

/**
 * Estado de abas e navegação do Explorador: carregamento de diretório, histórico,
 * filtro/ordenação e pesquisa recursiva. Toda a comunicação com o backend passa por aqui.
 */
export function useExplorerTabs({
  onBanner,
  defaultPath,
  onResetTransient,
  onAuthRequired,
}: Options) {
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
      searchTotal: 0,
      searchPartial: false,
    },
  ]);
  const [activeTabId, setActiveTabId] = useState<string>("tab-1");
  const [folderViewCache, setFolderViewCache] = useState(loadFolderViewCache);
  const [showHidden, setShowHidden] = useState(false);
  const [folderSortCache, setFolderSortCache] = useState<FolderSortCache>(() =>
    loadFolderSortCache(),
  );
  const [filterQuery, setFilterQuery] = useState("");
  const [searchScope, setSearchScope] = useState<SearchScope>("deep");
  const searchSeqRef = useRef(0);

  const activeTab = useMemo(
    () => tabs.find(t => t.id === activeTabId) ?? tabs[0],
    [tabs, activeTabId],
  );

  const { col: sortCol, dir: sortDir } = useMemo(
    () => getFolderSort(folderSortCache, activeTab.currentPath),
    [folderSortCache, activeTab.currentPath],
  );

  const { level: viewLevel, group: groupBy } = getFolderView(
    folderViewCache,
    activeTab.currentPath,
  );
  const viewMode: ViewMode = viewLevel === "list" ? "list" : "grid";
  const iconSize: IconSize = viewLevel === "list" ? "medium" : viewLevel;

  const updateFolderView = useCallback(
    (change: (current: FolderView) => Partial<FolderView>) => {
      const path = activeTab.currentPath;
      setFolderViewCache(prev => {
        const next = setFolderView(prev, path, change(getFolderView(prev, path)));
        saveFolderViewCache(next);
        return next;
      });
    },
    [activeTab.currentPath],
  );

  const setViewMode = useCallback(
    (mode: ViewMode) =>
      updateFolderView(current => ({
        level: mode === "list" ? "list" : current.level === "list" ? "medium" : current.level,
      })),
    [updateFolderView],
  );
  const setViewLevel = useCallback(
    (level: ViewLevel) => updateFolderView(() => ({ level })),
    [updateFolderView],
  );
  const zoomView = useCallback(
    (step: 1 | -1) => updateFolderView(current => ({ level: stepViewLevel(current.level, step) })),
    [updateFolderView],
  );
  const setGroupBy = useCallback(
    (group: GroupBy) => updateFolderView(() => ({ group })),
    [updateFolderView],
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
        const authRequest = parseNetworkAuthRequest(err);
        if (authRequest) onAuthRequired?.(authRequest);
        const message =
          authRequest?.message ?? formatErrorMessage(err, "Não foi possível abrir esta pasta.");
        updateTab(tabId, prev => ({
          ...prev,
          loading: false,
          error: message,
        }));
      }
    },
    [showHidden, updateTab, onAuthRequired],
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

  const handleBack = useCallback(() => {
    if (activeTab.historyIndex <= 0) return;
    const nextIndex = activeTab.historyIndex - 1;
    const target = activeTab.history[nextIndex];
    updateTab(activeTab.id, prev => ({ ...prev, historyIndex: nextIndex }));
    setFilterQuery("");
    onResetTransient();
    void loadDirectoryIntoTab(activeTab.id, target, { pushHistory: false, selectPath: null });
  }, [
    activeTab.history,
    activeTab.historyIndex,
    activeTab.id,
    loadDirectoryIntoTab,
    onResetTransient,
    updateTab,
  ]);

  const handleForward = useCallback(() => {
    if (activeTab.historyIndex >= activeTab.history.length - 1) return;
    const nextIndex = activeTab.historyIndex + 1;
    const target = activeTab.history[nextIndex];
    updateTab(activeTab.id, prev => ({ ...prev, historyIndex: nextIndex }));
    setFilterQuery("");
    onResetTransient();
    void loadDirectoryIntoTab(activeTab.id, target, { pushHistory: false, selectPath: null });
  }, [
    activeTab.history,
    activeTab.historyIndex,
    activeTab.id,
    loadDirectoryIntoTab,
    onResetTransient,
    updateTab,
  ]);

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

  const runDeepSearch = useCallback(
    async (tabId: string, root: string, query: string, includeHidden: boolean) => {
      const seq = ++searchSeqRef.current;
      updateTab(tabId, prev => ({ ...prev, searchLoading: true }));
      try {
        const outcome = await invoke<SearchOutcome>("explorer_search_in_dir", {
          root,
          query,
          maxResults: SEARCH_MAX_RESULTS,
          includeHidden,
        });
        if (searchSeqRef.current !== seq) return;
        updateTab(tabId, prev => ({
          ...prev,
          searchResults: outcome?.entries ?? [],
          searchTotal: outcome?.totalMatches ?? outcome?.entries?.length ?? 0,
          searchPartial: outcome?.partial === true,
          searchLoading: false,
          searchQueryApplied: query,
          selectedPath: null,
        }));
      } catch (err) {
        if (searchSeqRef.current !== seq) return;
        updateTab(tabId, prev => ({ ...prev, searchLoading: false }));
        onBanner({
          tone: "error",
          text: formatErrorMessage(err, "Falha ao pesquisar nas subpastas."),
        });
      }
    },
    [onBanner, updateTab],
  );

  const canDeepSearch = !!activeTab.currentPath && !activeTab.listing?.isVirtual;

  /** Enter: busca já, sem esperar o debounce nem o mínimo de caracteres. */
  const handleDeepSearch = async () => {
    const q = filterQuery.trim();
    if (!q || !canDeepSearch) return;
    if (searchScope !== "deep") setSearchScope("deep");
    await runDeepSearch(activeTab.id, activeTab.currentPath, q, showHidden);
  };

  // Busca recursiva automática enquanto digita (escopo "Subpastas").
  const activeTabKey = activeTab.id;
  const activePath = activeTab.currentPath;
  useEffect(() => {
    const q = filterQuery.trim();
    if (searchScope !== "deep" || !canDeepSearch || q.length < SEARCH_MIN_CHARS) {
      searchSeqRef.current++;
      return;
    }
    const timer = window.setTimeout(() => {
      void runDeepSearch(activeTabKey, activePath, q, showHidden);
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [filterQuery, searchScope, canDeepSearch, activeTabKey, activePath, showHidden, runDeepSearch]);

  const clearSearchResults = useCallback(
    (tabId: string) => {
      searchSeqRef.current++;
      updateTab(tabId, prev => ({
        ...prev,
        searchResults: null,
        searchQueryApplied: null,
        searchLoading: false,
        searchTotal: 0,
        searchPartial: false,
      }));
    },
    [updateTab],
  );

  const handleClearSearch = () => {
    setFilterQuery("");
    clearSearchResults(activeTab.id);
  };

  const handleFilterChange = (value: string) => {
    setFilterQuery(value);
    if (value.trim().length < SEARCH_MIN_CHARS && activeTab.searchResults !== null) {
      clearSearchResults(activeTab.id);
    }
  };

  const handleScopeChange = (scope: SearchScope) => {
    setSearchScope(scope);
    if (scope === "folder") clearSearchResults(activeTab.id);
  };

  const handleSelectEntry = (path: string) => {
    updateTab(activeTab.id, prev => ({ ...prev, selectedPath: path }));
  };

  const handleSortClick = (column: SortColumn) => {
    const nextDir: SortDirection =
      sortCol === column
        ? sortDir === "asc"
          ? "desc"
          : "asc"
        : column === "modified" || column === "size"
          ? "desc"
          : "asc";
    const targetPath = activeTab.currentPath;
    setFolderSortCache(prev => {
      const next = setFolderSort(prev, targetPath, { col: column, dir: nextDir });
      saveFolderSortCache(next);
      return next;
    });
  };

  // Resultados recursivos (ou a pasta atual) refinados na hora pelo texto digitado:
  // enquanto a próxima consulta não volta, a lista já reflete a última tecla.
  const visibleEntries = useMemo(() => {
    const base = activeTab.searchResults ?? activeTab.listing?.entries ?? [];
    const needle = filterQuery.trim();
    const filtered = needle === "" ? base : base.filter(e => matchesSearchQuery(e, needle));
    if (activeTab.searchResults != null && sortCol === "name" && sortDir === "asc") {
      // Mantém a ordem de relevância do backend (início do nome, profundidade).
      return filtered;
    }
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
    handleScopeChange,
    searchScope,
    canDeepSearch,
    handleSelectEntry,
    handleSortClick,
    visibleEntries,
    viewMode,
    setViewMode,
    viewLevel,
    setViewLevel,
    zoomView,
    iconSize,
    groupBy,
    setGroupBy,
    showHidden,
    sortCol,
    sortDir,
    filterQuery,
  };
}
