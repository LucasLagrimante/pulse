import { normalizeFolderKey } from "./model";
import type { SortColumn, SortDirection } from "./types";

export type FolderSortPreference = {
  col: SortColumn;
  dir: SortDirection;
};

export type FolderSortCache = Record<string, FolderSortPreference>;

export const FOLDER_SORT_STORAGE_KEY = "pulse.explorer.folderSort.v1";
export const MAX_CACHED_FOLDER_SORTS = 500;
export const DEFAULT_FOLDER_SORT: FolderSortPreference = { col: "name", dir: "asc" };

const VALID_COLS = new Set<SortColumn>(["name", "modified", "type", "size"]);
const VALID_DIRS = new Set<SortDirection>(["asc", "desc"]);

function isValidSortPref(value: unknown): value is FolderSortPreference {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.col === "string" &&
    VALID_COLS.has(candidate.col as SortColumn) &&
    typeof candidate.dir === "string" &&
    VALID_DIRS.has(candidate.dir as SortDirection)
  );
}

function getStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

export function loadFolderSortCache(): FolderSortCache {
  const storage = getStorage();
  if (!storage) return {};
  try {
    const raw = storage.getItem(FOLDER_SORT_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: FolderSortCache = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      const normalized = normalizeFolderKey(key);
      if (normalized && isValidSortPref(value)) {
        out[normalized] = { col: value.col, dir: value.dir };
      }
    }
    return out;
  } catch {
    return {};
  }
}

export function saveFolderSortCache(cache: FolderSortCache): void {
  const storage = getStorage();
  if (!storage) return;
  try {
    if (Object.keys(cache).length === 0) {
      storage.removeItem(FOLDER_SORT_STORAGE_KEY);
    } else {
      storage.setItem(FOLDER_SORT_STORAGE_KEY, JSON.stringify(cache));
    }
  } catch {
    // Ignora falha de cota ou storage bloqueado no ambiente atual.
  }
}

export function getFolderSort(cache: FolderSortCache, path: string): FolderSortPreference {
  const key = normalizeFolderKey(path);
  if (!key) return DEFAULT_FOLDER_SORT;
  return cache[key] ?? DEFAULT_FOLDER_SORT;
}

export function setFolderSort(
  cache: FolderSortCache,
  path: string,
  pref: FolderSortPreference,
): FolderSortCache {
  const key = normalizeFolderKey(path);
  if (!key) return cache;

  const next: FolderSortCache = {};
  for (const [k, v] of Object.entries(cache)) {
    if (k !== key) next[k] = v;
  }

  // Volta ao padrão (nome asc): remove do cache para mantê-lo enxuto.
  if (pref.col !== DEFAULT_FOLDER_SORT.col || pref.dir !== DEFAULT_FOLDER_SORT.dir) {
    next[key] = { col: pref.col, dir: pref.dir };
  }

  const keys = Object.keys(next);
  if (keys.length > MAX_CACHED_FOLDER_SORTS) {
    const excess = keys.length - MAX_CACHED_FOLDER_SORTS;
    for (let i = 0; i < excess; i++) {
      delete next[keys[i]];
    }
  }

  return next;
}
