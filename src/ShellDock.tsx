import { invoke } from "@tauri-apps/api/core";
import { Folder } from "lucide-react";
import {
  Fragment,
  type MouseEvent,
  type PointerEvent as ReactPointerEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  applyDockOrder,
  buildDockSlots,
  DOCK_DRAG_THRESHOLD,
  reorderDockWidgets,
  dockDropIndex,
  moveDockItem,
  sameDockOrder,
  computeDockLayout,
  DOCK_PILL_PAD,
  dockPillWidth,
  fallbackTile,
  formatTrashBytes,
  type LaunchBounce,
  magnifiedSizes,
  missingIconIds,
  parseShellDockSnapshot,
  runningDots,
  sameShellDockSnapshot,
  settleLaunchBounces,
  type DockWidgetId,
  type DockWidgetsData,
  type ShellDockItem,
  type ShellDockSnapshot,
  visibleDockWidgets,
} from "./shellDockModel";
import { DockWidget, useDockWidgetsData } from "./ShellDockWidgets";
import "./ShellDock.css";

const POLL_MS = 500;
const ignore = () => undefined;
/** Falha de IPC vira texto visível: o erro real do backend quando é string. */
const errorText = (error: unknown) => (typeof error === "string" && error ? error : "Falha ao ler a Dock.");
const MENU_ITEM_HEIGHT = 32;
const MENU_PAD = 6;
const MENU_WIDTH = 220;
const MENU_GAP = 6;
const MENU_LEAVE_MS = 500;
const MENU_SEPARATOR_HEIGHT = 9;
/** Prefixo das chaves de menu dos widgets (não colide com chaves de app). */
const WIDGET_MENU_PREFIX = "widget:";
/** Widgets cujo clique abre um popup do `tray-flyout` com o mesmo nome. */
type DockPopupWidget = Extract<DockWidgetId, "media" | "quotas" | "github" | "clock">;

interface DockMenuEntry {
  label: string;
  action: string;
  /** `app`: ação nativa do `.desktop`; `dock`: abrir, fixar, fechar. */
  group?: string;
}

interface DockMenu {
  key: string;
  x: number;
  entries: DockMenuEntry[];
}

/** Menu de contexto de um widget; esvaziar a Lixeira pede confirmação em seguida. */
function widgetMenuEntries(widget: DockWidgetId, data: DockWidgetsData): DockMenuEntry[] {
  const remove: DockMenuEntry = { label: "Remover widget da Dock", action: "hide", group: "dock" };
  switch (widget) {
    case "media":
      return [
        { label: data.media?.isPlaying ? "Pausar" : "Reproduzir", action: "media:play_pause", group: "app" },
        { label: "Próxima faixa", action: "media:next", group: "app" },
        { label: "Faixa anterior", action: "media:previous", group: "app" },
        remove,
      ];
    case "system":
      return [{ label: "Abrir Desempenho", action: "system:open", group: "app" }, remove];
    case "quotas":
      return [
        { label: "Ver cotas", action: "quotas:open", group: "app" },
        { label: "Abrir Cotas de IA no Pulse", action: "quotas:module", group: "app" },
        remove,
      ];
    case "github":
      return [
        { label: "Ver PRs e revisões", action: "github:open", group: "app" },
        { label: "Abrir PRs no navegador", action: "github:web", group: "app" },
        remove,
      ];
    case "clock":
      return [{ label: "Abrir calendário", action: "clock:open", group: "app" }, remove];
    case "downloads":
      return [{ label: "Abrir Downloads", action: "downloads:open", group: "app" }, remove];
    case "trash": {
      const entries: DockMenuEntry[] = [{ label: "Abrir Lixeira", action: "trash:open", group: "app" }];
      // Lixeira vazia (ou sem leitura) não oferece esvaziar.
      if ((data.trashItems ?? 0) > 0) entries.push({ label: "Esvaziar Lixeira…", action: "trash:confirm", group: "app" });
      entries.push(remove);
      return entries;
    }
  }
}

