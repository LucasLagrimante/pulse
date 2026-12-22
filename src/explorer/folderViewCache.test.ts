import { beforeEach, describe, expect, it } from "vitest";

import {
  FOLDER_VIEW_STORAGE_KEY,
  MAX_CACHED_FOLDER_VIEWS,
  getFolderView,
  loadFolderViewCache,
  saveFolderViewCache,
  setFolderView,
  stepViewLevel,
} from "./folderViewCache";

describe("folderViewCache", () => {
  beforeEach(() => localStorage.clear());

  it("lembra a visualização por pasta e usa o último tamanho nas pastas novas", () => {
    let cache = loadFolderViewCache();
    expect(getFolderView(cache, "C:\\Fotos")).toEqual({ level: "list", group: "none" });
    cache = setFolderView(cache, "C:\\Docs", { level: "list", group: "type" });
    cache = setFolderView(cache, "C:\\Fotos", { level: "large" });
    saveFolderViewCache(cache);

    const reloaded = loadFolderViewCache();
    expect(getFolderView(reloaded, "c:\\fotos\\")).toEqual({ level: "large", group: "none" });
    expect(getFolderView(reloaded, "C:\\Docs")).toEqual({ level: "list", group: "type" });
    expect(getFolderView(reloaded, "C:\\Outra")).toEqual({ level: "large", group: "none" });
  });

  it("descarta dados corrompidos ou inválidos", () => {
    localStorage.setItem(FOLDER_VIEW_STORAGE_KEY, "{");
    expect(loadFolderViewCache()).toEqual({ lastLevel: "list", folders: {} });
    localStorage.setItem(
      FOLDER_VIEW_STORAGE_KEY,
      JSON.stringify({ lastLevel: "gigante", folders: { "/a": { level: "x", group: "none" } } }),
    );
    expect(loadFolderViewCache()).toEqual({ lastLevel: "list", folders: {} });
  });

  it("limita o número de pastas guardadas", () => {
    let cache = loadFolderViewCache();
    for (let i = 0; i <= MAX_CACHED_FOLDER_VIEWS; i++) {
      cache = setFolderView(cache, `/p${i}`, { level: "small" });
    }
    expect(Object.keys(cache.folders)).toHaveLength(MAX_CACHED_FOLDER_VIEWS);
    expect(cache.folders["/p0"]).toBeUndefined();
  });

  it("anda um degrau por vez e para nas pontas", () => {
    expect(stepViewLevel("list", 1)).toBe("small");
    expect(stepViewLevel("large", -1)).toBe("medium");
    expect(stepViewLevel("list", -1)).toBe("list");
    expect(stepViewLevel("xlarge", 1)).toBe("xlarge");
  });
});
