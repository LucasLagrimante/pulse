import { describe, expect, it } from "vitest";
import {
  DOCK_MAX_SCALE,
  DOCK_SEPARATOR_WIDTH,
  buildDockSlots,
  computeDockLayout,
  dockReserveHeight,
  dockWindowHeight,
  fallbackTile,
  magnifiedSizes,
  magnifyScale,
  missingIconIds,
  parseShellDockSnapshot,
  runningDots,
  sameShellDockSnapshot,
  slotCenters,
  type ShellDockItem,
} from "./shellDockModel";

function item(key: string, patch: Partial<ShellDockItem> = {}): ShellDockItem {
  return {
    key,
    name: key,
    title: key,
    iconId: key,
    desktopPath: null,
    pinned: false,
    running: true,
    active: false,
    minimized: false,
    windowCount: 1,
    windowIds: [1],
    ...patch,
  };
}

describe("parseShellDockSnapshot", () => {
  it("usa padrões seguros e descarta itens inválidos ou repetidos", () => {
    const parsed = parseShellDockSnapshot({
      supported: true,
      theme: "dark",
      iconSize: 500,
      items: [
        { key: "a", name: "A", title: "", windowIds: [4, "x", 9], pinned: true },
        { key: "a", name: "Repetido" },
        { name: "sem chave" },
        null,
      ],
    });
    expect(parsed.theme).toBe("dark");
    expect(parsed.iconSize).toBe(128);
    expect(parsed.magnification).toBe(true);
    expect(parsed.items).toHaveLength(1);
    expect(parsed.items[0]).toMatchObject({ key: "a", title: "A", windowIds: [4, 9], windowCount: 2, pinned: true });
  });

  it("resposta vazia vira Dock não suportada com tema claro", () => {
    const parsed = parseShellDockSnapshot(undefined);
    expect(parsed.supported).toBe(false);
    expect(parsed.theme).toBe("light");
    expect(parsed.items).toEqual([]);
  });

  it("compara snapshots por conteúdo", () => {
    const a = parseShellDockSnapshot({ supported: true, items: [{ key: "a" }] });
    const b = parseShellDockSnapshot({ supported: true, items: [{ key: "a" }] });
    const c = parseShellDockSnapshot({ supported: true, items: [{ key: "b" }] });
    expect(sameShellDockSnapshot(a, b)).toBe(true);
    expect(sameShellDockSnapshot(a, c)).toBe(false);
    expect(sameShellDockSnapshot(null, a)).toBe(false);
  });
});

describe("posições e layout", () => {
  it("separa Arquivos, fixados e abertos", () => {
    expect(buildDockSlots([])).toEqual([{ kind: "files" }]);
    const slots = buildDockSlots([item("p1", { pinned: true }), item("p2", { pinned: true }), item("r1")]);
    expect(slots.map(slot => slot.kind)).toEqual(["files", "sep", "item", "item", "sep", "item"]);
    // Só abertos ou só fixados: um único separador (depois do botão Arquivos).
    expect(buildDockSlots([item("r1"), item("r2")]).filter(slot => slot.kind === "sep")).toHaveLength(1);
    expect(buildDockSlots([item("p1", { pinned: true })]).filter(slot => slot.kind === "sep")).toHaveLength(1);
  });

  it("calcula largura e altura da janela como o backend", () => {
    expect(dockReserveHeight(48)).toBe(72);
    expect(dockWindowHeight(48, false)).toBe(100);
    expect(dockWindowHeight(48, true)).toBe(129);
    const slots = buildDockSlots([item("a"), item("b")]);
    const plain = computeDockLayout(slots, 48, false);
    // 3 ícones + 1 separador + 3 vãos de 6px + 2 × 10px de borda.
    expect(plain.pillWidth).toBe(3 * 48 + DOCK_SEPARATOR_WIDTH + 3 * 6 + 20);
    expect(plain.width).toBe(plain.pillWidth + 24);
    const magnified = computeDockLayout(slots, 48, true);
    expect(magnified.width).toBeGreaterThan(plain.width);
    expect(magnified.reserve).toBe(72);
  });

  it("centros ficam simétricos em torno do centro da pílula", () => {
    const slots = buildDockSlots([item("a")]);
    const centers = slotCenters(slots, 48);
    expect(centers[0]).toBeCloseTo(-centers[centers.length - 1], 6);
  });
});

describe("ampliação no hover", () => {
  it("escala máxima sob o ponteiro e 1 fora do raio", () => {
    expect(magnifyScale(0, 48)).toBeCloseTo(DOCK_MAX_SCALE, 6);
    expect(magnifyScale(48 * 2.4, 48)).toBe(1);
    expect(magnifyScale(10_000, 48)).toBe(1);
    expect(magnifyScale(Number.NaN, 48)).toBe(1);
    expect(magnifyScale(24, 48)).toBeGreaterThan(1);
    expect(magnifyScale(24, 48)).toBeLessThan(DOCK_MAX_SCALE);
  });

  it("sem ponteiro ou com ampliação desligada mantém o tamanho base", () => {
    const slots = buildDockSlots([item("a"), item("b")]);
    const base = magnifiedSizes(slots, 48, null, true);
    expect(base).toEqual([48, DOCK_SEPARATOR_WIDTH, 48, 48]);
    expect(magnifiedSizes(slots, 48, 0, false)).toEqual(base);
  });

  it("amplia o ícone mais próximo do ponteiro", () => {
    const slots = buildDockSlots([item("a"), item("b"), item("c")]);
    const centers = slotCenters(slots, 48);
    const sizes = magnifiedSizes(slots, 48, centers[3], true);
    expect(sizes[3]).toBe(Math.round(48 * DOCK_MAX_SCALE));
    expect(sizes[3]).toBeGreaterThan(sizes[2]);
    expect(sizes[2]).toBeGreaterThan(48);
    expect(sizes[1]).toBe(DOCK_SEPARATOR_WIDTH);
  });
});

describe("ícones e indicadores", () => {
  it("pede só os ícones que faltam, sem repetir", () => {
    const items = [item("a"), item("b"), item("c", { iconId: null }), item("d", { iconId: "a" })];
    expect(missingIconIds(items, { b: null }, new Set(["x"]))).toEqual(["a"]);
    expect(missingIconIds(items, {}, new Set(["a"]))).toEqual(["b"]);
  });

  it("ícone de reserva é estável e usa a inicial", () => {
    expect(fallbackTile("firefox")).toEqual(fallbackTile("firefox"));
    expect(fallbackTile(" dolphin ").letter).toBe("D");
    expect(fallbackTile("").letter).toBe("?");
  });

  it("limita os pontos de execução a três", () => {
    expect(runningDots(0)).toBe(0);
    expect(runningDots(2)).toBe(2);
    expect(runningDots(9)).toBe(3);
  });
});