/** Confirmação explícita antes de apagar: mostra a contagem e o tamanho reais. */
function trashConfirmEntries(data: DockWidgetsData): DockMenuEntry[] {
  const items = data.trashItems ?? 0;
  const size = data.trashBytes != null ? ` (${formatTrashBytes(data.trashBytes)})` : "";
  return [
    { label: `Apagar ${items} ${items === 1 ? "item" : "itens"}${size} de vez`, action: "trash:empty", group: "app" },
    { label: "Cancelar", action: "cancel", group: "dock" },
  ];
}

/** Índices das entradas que abrem um grupo novo (recebem separador acima). */
function menuSeparators(entries: readonly DockMenuEntry[]): Set<number> {
  const out = new Set<number>();
  entries.forEach((entry, index) => {
    if (index > 0 && (entry.group ?? "dock") !== (entries[index - 1].group ?? "dock")) out.add(index);
  });
  return out;
}

function menuHeight(entries: readonly DockMenuEntry[]): number {
  return (
    entries.length * MENU_ITEM_HEIGHT + menuSeparators(entries).size * MENU_SEPARATOR_HEIGHT + 2 * MENU_PAD + MENU_GAP
  );
}

function useDockSnapshot(): [ShellDockSnapshot | null, () => void, string | null] {
  const [snapshot, setSnapshot] = useState<ShellDockSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const disposed = useRef(false);

  const refresh = useCallback(() => {
    // As ações do menu agendam uma releitura que pode vencer depois da desmontagem.
    if (disposed.current) return;
    invoke<unknown>("get_shell_dock_snapshot")
      .then(value => {
        if (disposed.current) return;
        const next = parseShellDockSnapshot(value);
        setSnapshot(prev => (sameShellDockSnapshot(prev, next) ? prev : next));
        setError(null);
      })
      .catch(cause => {
        if (!disposed.current) setError(errorText(cause));
      });
  }, []);

  useEffect(() => {
    disposed.current = false;
    let timer = 0;
    const loop = () => {
      refresh();
      timer = window.setTimeout(loop, POLL_MS);
    };
    loop();
    return () => {
      disposed.current = true;
      window.clearTimeout(timer);
    };
  }, [refresh]);

  return [snapshot, refresh, error];
}

function useDockIcons(items: readonly ShellDockItem[]): Record<string, string | null> {
  const [icons, setIcons] = useState<Record<string, string | null>>({});
  const requested = useRef(new Set<string>());

  useEffect(() => {
    const ids = missingIconIds(items, icons, requested.current);
    if (ids.length === 0) return;
    ids.forEach(id => requested.current.add(id));
    invoke<Record<string, string | null>>("get_shell_dock_icons", { ids })
      .then(found => setIcons(prev => ({ ...prev, ...Object.fromEntries(ids.map(id => [id, found[id] ?? null])) })))
      .catch(() => setIcons(prev => ({ ...prev, ...Object.fromEntries(ids.map(id => [id, null])) })));
  }, [items, icons]);

  return icons;
}

function DockIcon({ item, src, size }: { item: ShellDockItem; src: string | null | undefined; size: number }) {
  // `undefined` = o ícone ainda está sendo buscado: reserva o espaço sem piscar a inicial.
  if (src === undefined) {
    return <span className="shell-dock-icon" aria-hidden="true" />;
  }
  if (src) {
    return <img className="shell-dock-icon" src={src} alt="" draggable={false} width={size} height={size} />;
  }
  const tile = fallbackTile(item.name);
  return (
    <span
      className="shell-dock-icon shell-dock-fallback"
      style={{ background: `hsl(${tile.hue} 45% 42%)`, fontSize: Math.round(size * 0.46) }}
      aria-hidden="true"
    >
      {tile.letter}
    </span>
  );
}

/** Arrasto de um ícone ou widget: começa pendente e vira arrasto depois do limiar. */
interface DockDrag {
  key: string;
  pointerId: number;
  startX: number;
  active: boolean;
  /** Preenchido quando o arrastado é um widget (`key` é o id dele). */
  widget?: DockWidgetId;
}

