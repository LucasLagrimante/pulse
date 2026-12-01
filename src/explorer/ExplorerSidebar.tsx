import { HardDrive, Pin, PinOff } from "lucide-react";

import { QuickFolderIcon } from "./icons";
import { formatExplorerSize, pathsEqual } from "./model";
import type { QuickAccessData } from "./types";

type Props = {
  quickAccess: QuickAccessData | null;
  currentPath: string;
  onNavigate: (path: string) => void;
  onTogglePin: (path: string) => void;
};

export function ExplorerSidebar({ quickAccess, currentPath, onNavigate, onTogglePin }: Props) {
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

          <div className="fe-side-section">
            <h3 className="fe-side-title">Fixados</h3>
            {!quickAccess || quickAccess.pins.length === 0 ? (
              <p className="fe-side-empty">Nenhuma pasta fixada ainda.</p>
            ) : (
              quickAccess.pins.map(pin => {
                const active = pathsEqual(currentPath, pin.path);
                return (
                  <div key={pin.path} className="fe-pin-row">
                    <button
                      type="button"
                      className={`fe-side-item${active ? " is-active" : ""}`}
                      title={pin.path}
                      onClick={() => onNavigate(pin.path)}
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
        </aside>
  );
}
