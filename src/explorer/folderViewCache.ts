import { normalizeFolderKey } from "./model";
import type { GroupBy, ViewLevel } from "./types";

// Visualização lembrada por pasta, como no Explorador do Windows.

export type FolderView = {
  level: ViewLevel;
  group: GroupBy;
};

export type FolderViewCache = {
  /** Último tamanho escolhido: vale para pastas ainda sem preferência própria. */
  lastLevel: ViewLevel;
  folders: Record<string, FolderView>;
};

export const FOLDER_VIEW_STORAGE_KEY = "pulse.explorer.folderView.v1";
export const MAX_CACHED_FOLDER_VIEWS = 500;
export const VIEW_LEVELS: readonly ViewLevel[] = ["list", "small", "medium", "large", "xlarge"];
export const GROUP_OPTIONS: ReadonlyArray<{ value: GroupBy; label: string }> = [
  { value: "none", label: "Sem agrupar" },
  { value: "name", label: "Nome" },
  { value: "type", label: "Tipo" },
  { value: "modified", label: "Data de modificação" },
  { value: "size", label: "Tamanho" },
];

const isLevel = (value: unknown): value is ViewLevel => VIEW_LEVELS.includes(value as ViewLevel);
const isGroup = (value: unknown): value is GroupBy =>
  GROUP_OPTIONS.some(option => option.value === value);

const emptyCache = (): FolderViewCache => ({ lastLevel: "list", folders: {} });

export function loadFolderViewCache(): FolderViewCache {
  try {
    const raw = localStorage.getItem(FOLDER_VIEW_STORAGE_KEY);
    if (!raw) return emptyCache();
    const parsed = JSON.parse(raw) as Partial<FolderViewCache> | null;
    const out = emptyCache();
    if (isLevel(parsed?.lastLevel)) out.lastLevel = parsed.lastLevel;
    for (const [key, value] of Object.entries(parsed?.folders ?? {})) {
      if (key && isLevel(value?.level) && isGroup(value?.group)) {
        out.folders[key] = { level: value.level, group: value.group };
      }
    }
    return out;
  } catch {
    return emptyCache();
  }
}

export function saveFolderViewCache(cache: FolderViewCache): void {
  try {
    localStorage.setItem(FOLDER_VIEW_STORAGE_KEY, JSON.stringify(cache));
  } catch {
    // Ignora falha de cota ou storage bloqueado no ambiente atual.
  }
}

export function getFolderView(cache: FolderViewCache, path: string): FolderView {
  const key = normalizeFolderKey(path);
  return cache.folders[key] ?? { level: cache.lastLevel, group: "none" };
}

export function setFolderView(
  cache: FolderViewCache,
  path: string,
  patch: Partial<FolderView>,
): FolderViewCache {
  const key = normalizeFolderKey(path);
  if (!key) return cache;
  const view = { ...getFolderView(cache, path), ...patch };
  const { [key]: _previous, ...rest } = cache.folders;
  // A pasta alterada vai para o fim: o excesso descarta as usadas há mais tempo.
  const entries = [...Object.entries(rest), [key, view] as const].slice(-MAX_CACHED_FOLDER_VIEWS);
  return {
    lastLevel: patch.level ?? cache.lastLevel,
    folders: Object.fromEntries(entries),
  };
}

/** Um degrau acima (`1`) ou abaixo (`-1`), parando nas pontas. */
export function stepViewLevel(level: ViewLevel, step: 1 | -1): ViewLevel {
  const next = VIEW_LEVELS.indexOf(level) + step;
  return VIEW_LEVELS[Math.min(VIEW_LEVELS.length - 1, Math.max(0, next))];
}
