import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type CleanupItem = {
  path: string;
  name: string;
  sizeBytes: number;
  isDir: boolean;
  modifiedAtUnixMs?: number | null;
};

export type CleanupCategory = {
  id: string;
  name: string;
  description: string;
  recommended: boolean;
  requiresAdmin?: boolean;
  availableBytes: number;
  itemCount: number;
  isPartial: boolean;
  unavailableReason?: string | null;
  largestItems: CleanupItem[];
};

export type GuidedInsight = {
  id: string;
  title: string;
  detail: string;
  path?: string | null;
  sizeBytes?: number | null;
  unavailableReason?: string | null;
  warning: string;
  command: string;
};

export type CleanupAnalysis = {
  categories: CleanupCategory[];
  scannedAtUnixMs: number;
};

export type CleanupResult = {
  reclaimedBytes: number;
  deletedFiles: number;
  deletedDirectories: number;
  skippedItems: number;
};

export type AutoCleanupStatus = {
  enabled: boolean;
  intervalDays: number;
  categoryIds: string[];
  lastRunAtUnixMs?: number | null;
  lastResult?: CleanupResult | null;
  nextRunAtUnixMs?: number | null;
  minAgeDays: number;
  availableCategories: { id: string; name: string; recommended: boolean }[];
};

export type DiskCleanupSharedState = {
  analysis: CleanupAnalysis | null;
  insights: GuidedInsight[];
  insightsError: string;
  autoCleanup: AutoCleanupStatus | undefined;
  loading: boolean;
  cleaning: boolean;
  savingAuto: boolean;
  error: string;
  autoError: string;
  lastResult: CleanupResult | null;
};

const AUTO_CLEANUP_EVENT = "pulse://auto-cleanup-finished";

const createInitialState = (): DiskCleanupSharedState => ({
  analysis: null,
  insights: [],
  insightsError: "",
  autoCleanup: undefined,
  loading: false,
  cleaning: false,
  savingAuto: false,
  error: "",
  autoError: "",
  lastResult: null,
});

// Estado em escopo de módulo: fonte única de verdade compartilhada por
// DiskFlow, DiskCleanup e AutoCleanupPanel — sem chamadas duplicadas ao backend.
let state = createInitialState();
let loadedOnce = false;
let inflightRefresh: Promise<CleanupAnalysis | null> | null = null;
let listenerPromise: Promise<void> | null = null;
let removeAutoListener: (() => void) | null = null;
const listeners = new Set<() => void>();

export function subscribeDiskCleanup(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getDiskCleanupState(): DiskCleanupSharedState {
  return state;
}

function patch(next: Partial<DiskCleanupSharedState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

function ensureAutoCleanupListener(): Promise<void> {
  if (!listenerPromise) {
    listenerPromise = listen<AutoCleanupStatus>(AUTO_CLEANUP_EVENT, event => {
      if (event.payload) {
        patch({ autoCleanup: event.payload });
        void refreshDiskCleanup({ preserveResult: true });
      }
    })
      .then(unlisten => {
        removeAutoListener = unlisten;
      })
      .catch(() => {
        listenerPromise = null;
      });
  }
  return listenerPromise;
}

export function refreshDiskCleanup(options?: {
  preserveResult?: boolean;
}): Promise<CleanupAnalysis | null> {
  if (inflightRefresh) return inflightRefresh;

  void ensureAutoCleanupListener();
  patch({
    loading: true,
    error: "",
    insightsError: "",
    ...(options?.preserveResult ? {} : { lastResult: null }),
  });

  inflightRefresh = (async () => {
    let insightsError = "";
    try {
      const [nextAnalysis, nextInsights, nextAuto] = await Promise.all([
        invoke<CleanupAnalysis>("analyze_disk_cleanup"),
        // Falha na recuperação guiada não derruba a análise, mas também não pode
        // virar lista vazia: a seção avisa o motivo em vez de desaparecer.
        invoke<GuidedInsight[]>("get_cleanup_insights").catch(cause => {
          insightsError = String(cause);
          return [] as GuidedInsight[];
        }),
        invoke<AutoCleanupStatus>("get_auto_cleanup").catch(() => undefined),
      ]);
      loadedOnce = true;
      patch({
        analysis: nextAnalysis ?? null,
        insights: Array.isArray(nextInsights) ? nextInsights : [],
        insightsError,
        ...(nextAuto ? { autoCleanup: nextAuto } : {}),
        loading: false,
      });
      return nextAnalysis ?? null;
    } catch (cause) {
      patch({
        error: String(cause),
        loading: false,
      });
      return null;
    } finally {
      inflightRefresh = null;
    }
  })();

  return inflightRefresh;
}

export function ensureAutoCleanupLoaded(): Promise<AutoCleanupStatus | undefined> {
  void ensureAutoCleanupListener();
  if (state.autoCleanup) {
    return Promise.resolve(state.autoCleanup);
  }
  return invoke<AutoCleanupStatus>("get_auto_cleanup")
    .then(next => {
      if (next) patch({ autoCleanup: next, autoError: "" });
      return next;
    })
    .catch(cause => {
      patch({ autoError: String(cause) });
      return undefined;
    });
}

export function ensureDiskCleanupLoaded(): Promise<CleanupAnalysis | null> {
  void ensureAutoCleanupListener();
  if (loadedOnce && state.analysis) {
    return Promise.resolve(state.analysis);
  }
  return refreshDiskCleanup();
}

export async function runDiskCleanupCategories(
  categoryIds: string[],
): Promise<CleanupResult | null> {
  if (categoryIds.length === 0) return null;
  patch({ cleaning: true, error: "" });
  try {
    const result = await invoke<CleanupResult>("clean_disk_categories", {
      categoryIds,
    });
    patch({ lastResult: result });
    const nextAnalysis = await invoke<CleanupAnalysis>("analyze_disk_cleanup");
    loadedOnce = true;
    patch({ analysis: nextAnalysis ?? null, cleaning: false });
    return result;
  } catch (cause) {
    patch({ error: String(cause), cleaning: false });
    return null;
  }
}

export async function saveAutoCleanupSettings(
  update: Partial<Pick<AutoCleanupStatus, "enabled" | "intervalDays" | "categoryIds">>,
): Promise<AutoCleanupStatus | null> {
  const current = state.autoCleanup;
  if (!current) return null;
  const next = { ...current, ...update };
  patch({ savingAuto: true, autoError: "" });
  try {
    const saved = await invoke<AutoCleanupStatus>("set_auto_cleanup", {
      enabled: next.enabled,
      intervalDays: next.intervalDays,
      categoryIds: next.categoryIds,
    });
    patch({ autoCleanup: saved, savingAuto: false });
    return saved;
  } catch (cause) {
    patch({ autoError: String(cause), savingAuto: false });
    return null;
  }
}

export function clearDiskCleanupResult() {
  if (state.lastResult !== null) patch({ lastResult: null });
}

export function setDiskCleanupError(error: string) {
  patch({ error });
}

export function resetDiskCleanupStateForTests() {
  removeAutoListener?.();
  removeAutoListener = null;
  listenerPromise = null;
  inflightRefresh = null;
  loadedOnce = false;
  state = createInitialState();
  for (const listener of listeners) listener();
}
