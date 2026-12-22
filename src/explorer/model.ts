import type {
  ExplorerEntry,
  NetworkAuthRequest,
  PinnedFolder,
  SortColumn,
  SortDirection,
} from "./types";

// Formatadores e comparadores puros do Explorador (sem React, sem IPC).

export const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "webp", "gif", "svg", "bmp", "ico"]);
export const HEIC_EXTS = new Set(["heic", "heif"]);
// Sem `ts`: no Explorador é quase sempre TypeScript.
export const VIDEO_EXTS = new Set([
  "mp4", "m4v", "mov", "mkv", "avi", "webm", "wmv", "mpg", "mpeg", "3gp",
]);
/** Extensões que o backend sabe transformar em miniatura. */
export const THUMBNAIL_EXTS = new Set([...IMAGE_EXTS, ...HEIC_EXTS, ...VIDEO_EXTS, "pdf"]);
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

/** Chave normalizada para indexar preferências por pasta (Windows sem caixa, POSIX com caixa). */
export function normalizeFolderKey(raw: string | null | undefined): string {
  if (!raw || raw.trim() === "") return "";
  return normalizeComparePath(raw).key;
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

/**
 * Calcula a nova ordem dos favoritos ao arrastar `fromPath` para antes ou
 * depois de `targetPath`. Retorna a mesma referência se não houver mudança.
 */
export function reorderPinsList(
  pins: PinnedFolder[],
  fromPath: string,
  targetPath: string,
  position: "before" | "after",
): PinnedFolder[] {
  const fromIdx = pins.findIndex(p => pathsEqual(p.path, fromPath));
  const targetIdx = pins.findIndex(p => pathsEqual(p.path, targetPath));
  if (fromIdx === -1 || targetIdx === -1 || fromIdx === targetIdx) {
    return pins;
  }

  const next = [...pins];
  const [moved] = next.splice(fromIdx, 1);
  let insertIdx = next.findIndex(p => pathsEqual(p.path, targetPath));
  if (insertIdx === -1) return pins;
  if (position === "after") {
    insertIdx += 1;
  }
  next.splice(insertIdx, 0, moved);

  const unchanged = next.every((pin, idx) => pathsEqual(pin.path, pins[idx].path));
  return unchanged ? pins : next;
}

/** Move um favorito uma posição acima (`-1`) ou abaixo (`1`). */
export function movePinByOffset(
  pins: PinnedFolder[],
  path: string,
  delta: -1 | 1,
): PinnedFolder[] {
  const idx = pins.findIndex(p => pathsEqual(p.path, path));
  if (idx === -1) return pins;
  const targetIdx = idx + delta;
  if (targetIdx < 0 || targetIdx >= pins.length) return pins;
  const next = [...pins];
  const [moved] = next.splice(idx, 1);
  next.splice(targetIdx, 0, moved);
  return next;
}

/** Itens locais (não virtuais `smb://`) podem ser arrastados para outros apps. */
export function canDragEntryOut(entry: ExplorerEntry): boolean {
  return entry.path.trim() !== "" && !isNetworkPath(entry.path);
}

export function folderTitleFromPath(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) return "Explorador";
  if (trimmed === "/") return "/";
  if (/^smb:[\\/]*$/i.test(trimmed)) return "Rede";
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

/** Minúsculas sem acentos, para casar parte do nome sem depender de caixa ou acento. */
export function foldSearchText(raw: string): string {
  return raw
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();
}

/**
 * Mesma regra da busca do backend: todos os termos precisam aparecer em qualquer
 * parte do nome (sem caixa e sem acento) e `ext:pdf` filtra pela extensão.
 */
export function matchesSearchQuery(entry: ExplorerEntry, query: string): boolean {
  const tokens = foldSearchText(query).split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return true;
  const name = foldSearchText(entry.name);
  return tokens.every(token => {
    if (token.startsWith("ext:")) {
      const ext = token.slice(4).replace(/^\./, "");
      return ext === "" || (entry.extension ?? "").toLowerCase() === ext;
    }
    return name.includes(token);
  });
}

export const NETWORK_ROOT = "smb://";

export function isNetworkPath(path: string | null | undefined): boolean {
  return !!path && /^smb:/i.test(path.trim());
}

/** Prefixo do erro do backend que pede credenciais (`AUTH_REQUIRED_PREFIX` no Rust). */
export const NETWORK_AUTH_PREFIX = "PULSE_SMB_AUTH:";

/** Pedido de usuário e senha embutido no erro de listagem; `null` para erro comum. */
export function parseNetworkAuthRequest(err: unknown): NetworkAuthRequest | null {
  const text = typeof err === "string" ? err : err instanceof Error ? err.message : "";
  if (!text.startsWith(NETWORK_AUTH_PREFIX)) return null;
  try {
    const raw = JSON.parse(text.slice(NETWORK_AUTH_PREFIX.length)) as Partial<NetworkAuthRequest>;
    if (typeof raw.path !== "string" || typeof raw.host !== "string") return null;
    return {
      path: raw.path,
      host: raw.host,
      share: typeof raw.share === "string" ? raw.share : null,
      mode: raw.mode === "native" ? "native" : "form",
      message:
        typeof raw.message === "string" && raw.message.trim() !== ""
          ? raw.message
          : `${raw.host} exige usuário e senha.`,
      savedRejected: raw.savedRejected === true,
      username: typeof raw.username === "string" ? raw.username : null,
      domain: typeof raw.domain === "string" ? raw.domain : null,
    };
  } catch {
    return null;
  }
}

export function formatErrorMessage(err: unknown, fallback: string): string {
  if (typeof err === "string" && err.trim() !== "") return err;
  if (err instanceof Error && err.message.trim() !== "") return err.message;
  return fallback;
}
