import {
  FolderOpen,
  Globe,
  GripVertical,
  HardDrive,
  Network,
  Pin,
  PinOff,
  RefreshCw,
  Server,
} from "lucide-react";
import { useState } from "react";
import type {
  DragEvent as ReactDragEvent,
  KeyboardEvent as ReactKeyboardEvent,
} from "react";

import { QuickFolderIcon } from "./icons";
import {
  NETWORK_ROOT,
  formatExplorerSize,
  movePinByOffset,
  pathsEqual,
  reorderPinsList,
} from "./model";
import type {
  NetworkLocation,
  NetworkOverview,
  PinnedFolder,
  QuickAccessData,
} from "./types";

const PIN_DRAG_MIME = "application/x-pulse-pin";

type DropPosition = "before" | "after";

type Props = {
  quickAccess: QuickAccessData | null;
  network: NetworkOverview | null;
  networkLoading: boolean;
  currentPath: string;
  onNavigate: (path: string) => void;
  onTogglePin: (path: string) => void;
  onReorderPins?: (orderedPins: PinnedFolder[], previousPins: PinnedFolder[]) => void;
  onPinAt?: (path: string, index?: number) => void;
  getDraggingFolderPath?: () => string | null;
  onRefreshNetwork: () => void;
};

function NetworkIcon({ kind }: { kind: NetworkLocation["kind"] }) {
  if (kind === "host") return <Server size={14} aria-hidden="true" />;
  if (kind === "share") return <FolderOpen size={14} aria-hidden="true" />;
  return <Network size={14} aria-hidden="true" />;
}

