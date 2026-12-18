import { beforeEach, describe, expect, it } from "vitest";

import {
  DEFAULT_FOLDER_SORT,
  FOLDER_SORT_STORAGE_KEY,
  MAX_CACHED_FOLDER_SORTS,
  getFolderSort,
  loadFolderSortCache,
  saveFolderSortCache,
  setFolderSort,
} from "./folderSortCache";

describe("folderSortCache", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("retorna ordenação padrão quando a pasta não está no cache", () => {
    expect(getFolderSort({}, "C:\\Users\\dev")).toEqual(DEFAULT_FOLDER_SORT);
    expect(getFolderSort({}, "")).toEqual(DEFAULT_FOLDER_SORT);
  });

  it("normaliza caminhos Windows (caixa e separadores) e preserva caixa em POSIX", () => {
    let cache = setFolderSort({}, "C:\\Users\\Dev\\Downloads\\", { col: "modified", dir: "desc" });
    expect(getFolderSort(cache, "c:/users/dev/downloads")).toEqual({
      col: "modified",
      dir: "desc",
    });

    cache = setFolderSort(cache, "/home/dev/Projetos/", { col: "size", dir: "desc" });
    expect(getFolderSort(cache, "/home/dev/Projetos")).toEqual({ col: "size", dir: "desc" });
    expect(getFolderSort(cache, "/home/dev/projetos")).toEqual(DEFAULT_FOLDER_SORT);
  });

  it("persiste e recarrega o cache via localStorage ignorando entradas inválidas", () => {
    const cache = setFolderSort({}, "C:\\Users\\dev\\Downloads", { col: "size", dir: "asc" });
    saveFolderSortCache(cache);
    expect(loadFolderSortCache()).toEqual({
      "c:\\users\\dev\\downloads": { col: "size", dir: "asc" },
    });

    localStorage.setItem(
      FOLDER_SORT_STORAGE_KEY,
      JSON.stringify({
        "C:\\Valida\\": { col: "type", dir: "desc" },
        "C:\\ColunaInvalida": { col: "unknown", dir: "asc" },
        "C:\\DirInvalida": { col: "name", dir: "sideways" },
        "": { col: "size", dir: "desc" },
      }),
    );
    expect(loadFolderSortCache()).toEqual({
      "c:\\valida": { col: "type", dir: "desc" },
    });

    localStorage.setItem(FOLDER_SORT_STORAGE_KEY, "{json-quebrado");
    expect(loadFolderSortCache()).toEqual({});
  });

  it("remove a entrada quando a pasta volta para a ordenação padrão", () => {
    let cache = setFolderSort({}, "C:\\Users\\dev", { col: "modified", dir: "desc" });
    cache = setFolderSort(cache, "C:\\Users\\dev", DEFAULT_FOLDER_SORT);
    expect(cache).toEqual({});
    saveFolderSortCache(cache);
    expect(localStorage.getItem(FOLDER_SORT_STORAGE_KEY)).toBeNull();
  });

  it("descarta as entradas mais antigas ao exceder o limite máximo (LRU)", () => {
    let cache = {};
    for (let i = 0; i < MAX_CACHED_FOLDER_SORTS + 5; i++) {
      cache = setFolderSort(cache, `/pasta/${i}`, { col: "size", dir: "desc" });
    }
    expect(Object.keys(cache)).toHaveLength(MAX_CACHED_FOLDER_SORTS);
    expect(getFolderSort(cache, "/pasta/0")).toEqual(DEFAULT_FOLDER_SORT);
    expect(getFolderSort(cache, `/pasta/${MAX_CACHED_FOLDER_SORTS + 4}`)).toEqual({
      col: "size",
      dir: "desc",
    });
  });
});
