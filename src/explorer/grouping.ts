import { entryTypeLabel, foldSearchText } from "./model";
import type { ExplorerEntry, GroupBy, SortColumn, SortDirection } from "./types";

export type EntryGroup = {
  key: string;
  label: string;
  entries: ExplorerEntry[];
};

/** `rank` ordena os grupos; `null` (dado indisponível) fica sempre no fim. */
type Bucket = { key: string; label: string; rank: number | string | null };

const KB = 1024;
const MB = 1024 * KB;
const GB = 1024 * MB;

function nameBucket(entry: ExplorerEntry): Bucket {
  const first = foldSearchText(entry.name).charAt(0);
  if (/[0-9]/.test(first)) return { key: "0-9", label: "0 – 9", rank: "1" };
  if (/\p{L}/u.test(first)) {
    const letter = first.toLocaleUpperCase("pt-BR");
    return { key: letter, label: letter, rank: `2${first}` };
  }
  return { key: "#", label: "Símbolos", rank: "0" };
}

function typeBucket(entry: ExplorerEntry): Bucket {
  if (entry.isDir) return { key: "dir", label: "Pastas", rank: "0" };
  if (!entry.extension) return { key: "file", label: "Arquivos sem extensão", rank: "2" };
  const label = entryTypeLabel(entry);
  return { key: `ext:${label}`, label: `Arquivos ${label}`, rank: `1${label}` };
}

function modifiedBucket(entry: ExplorerEntry, now: Date): Bucket {
  const ms = entry.modifiedUnixMs;
  if (ms == null || !Number.isFinite(ms) || ms <= 0) {
    return { key: "unknown", label: "Data indisponível", rank: null };
  }
  const y = now.getFullYear();
  const m = now.getMonth();
  const d = now.getDate();
  const ranges: ReadonlyArray<[string, string, number]> = [
    ["today", "Hoje", new Date(y, m, d).getTime()],
    ["yesterday", "Ontem", new Date(y, m, d - 1).getTime()],
    ["week", "Nesta semana", new Date(y, m, d - now.getDay()).getTime()],
    ["month", "Neste mês", new Date(y, m, 1).getTime()],
    ["year", "Neste ano", new Date(y, 0, 1).getTime()],
  ];
  const index = ranges.findIndex(([, , start]) => ms >= start);
  if (index === -1) return { key: "older", label: "Anos anteriores", rank: ranges.length };
  const [key, label] = ranges[index];
  return { key, label, rank: index };
}

function sizeBucket(entry: ExplorerEntry): Bucket {
  if (entry.isDir) return { key: "dir", label: "Pastas", rank: -1 };
  const size = entry.sizeBytes;
  if (size == null || !Number.isFinite(size) || size < 0) {
    return { key: "unknown", label: "Tamanho indisponível", rank: null };
  }
  if (size === 0) return { key: "empty", label: "Vazios (0 B)", rank: 5 };
  if (size < 16 * KB) return { key: "tiny", label: "Minúsculos (até 16 KB)", rank: 4 };
  if (size < MB) return { key: "small", label: "Pequenos (16 KB – 1 MB)", rank: 3 };
  if (size < 128 * MB) return { key: "medium", label: "Médios (1 – 128 MB)", rank: 2 };
  if (size < GB) return { key: "large", label: "Grandes (128 MB – 1 GB)", rank: 1 };
  return { key: "huge", label: "Enormes (acima de 1 GB)", rank: 0 };
}

/** Direção "natural" dos grupos de cada critério; a oposta inverte a ordem deles. */
const NATURAL_DIR: Record<Exclude<GroupBy, "none">, SortDirection> = {
  name: "asc",
  type: "asc",
  modified: "desc",
  size: "desc",
};

/**
 * Agrupa itens já ordenados, preservando a ordem dentro de cada grupo. A ordem
 * dos grupos só se inverte quando a ordenação é pela mesma coluna do agrupamento.
 */
export function groupEntries(
  entries: ExplorerEntry[],
  groupBy: Exclude<GroupBy, "none">,
  sortCol: SortColumn,
  sortDir: SortDirection,
  now: Date = new Date(),
): EntryGroup[] {
  const bucketOf = {
    name: nameBucket,
    type: typeBucket,
    modified: (entry: ExplorerEntry) => modifiedBucket(entry, now),
    size: sizeBucket,
  }[groupBy];

  const groups = new Map<string, EntryGroup & { rank: Bucket["rank"] }>();
  for (const entry of entries) {
    const bucket = bucketOf(entry);
    const group = groups.get(bucket.key);
    if (group) group.entries.push(entry);
    else groups.set(bucket.key, { ...bucket, entries: [entry] });
  }

  const factor = sortCol === groupBy && sortDir !== NATURAL_DIR[groupBy] ? -1 : 1;
  return [...groups.values()]
    .sort((a, b) => {
      if (a.rank === null || b.rank === null) return a.rank === null ? 1 : -1;
      const cmp =
        typeof a.rank === "number" && typeof b.rank === "number"
          ? a.rank - b.rank
          : String(a.rank).localeCompare(String(b.rank), "pt-BR");
      return cmp * factor;
    })
    .map(({ key, label, entries: items }) => ({ key, label, entries: items }));
}
