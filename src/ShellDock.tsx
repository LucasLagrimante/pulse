import { invoke } from "@tauri-apps/api/core";
import { Folder } from "lucide-react";
import { Fragment, type MouseEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  buildDockSlots,
  computeDockLayout,
  fallbackTile,
  magnifiedSizes,
  missingIconIds,
  parseShellDockSnapshot,
  runningDots,
  sameShellDockSnapshot,
  type ShellDockItem,
  type ShellDockSnapshot,
} from "./shellDockModel";
import "./ShellDock.css";

const POLL_MS = 500;
const ignore = () => undefined;
const MENU_ITEM_HEIGHT = 32;
const MENU_PAD = 6;
const MENU_WIDTH = 220;
const MENU_GAP = 6;
const MENU_LEAVE_MS = 500;
const MENU_SEPARATOR_HEIGHT = 9;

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

function useDockSnapshot(): [ShellDockSnapshot | null, () => void] {
  const [snapshot, setSnapshot] = useState<ShellDockSnapshot | null>(null);
  const disposed = useRef(false);

  const refresh = useCallback(() => {
    invoke<unknown>("get_shell_dock_snapshot")
      .then(value => {
        if (disposed.current) return;
        const next = parseShellDockSnapshot(value);
        setSnapshot(prev => (sameShellDockSnapshot(prev, next) ? prev : next));
      })
      .catch(ignore);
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

  return [snapshot, refresh];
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

/** Dock do Pulse Shell renderizada em webview (Linux). */
export function ShellDock() {
  const [snapshot, refresh] = useDockSnapshot();
  const items = useMemo(() => snapshot?.items ?? [], [snapshot]);
  const icons = useDockIcons(items);
  const [pointerX, setPointerX] = useState<number | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const lastLayout = useRef("");
  const [menu, setMenu] = useState<DockMenu | null>(null);
  const menuLeaveTimer = useRef(0);
  const inputMode = useRef("");

  const iconSize = snapshot?.iconSize ?? 48;
  const magnification = snapshot?.magnification ?? true;
  const slots = useMemo(() => buildDockSlots(items), [items]);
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

  const runMenuAction = (key: string, action: string) => {
    closeMenu();
    void invoke("shell_dock_menu_action", { key, action })
      .catch(ignore)
      .finally(() => window.setTimeout(refresh, 300));
  };

  const handleMove = (event: MouseEvent<HTMLDivElement>) => {
    const stage = stageRef.current;
    if (!stage) return;
    const rect = stage.getBoundingClientRect();
    setPointerX(event.clientX - (rect.left + rect.width / 2));
  };

  const activate = (item: ShellDockItem) => {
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
        style={{ width: layout.pillWidth }}
        onMouseEnter={() => setInput("expanded")}
      >
        <div className="shell-dock-track">
          {slots.map((slot, slotIndex) => {
            if (slot.kind === "sep") {
              return <span key={`sep-${slotIndex}`} className="shell-dock-separator" aria-hidden="true" />;
            }
            const size = sizes[slotIndex];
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
                className={`shell-dock-item${item.minimized ? " is-minimized" : ""}${item.active ? " is-active" : ""}`}
                style={{ width: size, height: size }}
                aria-label={item.name}
                data-running={item.running ? "true" : "false"}
                onClick={() => {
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
