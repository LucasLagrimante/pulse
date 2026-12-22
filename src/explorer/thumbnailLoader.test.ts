import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  MAX_PARALLEL_THUMBNAILS,
  cachedThumbnail,
  canHaveThumbnail,
  clearThumbnailCache,
  requestThumbnail,
  thumbnailKey,
} from "./thumbnailLoader";
import type { ExplorerEntry } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const image = (name: string, over: Partial<ExplorerEntry> = {}): ExplorerEntry => ({
  name,
  path: `/fotos/${name}`,
  isDir: false,
  isSymlink: false,
  isHidden: false,
  sizeBytes: 100,
  modifiedUnixMs: 1,
  extension: "png",
  readonly: false,
  ...over,
});

const flush = () => new Promise(resolve => setTimeout(resolve, 0));

describe("thumbnailLoader", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    clearThumbnailCache();
  });

  it("só oferece miniatura para imagens locais", () => {
    expect(canHaveThumbnail(image("a.png"))).toBe(true);
    expect(canHaveThumbnail(image("a.txt", { extension: "txt" }))).toBe(false);
    expect(canHaveThumbnail(image("p", { isDir: true }))).toBe(false);
    expect(canHaveThumbnail(image("a.png", { path: "smb://srv/a.png" }))).toBe(false);
  });

  it("oferece miniatura para vídeo, PDF e HEIC, mas não para TypeScript", () => {
    for (const extension of ["mp4", "MOV", "mkv", "pdf", "heic", "heif"]) {
      expect(canHaveThumbnail(image(`a.${extension}`, { extension })), extension).toBe(true);
    }
    expect(canHaveThumbnail(image("a.ts", { extension: "ts" }))).toBe(false);
  });

  it("limita pedidos simultâneos e descarta os cancelados na fila", async () => {
    const release: Array<(url: string) => void> = [];
    vi.mocked(invoke).mockImplementation(
      () => new Promise(resolve => release.push(resolve as (url: string) => void)) as never,
    );
    const done = vi.fn();
    const cancels = [0, 1, 2, 3, 4].map(i => requestThumbnail(image(`${i}.png`), 96, done));
    expect(invoke).toHaveBeenCalledTimes(MAX_PARALLEL_THUMBNAILS);

    cancels[3]();
    release[0]("data:0");
    await flush();
    expect(invoke).toHaveBeenCalledTimes(4);
    expect(invoke).toHaveBeenLastCalledWith("explorer_thumbnail", { path: "/fotos/4.png", maxSide: 96 });
    expect(done).toHaveBeenCalledWith("data:0");
  });

  it("guarda o resultado, inclusive a falha, e refaz quando o arquivo muda", async () => {
    vi.mocked(invoke).mockRejectedValue("imagem quebrada");
    const entry = image("q.png");
    requestThumbnail(entry, 96, vi.fn());
    await flush();
    expect(cachedThumbnail(thumbnailKey(entry, 96))).toBeNull();
    expect(cachedThumbnail(thumbnailKey({ ...entry, modifiedUnixMs: 2 }, 96))).toBeUndefined();
  });
});
