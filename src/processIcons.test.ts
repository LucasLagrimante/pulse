import { afterEach, describe, expect, it, vi } from "vitest";
import type { TopProcess } from "./appShared";
import {
  applyIconCache,
  chaveDoIcone,
  requestProcessIcons,
  resetProcessIconCache,
} from "./processIcons";

const invoke = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invoke(...args),
}));

function processo(overrides: Partial<TopProcess> = {}): TopProcess {
  return {
    name: "app.exe",
    id: 1,
    memoryMb: 10,
    icon: null,
    path: "C:\\App\\app.exe",
    ...overrides,
  };
}

async function proximoTick() {
  await new Promise(resolve => setTimeout(resolve, 0));
}

afterEach(() => {
  resetProcessIconCache();
  invoke.mockReset();
});

describe("cache de ícones por caminho", () => {
  it("a chave é o caminho sem caixa e vazio quando não há caminho", () => {
    expect(chaveDoIcone(processo())).toBe("c:\\app\\app.exe");
    expect(chaveDoIcone(processo({ path: "C:\\APP\\APP.EXE" }))).toBe("c:\\app\\app.exe");
    expect(chaveDoIcone(processo({ path: null }))).toBeNull();
  });

  it("pede os ícones que faltam em um único lote e não repete o pedido", async () => {
    invoke.mockResolvedValue([
      { path: "C:\\App\\a.exe", icon: "data:image/png;base64,AAA" },
      { path: "C:\\App\\b.exe", icon: null },
    ]);
    const processos = [
      processo({ id: 1, path: "C:\\App\\a.exe" }),
      processo({ id: 2, path: "C:\\App\\b.exe" }),
      processo({ id: 3, path: "C:\\App\\a.exe" }),
    ];

    requestProcessIcons(processos);
    await proximoTick();

    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("get_process_icons", {
      paths: ["C:\\App\\a.exe", "C:\\App\\b.exe"],
    });

    // Segunda rodada de polling: tudo já está no cache (inclusive o "sem ícone").
    requestProcessIcons(processos);
    await proximoTick();
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("devolve a lista com o ícone do cache sem mutar a original", async () => {
    invoke.mockResolvedValue([{ path: "C:\\App\\a.exe", icon: "data:image/png;base64,AAA" }]);
    requestProcessIcons([processo({ path: "C:\\App\\a.exe" })]);
    await proximoTick();

    const original = [processo({ path: "C:\\App\\a.exe" })];
    expect(applyIconCache(original)).toEqual([
      expect.objectContaining({ icon: "data:image/png;base64,AAA" }),
    ]);
    expect(original[0].icon).toBeNull();
  });

  it("ícone que veio no payload do overview vence o cache e não é pedido", async () => {
    const comIcone = processo({ icon: "data:image/png;base64,ORIGINAL" });
    requestProcessIcons([comIcone]);
    await proximoTick();

    expect(invoke).not.toHaveBeenCalled();
    expect(applyIconCache([comIcone])[0].icon).toBe("data:image/png;base64,ORIGINAL");
  });

  it("falha do backend não envenena o cache: a próxima coleta pede de novo", async () => {
    invoke.mockRejectedValueOnce(new Error("IPC indisponível"));
    const processos = [processo({ path: "C:\\App\\a.exe" })];

    requestProcessIcons(processos);
    await proximoTick();
    expect(invoke).toHaveBeenCalledTimes(1);

    invoke.mockResolvedValueOnce([{ path: "C:\\App\\a.exe", icon: "data:image/png;base64,AAA" }]);
    requestProcessIcons(processos);
    await proximoTick();
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(applyIconCache(processos)[0].icon).toBe("data:image/png;base64,AAA");
  });
});