export function ExplorerSidebar({
  quickAccess,
  network,
  networkLoading,
  currentPath,
  onNavigate,
  onTogglePin,
  onReorderPins,
  onPinAt,
  getDraggingFolderPath,
  onRefreshNetwork,
}: Props) {
  const [draggedPinPath, setDraggedPinPath] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<{
    path: string;
    position: DropPosition;
  } | null>(null);
  const [sectionDropActive, setSectionDropActive] = useState(false);

  const pins = quickAccess?.pins ?? [];
  const locations = network?.locations ?? [];
  const hosts = locations.filter(l => l.kind === "host");
  const mounted = locations.filter(l => l.kind !== "host");
  const showNetworkRoot = network?.discoveryAvailable === true;

  const resetPinDrag = () => {
    setDraggedPinPath(null);
    setDropTarget(null);
    setSectionDropActive(false);
  };

  const resolveIncomingPinPath = (e: ReactDragEvent): string | null => {
    if (draggedPinPath) return draggedPinPath;
    const fromData = e.dataTransfer?.getData(PIN_DRAG_MIME);
    return fromData && fromData.trim() !== "" ? fromData : null;
  };

  const hasPinOrFolderPayload = (e: ReactDragEvent): boolean => {
    if (draggedPinPath) return true;
    if (getDraggingFolderPath?.()) return true;
    return Array.from(e.dataTransfer?.types ?? []).includes(PIN_DRAG_MIME);
  };

  const handlePinDragStart = (e: ReactDragEvent, pin: PinnedFolder) => {
    setDraggedPinPath(pin.path);
    setDropTarget(null);
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData(PIN_DRAG_MIME, pin.path);
      e.dataTransfer.setData("text/plain", pin.path);
    }
  };

  const handlePinDragOver = (e: ReactDragEvent<HTMLDivElement>, targetPin: PinnedFolder) => {
    if (!hasPinOrFolderPayload(e)) return;
    if (draggedPinPath && pathsEqual(draggedPinPath, targetPin.path)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.dataTransfer) {
      e.dataTransfer.dropEffect = draggedPinPath ? "move" : "copy";
    }
    const rect = e.currentTarget.getBoundingClientRect();
    const position: DropPosition = e.clientY - rect.top < rect.height / 2 ? "before" : "after";
    setSectionDropActive(false);
    setDropTarget(prev =>
      prev && pathsEqual(prev.path, targetPin.path) && prev.position === position
        ? prev
        : { path: targetPin.path, position },
    );
  };

  const handlePinDrop = (e: ReactDragEvent, targetPin: PinnedFolder, targetIndex: number) => {
    e.preventDefault();
    e.stopPropagation();
    const position: DropPosition =
      dropTarget && pathsEqual(dropTarget.path, targetPin.path) ? dropTarget.position : "before";

    const incomingPin = resolveIncomingPinPath(e);
    if (incomingPin && onReorderPins) {
      const next = reorderPinsList(pins, incomingPin, targetPin.path, position);
      if (next !== pins) {
        onReorderPins(next, pins);
      }
      resetPinDrag();
      return;
    }

    const folderPath = getDraggingFolderPath?.();
    if (folderPath && onPinAt) {
      const insertIdx = position === "after" ? targetIndex + 1 : targetIndex;
      onPinAt(folderPath, insertIdx);
    }
    resetPinDrag();
  };

  const handleSectionDragOver = (e: ReactDragEvent) => {
    if (!hasPinOrFolderPayload(e)) return;
    e.preventDefault();
    if (e.dataTransfer) {
      e.dataTransfer.dropEffect = draggedPinPath ? "move" : "copy";
    }
    setSectionDropActive(true);
    setDropTarget(null);
  };

  const handleSectionDrop = (e: ReactDragEvent) => {
    if (!hasPinOrFolderPayload(e)) return;
    e.preventDefault();
    const incomingPin = resolveIncomingPinPath(e);
    if (incomingPin && onReorderPins && pins.length > 1) {
      const lastPin = pins[pins.length - 1];
      if (!pathsEqual(incomingPin, lastPin.path)) {
        const next = reorderPinsList(pins, incomingPin, lastPin.path, "after");
        if (next !== pins) {
          onReorderPins(next, pins);
        }
      }
      resetPinDrag();
      return;
    }
    const folderPath = getDraggingFolderPath?.();
    if (folderPath && onPinAt) {
      onPinAt(folderPath);
    }
    resetPinDrag();
  };

  const handlePinKeyDown = (e: ReactKeyboardEvent, pin: PinnedFolder) => {
    if (!e.altKey || !onReorderPins) return;
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      const delta = e.key === "ArrowUp" ? -1 : 1;
      const next = movePinByOffset(pins, pin.path, delta);
      if (next !== pins) {
        onReorderPins(next, pins);
      }
    }
  };

  return (
        <aside className="fe-sidebar" aria-label="Acesso rápido e unidades">
          <div className="fe-side-section">
            <h3 className="fe-side-title">Acesso Rápido</h3>
            {(quickAccess?.userFolders ?? []).map(folder => {
              const active = pathsEqual(currentPath, folder.path);
              return (
                <button
                  key={folder.id}
                  type="button"
                  className={`fe-side-item${active ? " is-active" : ""}`}
                  title={folder.path}
                  onClick={() => onNavigate(folder.path)}
                >
                  <QuickFolderIcon id={folder.id} />
                  <span className="fe-side-item-label">{folder.name}</span>
                </button>
              );
            })}
          </div>

          <div
            className={`fe-side-section fe-pins-section${sectionDropActive ? " is-drop-target" : ""}`}
            onDragOver={handleSectionDragOver}
            onDragLeave={e => {
              if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                setSectionDropActive(false);
                setDropTarget(null);
              }
            }}
            onDrop={handleSectionDrop}
          >
            <h3 className="fe-side-title">Fixados</h3>
            {!quickAccess || pins.length === 0 ? (
              <p className="fe-side-empty">Nenhuma pasta fixada ainda.</p>
            ) : (
              pins.map((pin, idx) => {
                const active = pathsEqual(currentPath, pin.path);
                const isDragging = draggedPinPath != null && pathsEqual(draggedPinPath, pin.path);
                const dropPos =
                  dropTarget && pathsEqual(dropTarget.path, pin.path) ? dropTarget.position : null;
                return (
                  <div
                    key={pin.path}
                    draggable
                    className={`fe-pin-row${isDragging ? " is-dragging" : ""}${
                      dropPos === "before"
                        ? " is-drop-before"
                        : dropPos === "after"
                          ? " is-drop-after"
                          : ""
                    }`}
                    onDragStart={e => handlePinDragStart(e, pin)}
                    onDragOver={e => handlePinDragOver(e, pin)}
                    onDrop={e => handlePinDrop(e, pin, idx)}
                    onDragEnd={resetPinDrag}
                  >
                    <span className="fe-pin-grip" aria-hidden="true" title="Arraste para reordenar">
                      <GripVertical size={12} />
                    </span>
                    <button
                      type="button"
                      className={`fe-side-item${active ? " is-active" : ""}`}
                      title={`${pin.path} — arraste ou use Alt+↑/↓ para reordenar`}
                      onClick={() => onNavigate(pin.path)}
                      onKeyDown={e => handlePinKeyDown(e, pin)}
                    >
                      <Pin size={14} aria-hidden="true" />
                      <span className="fe-side-item-label">{pin.name}</span>
                    </button>
                    <button
                      type="button"
                      className="fe-pin-remove"
                      aria-label={`Desafixar ${pin.name}`}
                      title={`Desafixar ${pin.name}`}
                      onClick={() => void onTogglePin(pin.path)}
                    >
                      <PinOff size={13} aria-hidden="true" />
                    </button>
                  </div>
                );
              })
            )}
          </div>

          <div className="fe-side-section">
            <h3 className="fe-side-title">Unidades</h3>
            {(quickAccess?.drives ?? []).map(drive => {
              const active = pathsEqual(currentPath, drive.path);
              const hasCapacity =
                drive.totalBytes != null &&
                drive.freeBytes != null &&
                drive.totalBytes > 0 &&
                drive.freeBytes <= drive.totalBytes;
              const usedPercent = hasCapacity
                ? Math.round(((drive.totalBytes! - drive.freeBytes!) / drive.totalBytes!) * 100)
                : null;
              return (
                <button
                  key={drive.path}
                  type="button"
                  className={`fe-drive-card${active ? " is-active" : ""}`}
                  title={drive.path}
                  onClick={() => onNavigate(drive.path)}
                >
                  <div className="fe-drive-head">
                    <HardDrive size={14} aria-hidden="true" />
                    <span>{drive.label}</span>
                  </div>
                  {usedPercent != null && (
                    <div className="fe-drive-bar" aria-hidden="true">
                      <div
                        className={`fe-drive-fill${usedPercent >= 90 ? " is-high" : ""}`}
                        style={{ width: `${Math.min(100, Math.max(2, usedPercent))}%` }}
                      />
                    </div>
                  )}
                  <span className="fe-drive-meta">
                    {hasCapacity
                      ? `${formatExplorerSize(drive.freeBytes)} livres de ${formatExplorerSize(drive.totalBytes)}`
                      : "Capacidade indisponível"}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="fe-side-section" aria-busy={networkLoading}>
            <div className="fe-side-title-row">
              <h3 className="fe-side-title">Rede</h3>
              <button
                type="button"
                className="fe-side-refresh"
                aria-label="Procurar servidores na rede novamente"
                title="Procurar servidores na rede novamente"
                disabled={networkLoading}
                onClick={onRefreshNetwork}
              >
                <RefreshCw size={12} className={networkLoading ? "fe-spin" : undefined} aria-hidden="true" />
              </button>
            </div>

            {showNetworkRoot && (
              <button
                type="button"
                className={`fe-side-item${pathsEqual(currentPath, NETWORK_ROOT) ? " is-active" : ""}`}
                title="Servidores anunciados na rede local (SMB)"
                onClick={() => onNavigate(NETWORK_ROOT)}
              >
                <Globe size={14} aria-hidden="true" />
                <span className="fe-side-item-label">Rede local</span>
              </button>
            )}

            {[...hosts, ...mounted].map(location => {
              const active =
                pathsEqual(currentPath, location.path) ||
                (location.kind !== "host" && currentPath.startsWith(location.path));
              return (
                <button
                  key={`${location.kind}:${location.path}`}
                  type="button"
                  className={`fe-side-item fe-net-item${location.kind === "host" ? " is-host" : ""}${active ? " is-active" : ""}`}
                  title={location.detail ? `${location.label} — ${location.detail}` : location.label}
                  onClick={() => onNavigate(location.path)}
                >
                  <NetworkIcon kind={location.kind} />
                  <span className="fe-net-text">
                    <span className="fe-side-item-label">{location.label}</span>
                    {location.detail && <span className="fe-net-detail">{location.detail}</span>}
                  </span>
                </button>
              );
            })}

            {networkLoading && locations.length === 0 && (
              <p className="fe-side-empty">Procurando servidores na rede…</p>
            )}
            {!networkLoading && network && locations.length === 0 && network.discoveryAvailable && (
              <p className="fe-side-empty">Nenhum servidor anunciado na rede local.</p>
            )}
            {!networkLoading && network && !network.discoveryAvailable && network.unavailableReason && (
              <p className="fe-side-empty">{network.unavailableReason}</p>
            )}
          </div>
        </aside>
  );
}
