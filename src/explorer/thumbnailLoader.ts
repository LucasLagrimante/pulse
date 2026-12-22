import { invoke } from "@tauri-apps/api/core";

import { isNetworkPath, THUMBNAIL_EXTS } from "./model";
import type { ExplorerEntry } from "./types";

// Fila e cache das miniaturas: poucos pedidos por vez (cada um decodifica uma
// imagem inteira) e nada de pedir o que já saiu da tela.

export const MAX_PARALLEL_THUMBNAILS = 3;
const CACHE_CAP = 400;

type Job = {
  key: string;
  path: string;
  maxSide: number;
  listeners: Set<(url: string | null) => void>;
};

const cache = new Map<string, string | null>();
const jobs = new Map<string, Job>();
const queue: Job[] = [];
let running = 0;

export function canHaveThumbnail(entry: ExplorerEntry): boolean {
  return (
    !entry.isDir &&
    !isNetworkPath(entry.path) &&
    THUMBNAIL_EXTS.has(entry.extension?.toLowerCase() ?? "")
  );
}

/** Arquivo alterado (data ou tamanho) gera outra chave e outra miniatura. */
export function thumbnailKey(entry: ExplorerEntry, maxSide: number): string {
  return `${maxSide}|${entry.modifiedUnixMs ?? ""}|${entry.sizeBytes ?? ""}|${entry.path}`;
}

export function cachedThumbnail(key: string): string | null | undefined {
  return cache.get(key);
}

export function clearThumbnailCache(): void {
  cache.clear();
  jobs.clear();
  queue.length = 0;
  running = 0;
}

function remember(key: string, url: string | null): void {
  cache.delete(key);
  cache.set(key, url);
  if (cache.size > CACHE_CAP) cache.delete(cache.keys().next().value as string);
}

function pump(): void {
  while (running < MAX_PARALLEL_THUMBNAILS && queue.length > 0) {
    const job = queue.shift()!;
    running++;
    void invoke<string | null>("explorer_thumbnail", { path: job.path, maxSide: job.maxSide })
      .then(url => url ?? null)
      // Falha (registrada no backend) mantém o ícone do arquivo.
      .catch(() => null)
      .then(url => {
        remember(job.key, url);
        jobs.delete(job.key);
        running = Math.max(0, running - 1);
        job.listeners.forEach(listener => listener(url));
        pump();
      });
  }
}

/** Devolve o cancelamento: sem ouvintes, o pedido ainda na fila é descartado. */
export function requestThumbnail(
  entry: ExplorerEntry,
  maxSide: number,
  onDone: (url: string | null) => void,
): () => void {
  const key = thumbnailKey(entry, maxSide);
  let job = jobs.get(key);
  if (!job) {
    job = { key, path: entry.path, maxSide, listeners: new Set() };
    jobs.set(key, job);
    queue.push(job);
  }
  job.listeners.add(onDone);
  const current = job;
  pump();
  return () => {
    current.listeners.delete(onDone);
    const queued = queue.indexOf(current);
    if (current.listeners.size === 0 && queued !== -1) {
      queue.splice(queued, 1);
      jobs.delete(key);
    }
  };
}
