import { describe, expect, it } from "vitest";
import {
  DOCK_MAX_SCALE,
  DOCK_SEPARATOR_WIDTH,
  applyDockOrder,
  buildDockSlots,
  dockDropIndex,
  moveDockItem,
  sameDockOrder,
  computeDockLayout,
  countLabel,
  dockReserveHeight,
  dockWindowHeight,
  fallbackTile,
  dockPillWidth,
  magnifiedSizes,
  magnifyScale,
  missingIconIds,
  parseShellDockSnapshot,
  runningDots,
  sameShellDockSnapshot,
  slotCenters,
  EMPTY_DOCK_WIDGETS_DATA,
  LAUNCH_BOUNCE_TIMEOUT_MS,
  formatDockClock,
  parseDockWidgetsData,
  percentLabel,
  settleLaunchBounces,
  trashLabel,
  visibleDockWidgets,
  type DockSlot,
  type ShellDockItem,
  parseDockWidgets,
  reorderDockWidgets,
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

describe("widgets da Dock", () => {
  it("lê só ids válidos, sem repetir e na ordem salva", () => {
    const parsed = parseShellDockSnapshot({ widgets: ["trash", "clock", "x", "trash", "media"] });
    expect(parsed.widgets).toEqual(["trash", "clock", "media"]);
    expect(parseShellDockSnapshot({}).widgets).toEqual([]);
  });

  it("põe os widgets depois de um separador, sem ampliação, e alarga a pílula", () => {
    const slots = buildDockSlots([item("a")], ["system", "trash"]);
    expect(slots.slice(-3)).toEqual([
      { kind: "sep" },
      { kind: "widget", widget: "system" },
      { kind: "widget", widget: "trash" },
    ]);
    const sizes = magnifiedSizes(slots, 48, 0, true);
    expect(sizes.slice(-2)).toEqual([Math.round(48 * 1.45), 48]);
    const without = computeDockLayout(buildDockSlots([item("a")]), 48, true);
    const withWidgets = computeDockLayout(slots, 48, true);
    expect(withWidgets.pillWidth).toBeGreaterThan(without.pillWidth);
  });

  it("nunca mostra 0% inventado: sem leitura vira travessão", () => {
    expect(percentLabel(null)).toBe("—");
    expect(percentLabel(Number.NaN)).toBe("—");
    expect(percentLabel(42.4)).toBe("42%");
    const data = parseDockWidgetsData({ cpuPercent: "x", ramPercent: 50, trashItems: null });
    expect(data.cpuPercent).toBeNull();
    expect(data.ramPercent).toBe(50);
    expect(data.trashItems).toBeNull();
  });

  it("lê cotas e GitHub sem trocar ausência por zero", () => {
    const data = parseDockWidgetsData({
      quotas: {
        rows: [
          { gauge: { name: "Claude 5h", value: "12%", remainingPercent: 12 }, severity: 1 },
          { gauge: { name: "OpenRou", value: "$4.20", remainingPercent: null }, severity: 0 },
          { gauge: null },
        ],
        tooltip: "Claude 5h 12%",
      },
      github: { openPrs: null, reviewRequests: 3, severity: 1, tooltip: "x" },
    });
    expect(data.quotas?.rows.map(r => r.remainingPercent)).toEqual([12, null]);
    expect(countLabel(data.github?.openPrs ?? null)).toBe("—");
    expect(countLabel(data.github?.reviewRequests ?? null)).toBe("3");
    expect(countLabel(0)).toBe("0");
    expect(countLabel(120)).toBe("99+");
    expect(parseDockWidgetsData({}).github).toBeNull();
  });

  it("esconde o tocador sem player ativo", () => {
    expect(visibleDockWidgets(["media", "clock"], EMPTY_DOCK_WIDGETS_DATA)).toEqual(["clock"]);
    const data = parseDockWidgetsData({ media: { id: "p", title: "Faixa", isPlaying: false } });
    expect(visibleDockWidgets(["media", "clock"], data)).toEqual(["media", "clock"]);
  });

  it("formata relógio e Lixeira em pt-BR", () => {
    expect(formatDockClock(new Date(2026, 11, 14, 9, 5))).toEqual({ time: "09:05", date: "seg, 14 dez" });
    expect(trashLabel(null, null)).toBe("Lixeira");
    expect(trashLabel(0, 0)).toBe("Lixeira vazia");
    expect(trashLabel(3, 1536)).toBe("Lixeira · 3 itens (1,5 KB)");
  });
});

describe("settleLaunchBounces", () => {
  const start = { startedAt: 1000, windowsAtStart: 0 };

  it("continua pulando enquanto o app não abriu janela", () => {
    const next = settleLaunchBounces({ a: start }, [item("a", { windowCount: 0 })], 2000);
    expect(next).toEqual({ a: start });
  });

  it("para quando a janela aparece, quando o item some ou no tempo limite", () => {
    expect(settleLaunchBounces({ a: start }, [item("a", { windowCount: 1 })], 2000)).toEqual({});
    expect(settleLaunchBounces({ a: start }, [], 2000)).toEqual({});
    expect(
      settleLaunchBounces({ a: start }, [item("a", { windowCount: 0 })], 1000 + LAUNCH_BOUNCE_TIMEOUT_MS),
    ).toEqual({});
  });
});

describe("dockPillWidth", () => {
  it("sem ponteiro, é a mesma largura de repouso de computeDockLayout", () => {
    const slots = buildDockSlots([item("a"), item("b")], ["clock", "trash"]);
    const rest = magnifiedSizes(slots, 48, null, true);
    expect(dockPillWidth(slots, rest, 48)).toBe(computeDockLayout(slots, 48, true).pillWidth);
  });

  it("cresce para os lados só pelo que os ícones ampliaram", () => {
    const slots: DockSlot[] = [
      { kind: "files" },
      { kind: "item", index: 0 },
      { kind: "item", index: 1 },
    ];
    const rest = dockPillWidth(slots, [48, 48, 48], 48);
    expect(dockPillWidth(slots, [48, 77, 52], 48)).toBe(rest + 29 + 4);
    expect(dockPillWidth([], [], 48)).toBe(20);
  });

  it("cabe na folga lateral da janela no zoom máximo", () => {
    const slots = buildDockSlots([item("a"), item("b"), item("c"), item("d"), item("e")], ["clock"]);
    const layout = computeDockLayout(slots, 48, true);
    const centers = slotCenters(slots, 48);
    centers.forEach(center => {
      expect(dockPillWidth(slots, magnifiedSizes(slots, 48, center, true), 48)).toBeLessThanOrEqual(layout.width);
    });
  });
});

describe("reordenar arrastando", () => {
  const list = [
    item("a", { pinned: true }),
    item("b", { pinned: true }),
    item("c", { pinned: true }),
    item("x"),
    item("y"),
  ];
  const keys = (items: readonly ShellDockItem[]) => items.map(i => i.key);

  it("move um fixado dentro do grupo dos fixados", () => {
    expect(keys(moveDockItem(list, "a", 2))).toEqual(["b", "c", "a", "x", "y"]);
    expect(keys(moveDockItem(list, "c", 0))).toEqual(["c", "a", "b", "x", "y"]);
    // Índice além do grupo fica no fim do grupo, nunca entre os abertos.
    expect(keys(moveDockItem(list, "a", 9))).toEqual(["b", "c", "a", "x", "y"]);
  });

  it("move um aberto só entre os abertos", () => {
    expect(keys(moveDockItem(list, "y", 0))).toEqual(["a", "b", "c", "y", "x"]);
    expect(keys(moveDockItem(list, "x", -3))).toEqual(["a", "b", "c", "x", "y"]);
    expect(keys(moveDockItem(list, "nada", 0))).toEqual(keys(list));
  });

  it("destino conta só os outros centros à esquerda do ponteiro", () => {
    expect(dockDropIndex([10, 60, 110], 5)).toBe(0);
    expect(dockDropIndex([10, 60, 110], 70)).toBe(2);
    expect(dockDropIndex([10, 60, 110], 500)).toBe(3);
  });

  it("aplica a ordem pendente sem misturar fixados e abertos", () => {
    expect(keys(applyDockOrder(list, ["y", "c", "x", "a"]))).toEqual(["c", "a", "b", "y", "x"]);
    expect(keys(applyDockOrder(list, null))).toEqual(keys(list));
    expect(sameDockOrder(list, ["a", "b", "c", "x", "y"])).toBe(true);
    expect(sameDockOrder(list, ["a", "b", "c", "y", "x"])).toBe(false);
  });
});

describe("reorderDockWidgets", () => {
  it("move entre os visíveis sem tirar o tocador oculto do lugar", () => {
    const order = parseDockWidgets(["clock", "media", "trash", "clock", "x", "system"]);
    expect(order).toEqual(["clock", "media", "trash", "system"]);
    expect(reorderDockWidgets(order, "clock", ["trash", "system"], 1)).toEqual(["media", "trash", "clock", "system"]);
    expect(reorderDockWidgets(order, "clock", ["trash", "system"], 2)).toEqual(["media", "trash", "system", "clock"]);
    expect(reorderDockWidgets(order, "clock", [], 0)).toEqual(order);
  });
});