/** Quanto tempo a ordem arrastada vale sem o snapshot confirmá-la. */
const PENDING_ORDER_MS = 3000;

/** Dock do Pulse Shell renderizada em webview (Linux). */
export function ShellDock() {
  const [snapshot, refresh, snapshotError] = useDockSnapshot();
  // Ordem local: durante o arrasto (prévia) e logo depois de soltar, até o snapshot trazê-la.
  const [order, setOrder] = useState<{ keys: string[]; until: number } | null>(null);
  const [draggingKey, setDraggingKey] = useState<string | null>(null);
  const drag = useRef<DockDrag | null>(null);
  const suppressClick = useRef(false);
  const stopDragListeners = useRef<() => void>(ignore);
  const latestItems = useRef<ShellDockItem[]>([]);
  const latestSnapshotItems = useRef<ShellDockItem[]>([]);
  useEffect(() => () => stopDragListeners.current(), []);
  const items = useMemo(
    () => applyDockOrder(snapshot?.items ?? [], order?.keys ?? null),
    [snapshot, order],
  );
  const icons = useDockIcons(items);

  // A ordem pendente some quando o snapshot já a reflete ou quando o prazo vence.
  useEffect(() => {
    if (!order || draggingKey) return undefined;
    const snapshotItems = snapshot?.items ?? [];
    if (sameDockOrder(snapshotItems, order.keys)) {
      setOrder(null);
      return undefined;
    }
    const timer = window.setTimeout(() => setOrder(null), Math.max(0, order.until - Date.now()));
    return () => window.clearTimeout(timer);
  }, [order, snapshot, draggingKey]);
  const [pointerX, setPointerX] = useState<number | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const lastLayout = useRef("");
  const [menu, setMenu] = useState<DockMenu | null>(null);
  const menuLeaveTimer = useRef(0);
  const inputMode = useRef("");

  // Mesma ideia da ordem dos ícones, para os widgets.
  const [widgetOrder, setWidgetOrder] = useState<{ ids: DockWidgetId[]; until: number } | null>(null);
  const enabledWidgets = useMemo(() => widgetOrder?.ids ?? snapshot?.widgets ?? [], [snapshot, widgetOrder]);
  useEffect(() => {
    if (!widgetOrder || draggingKey) return undefined;
    if (snapshot?.widgets.join() === widgetOrder.ids.join()) {
      setWidgetOrder(null);
      return undefined;
    }
    const timer = window.setTimeout(() => setWidgetOrder(null), Math.max(0, widgetOrder.until - Date.now()));
    return () => window.clearTimeout(timer);
  }, [widgetOrder, snapshot, draggingKey]);
  const latestWidgets = useRef<DockWidgetId[]>([]);
  const [widgetsData, acceptWidgetsData] = useDockWidgetsData(enabledWidgets);
  const widgets = useMemo(() => visibleDockWidgets(enabledWidgets, widgetsData), [enabledWidgets, widgetsData]);
  const [launching, setLaunching] = useState<Record<string, LaunchBounce>>({});

  const iconSize = snapshot?.iconSize ?? 48;
  const magnification = snapshot?.magnification ?? true;
  const slots = useMemo(() => buildDockSlots(items, widgets), [items, widgets]);
  const baseLayout = useMemo(() => computeDockLayout(slots, iconSize, magnification), [slots, iconSize, magnification]);
  // O menu abre dentro da própria janela, acima da folga da ampliação: a janela cresce para cima.
  const layout = useMemo(
    () =>
      menu
        ? {
            ...baseLayout,
            width: Math.max(baseLayout.width, MENU_WIDTH + 2 * MENU_PAD),
            height: baseLayout.height + menuHeight(menu.entries),
          }
        : baseLayout,
    [baseLayout, menu],
  );
  // Com o menu aberto a ampliação congela (como no macOS): o ícone ampliado e o rótulo
  // não sobem por cima do menu.
  const sizes = magnifiedSizes(slots, iconSize, menu ? null : pointerX, magnification);
  // Como no Windows: a pílula alarga para os lados com o zoom e mantém a altura;
  // o ícone ampliado sobe acima da moldura. A janela já nasce com a folga lateral.
  const pillWidth = Math.min(dockPillWidth(slots, sizes, iconSize), layout.width);
  const separators = useMemo(() => (menu ? menuSeparators(menu.entries) : new Set<number>()), [menu]);

  // O tamanho da janela acompanha o conteúdo; só reenvia quando muda.
  useEffect(() => {
    if (!snapshot) return;
    const key = `${layout.width}x${layout.height}x${layout.reserve}x${layout.pillWidth}x${menu ? 1 : 0}`;
    if (key === lastLayout.current) return;
    lastLayout.current = key;
    inputMode.current = menu ? "full" : "pill";
    void invoke("shell_dock_set_layout", {
      width: layout.width,
      height: layout.height,
      reserve: layout.reserve,
      pillWidth: layout.pillWidth,
      menuOpen: menu != null,
    }).catch(() => {
      lastLayout.current = "";
    });
  }, [layout, snapshot, menu]);

  // Só a região visível recebe cliques; o resto da janela (transparente) deixa passar.
  const setInput = useCallback((mode: "pill" | "expanded") => {
    // O backend também volta à pílula sozinho; por isso `expanded` é sempre reenviado.
    if (inputMode.current === "full" || (mode === "pill" && inputMode.current === "pill")) return;
    inputMode.current = mode;
    void invoke("shell_dock_set_input", { mode }).catch(() => {
      inputMode.current = "";
    });
  }, []);

  const closeMenu = useCallback(() => {
    window.clearTimeout(menuLeaveTimer.current);
    setMenu(null);
  }, []);

  useEffect(() => {
    if (!menu) return undefined;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeMenu();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [menu, closeMenu]);

  useEffect(() => () => window.clearTimeout(menuLeaveTimer.current), []);

  // O pulo acaba quando a janela nova aparece (snapshot) ou no tempo limite.
  useEffect(() => {
    if (Object.keys(launching).length === 0) return undefined;
    const settle = () =>
      setLaunching(prev => {
        const next = settleLaunchBounces(prev, items, Date.now());
        return Object.keys(next).length === Object.keys(prev).length ? prev : next;
      });
    settle();
    const timer = window.setInterval(settle, 500);
    return () => window.clearInterval(timer);
  }, [launching, items]);

  const openMenu = (item: ShellDockItem, event: MouseEvent<HTMLElement>) => {
    const stage = stageRef.current;
    const rect = stage?.getBoundingClientRect();
    const clickX = rect ? event.clientX - rect.left : 0;
    invoke<DockMenuEntry[]>("shell_dock_context_menu", { key: item.key })
      .then(entries => {
        if (!Array.isArray(entries) || entries.length === 0) return;
        setMenu({ key: item.key, x: clickX, entries });
      })
      .catch(ignore);
  };

  const stageX = (event: MouseEvent<HTMLElement>) => {
    const rect = stageRef.current?.getBoundingClientRect();
    return rect ? event.clientX - rect.left : 0;
  };

  const openWidgetMenu = (widget: DockWidgetId, event: MouseEvent<HTMLElement>) => {
    setMenu({ key: `${WIDGET_MENU_PREFIX}${widget}`, x: stageX(event), entries: widgetMenuEntries(widget, widgetsData) });
  };

  const widgetAction = (action: string) => {
    void invoke<unknown>("shell_dock_widget_action", { action })
      .then(acceptWidgetsData)
      .catch(ignore);
  };

  // Popup próprio acima do widget (centro e topo da pílula, px CSS na janela).
  const togglePopup = (mode: DockPopupWidget, element: HTMLElement) => {
    const stage = stageRef.current?.getBoundingClientRect();
    const rect = element.getBoundingClientRect();
    const anchorX = rect.left + rect.width / 2 - (stage?.left ?? 0);
    const anchorTop = rect.top - DOCK_PILL_PAD - (stage?.top ?? 0);
    void invoke("shell_dock_toggle_popup", { mode, anchorX, anchorTop }).catch(ignore);
  };

  const activateWidget = (widget: DockWidgetId, element: HTMLElement) => {
    if (suppressClick.current) return;
    closeMenu();
    switch (widget) {
      case "media":
      case "quotas":
      case "github":
      case "clock":
        togglePopup(widget, element);
        break;
      case "system":
        widgetAction("system:open");
        break;
      case "downloads":
        widgetAction("downloads:open");
        break;
      case "trash":
        widgetAction("trash:open");
        break;
    }
  };

  const runWidgetMenuAction = (widget: DockWidgetId, action: string) => {
    if (action === "trash:confirm") {
      // Troca o menu pela confirmação, no mesmo lugar.
      setMenu(prev => (prev ? { ...prev, entries: trashConfirmEntries(widgetsData) } : prev));
      return;
    }
    closeMenu();
    if (action === "cancel") return;
    if (action === "hide") {
      void invoke("update_dock_settings", {
        patch: { dockWidgets: enabledWidgets.filter(id => id !== widget) },
      })
        .catch(ignore)
        .finally(() => window.setTimeout(refresh, 150));
      return;
    }
    if (action === "clock:open" || action === "quotas:open" || action === "github:open") {
      const mode = action.slice(0, action.indexOf(":")) as DockPopupWidget;
      const slot = stageRef.current?.querySelector<HTMLElement>(`[data-widget="${mode}"]`);
      if (slot) togglePopup(mode, slot);
      return;
    }
    if (action.startsWith("media:")) {
      const media = widgetsData.media;
      if (!media) return;
      void invoke("shell_media_command", { playerId: media.id, action: action.slice(6), positionMs: null })
        .catch(ignore)
        .finally(() => widgetAction("refresh"));
      return;
    }
    widgetAction(action);
  };

  const runMenuAction = (key: string, action: string) => {
    if (key.startsWith(WIDGET_MENU_PREFIX)) {
      runWidgetMenuAction(key.slice(WIDGET_MENU_PREFIX.length) as DockWidgetId, action);
      return;
    }
    closeMenu();
    void invoke("shell_dock_menu_action", { key, action })
      .catch(ignore)
      .finally(() => window.setTimeout(refresh, 300));
  };

  // Os ouvintes do arrasto ficam em `window` (mover o ícone no DOM durante a prévia
  // soltaria uma captura de ponteiro): leem a lista atual por ref.
  latestItems.current = items;
  latestSnapshotItems.current = snapshot?.items ?? [];
  latestWidgets.current = enabledWidgets;

  const startDrag = (key: string, event: ReactPointerEvent<HTMLElement>, widget?: DockWidgetId) => {
    if (event.button !== 0 || !event.isPrimary) return;
    stopDragListeners.current();
    drag.current = { key, widget, pointerId: event.pointerId, startX: event.clientX, active: false };
    const onMove = (e: PointerEvent) => moveDrag(e);
    const onUp = (e: PointerEvent) => endDrag(e, true);
    const onCancel = (e: PointerEvent) => endDrag(e, false);
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    stopDragListeners.current = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      stopDragListeners.current = ignore;
    };
  };

  const moveDrag = (event: PointerEvent) => {
    const current = drag.current;
    if (!current || current.pointerId !== event.pointerId) return;
    if (!current.active) {
      if (Math.abs(event.clientX - current.startX) < DOCK_DRAG_THRESHOLD) return;
      current.active = true;
      closeMenu();
      setPointerX(null);
      setDraggingKey(current.key);
    }
    if (current.widget) {
      moveWidgetDrag(current.widget, event.clientX);
      return;
    }
    const items = latestItems.current;
    const dragged = items.find(item => item.key === current.key);
    const stage = stageRef.current;
    if (!dragged || !stage) return;
    // Centros dos outros ícones do mesmo grupo, na ordem exibida.
    const centers = Array.from(stage.querySelectorAll<HTMLElement>("[data-dock-key]"))
      .filter(
        element =>
          element.dataset.dockKey !== current.key && element.dataset.dockPinned === String(dragged.pinned),
      )
      .map(element => {
        const rect = element.getBoundingClientRect();
        return rect.left + rect.width / 2;
      });
    const next = moveDockItem(items, current.key, dockDropIndex(centers, event.clientX));
    if (!sameDockOrder(items, next.map(item => item.key))) {
      const keys = next.map(item => item.key);
      // Atualiza a ref já: outro `pointermove` pode chegar antes do próximo render.
      latestItems.current = next;
      setOrder({ keys, until: Number.MAX_SAFE_INTEGER });
    }
  };

  const moveWidgetDrag = (dragged: DockWidgetId, pointer: number) => {
    const others = Array.from(stageRef.current?.querySelectorAll<HTMLElement>("[data-widget]") ?? []).filter(
      element => element.dataset.widget !== dragged,
    );
    const centers = others.map(element => {
      const rect = element.getBoundingClientRect();
      return rect.left + rect.width / 2;
    });
    const ids = others.map(element => element.dataset.widget as DockWidgetId);
    const next = reorderDockWidgets(latestWidgets.current, dragged, ids, dockDropIndex(centers, pointer));
    if (next.join() === latestWidgets.current.join()) return;
    latestWidgets.current = next;
    setWidgetOrder({ ids: next, until: Number.MAX_SAFE_INTEGER });
  };

  const endWidgetDrag = (commit: boolean) => {
    const ids = latestWidgets.current;
    if (!commit || ids.join() === snapshot?.widgets.join()) {
      setWidgetOrder(null);
      return;
    }
    setWidgetOrder({ ids, until: Date.now() + PENDING_ORDER_MS });
    void invoke("update_dock_settings", { patch: { dockWidgets: ids } })
      .catch(() => setWidgetOrder(null))
      .finally(() => window.setTimeout(refresh, 150));
  };

  const endDrag = (event: PointerEvent, commit: boolean) => {
    const current = drag.current;
    if (!current || current.pointerId !== event.pointerId) return;
    drag.current = null;
    stopDragListeners.current();
    if (!current.active) return;
    // O `click` que vem logo após soltar não deve abrir/ativar o app.
    suppressClick.current = true;
    window.setTimeout(() => {
      suppressClick.current = false;
    }, 0);
    setDraggingKey(null);
    if (current.widget) {
      endWidgetDrag(commit);
      return;
    }
    const keys = latestItems.current.map(item => item.key);
    const original = latestSnapshotItems.current;
    if (!commit || sameDockOrder(original, keys)) {
      setOrder(null);
      return;
    }
    setOrder({ keys, until: Date.now() + PENDING_ORDER_MS });
    void invoke("shell_dock_reorder", { keys })
      .catch(() => setOrder(null))
      .finally(() => window.setTimeout(refresh, 150));
  };

  const handleMove = (event: MouseEvent<HTMLDivElement>) => {
    if (draggingKey) return;
    const stage = stageRef.current;
    if (!stage) return;
    const rect = stage.getBoundingClientRect();
    setPointerX(event.clientX - (rect.left + rect.width / 2));
  };

  const activate = (item: ShellDockItem) => {
    // App sem janela: clicar abre e o ícone pula até a janela aparecer.
    if (item.windowCount === 0) {
      if (launching[item.key]) return;
      setLaunching(prev => ({ ...prev, [item.key]: { startedAt: Date.now(), windowsAtStart: 0 } }));
    }
    void invoke("shell_dock_activate", { key: item.key })
      .catch(ignore)
      .finally(() => window.setTimeout(refresh, 200));
  };

  const theme = snapshot?.theme ?? "light";

  return (
    <div
      ref={stageRef}
      className={`shell-dock${menu ? " has-menu" : ""}`}
      data-theme={theme}
      role="toolbar"
      aria-label="Dock do Pulse"
      onMouseMove={handleMove}
      onMouseLeave={() => {
        setPointerX(null);
        setInput("pill");
        if (menu) {
          window.clearTimeout(menuLeaveTimer.current);
          menuLeaveTimer.current = window.setTimeout(closeMenu, MENU_LEAVE_MS);
        }
      }}
      onMouseEnter={() => window.clearTimeout(menuLeaveTimer.current)}
      onMouseDown={event => {
        // Clique na área transparente fora do menu fecha o menu.
        if (menu && event.target === event.currentTarget) closeMenu();
      }}
      onContextMenu={event => event.preventDefault()}
      style={{ ["--dock-icon" as string]: `${iconSize}px` }}
    >
      {menu && (
        <div
          className="shell-dock-menu"
          role="menu"
          aria-label="Ações do aplicativo"
          style={{
            width: MENU_WIDTH,
            bottom: baseLayout.reserve + MENU_GAP,
            left: Math.min(Math.max(menu.x - MENU_WIDTH / 2, MENU_PAD), layout.width - MENU_WIDTH - MENU_PAD),
          }}
        >
          {menu.entries.map((entry, index) => (
            <Fragment key={entry.action}>
              {separators.has(index) && <hr className="shell-dock-menu-separator" aria-hidden="true" />}
              <button
                type="button"
                role="menuitem"
                className="shell-dock-menu-item"
                title={entry.label}
                onClick={() => runMenuAction(menu.key, entry.action)}
              >
                {entry.label}
              </button>
            </Fragment>
          ))}
        </div>
      )}
      <div
        className="shell-dock-pill"
        style={{ width: pillWidth }}
        onMouseEnter={() => setInput("expanded")}
      >
        {snapshot == null && snapshotError && (
          <p className="shell-dock-error" role="alert" title={snapshotError}>
            Dock indisponível
          </p>
        )}
        <div className="shell-dock-track">
          {slots.map((slot, slotIndex) => {
            if (slot.kind === "sep") {
              return <span key={`sep-${slotIndex}`} className="shell-dock-separator" aria-hidden="true" />;
            }
            const size = sizes[slotIndex];
            if (slot.kind === "widget") {
              return (
                <DockWidget
                  key={`widget-${slot.widget}`}
                  widget={slot.widget}
                  data={widgetsData}
                  width={size}
                  height={iconSize}
                  onActivate={activateWidget}
                  onMenu={openWidgetMenu}
                  dragging={draggingKey === slot.widget}
                  onDragStart={(widget, event) => startDrag(widget, event, widget)}
                />
              );
            }
            if (slot.kind === "files") {
              return (
                <button
                  key="files"
                  type="button"
                  className="shell-dock-item"
                  style={{ width: size, height: size }}
                  aria-label="Abrir Pulse Arquivos"
                  onClick={() => void invoke("show_files_window", { initialPath: null }).catch(ignore)}
                >
                  <span className="shell-dock-label">Arquivos</span>
                  <span className="shell-dock-icon shell-dock-files">
                    <Folder size={Math.round(size * 0.55)} aria-hidden="true" />
                  </span>
                </button>
              );
            }
            const item = items[slot.index];
            return (
              <button
                key={item.key}
                type="button"
                className={`shell-dock-item${item.minimized ? " is-minimized" : ""}${item.active ? " is-active" : ""}${launching[item.key] ? " is-launching" : ""}${draggingKey === item.key ? " is-dragging" : ""}`}
                aria-busy={launching[item.key] ? true : undefined}
                style={{ width: size, height: size }}
                aria-label={item.name}
                data-running={item.running ? "true" : "false"}
                data-dock-key={item.key}
                data-dock-pinned={item.pinned ? "true" : "false"}
                onPointerDown={event => startDrag(item.key, event)}
                onClick={() => {
                  if (suppressClick.current) return;
                  closeMenu();
                  activate(item);
                }}
                onContextMenu={event => {
                  event.preventDefault();
                  openMenu(item, event);
                }}
              >
                <span className="shell-dock-label">{item.title}</span>
                <DockIcon item={item} src={item.iconId ? icons[item.iconId] : null} size={size} />
                {item.running && (
                  <span className="shell-dock-dots" aria-hidden="true">
                    {Array.from({ length: runningDots(item.windowCount) }, (_, dot) => (
                      <i key={dot} />
                    ))}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
