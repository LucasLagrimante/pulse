import type { ExplorerEntry, PinnedFolder, SortColumn, SortDirection } from "./types";

// Formatadores e comparadores puros do Explorador (sem React, sem IPC).

export const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "webp", "gif", "svg", "bmp", "ico"]);
export const CODE_EXTS = new Set([
  "ts",
  "tsx",
  "js",
  "jsx",
  "rs",
  "py",
  "go",
  "java",
  "c",
  "cpp",
  "h",
  "json",
  "toml",
  "yaml",
  "yml",
  "css",
  "html",
  "sql",
  "sh",
  "ps1",
]);
export const TEXT_EXTS = new Set(["txt", "md", "log", "csv", "ini", "cfg", "env", "xml"]);

export function formatExplorerSize(bytes: number | null | undefined): string {
  if (bytes == null || typeof bytes !== "number" || Number.isNaN(bytes) || bytes < 0) {
    return "Indisponível";
  }
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  if (bytes < 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1).replace(".", ",")} MB`;
  }
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1).replace(".", ",")} GB`;
}

export function formatExplorerDate(timestampMs: number | null | undefined): string {
  if (
    timestampMs == null ||
    typeof timestampMs !== "number" ||
    Number.isNaN(timestampMs) ||
    timestampMs <= 0
  ) {
    return "Data indisponível";
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) return "Data indisponível";
  return date.toLocaleString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function entryTypeLabel(entry: ExplorerEntry): string {
  if (entry.isDir) return "Pasta";
  if (entry.extension) return entry.extension.toUpperCase();
  return "Arquivo";
}

function normalizeComparePath(raw: string): { key: string; caseInsensitive: boolean } {
  const trimmed = raw.trim();
  const isWin = /^[A-Za-z]:/.test(trimmed) || trimmed.startsWith("\\\\");
  if (isWin) {
    const slashNorm = trimmed.replace(/\//g, "\\");
    const clean =
      slashNorm.length === 2 && slashNorm[1] === ":"
        ? `${slashNorm}\\`
        : slashNorm.length > 3
          ? slashNorm.replace(/\\+$/, "")
          : slashNorm;
    return { key: clean.toLowerCase(), caseInsensitive: true };
  }
  const clean = trimmed === "/" ? "/" : trimmed.replace(/\/+$/, "");
  return { key: clean, caseInsensitive: false };
}

export function pathsEqual(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  const na = normalizeComparePath(a);
  const nb = normalizeComparePath(b);
  return na.key === nb.key;
}

export function isPathPinned(pins: PinnedFolder[], path: string): boolean {
  return pins.some(pin => pathsEqual(pin.path, path));
}

export function folderTitleFromPath(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) return "Explorador";
  if (trimmed === "/") return "/";
  if (/^[A-Za-z]:\\?$/.test(trimmed)) return trimmed.slice(0, 2);
  const parts = trimmed.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? trimmed;
}

export function sortExplorerEntries(
  entries: ExplorerEntry[],
  sortCol: SortColumn,
  sortDir: SortDirection,
): ExplorerEntry[] {
  const factor = sortDir === "asc" ? 1 : -1;
  return [...entries].sort((a, b) => {
    // Mantém pastas sempre agrupadas antes dos arquivos
    if (a.isDir !== b.isDir) {
      return a.isDir ? -1 : 1;
    }
    let cmp = 0;
    if (sortCol === "name") {
      cmp = a.name.localeCompare(b.name, "pt-BR", { sensitivity: "base" });
    } else if (sortCol === "modified") {
      cmp = (a.modifiedUnixMs ?? 0) - (b.modifiedUnixMs ?? 0);
    } else if (sortCol === "type") {
      cmp = entryTypeLabel(a).localeCompare(entryTypeLabel(b), "pt-BR", {
        sensitivity: "base",
      });
    } else if (sortCol === "size") {
      cmp = (a.sizeBytes ?? -1) - (b.sizeBytes ?? -1);
    }
    if (cmp !== 0) return cmp * factor;
    return a.name.localeCompare(b.name, "pt-BR", { sensitivity: "base" });
  });
}

export function formatErrorMessage(err: unknown, fallback: string): string {
  if (typeof err === "string" && err.trim() !== "") return err;
  if (err instanceof Error && err.message.trim() !== "") return err.message;
  return fallback;
}
