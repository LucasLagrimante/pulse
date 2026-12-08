import { FolderOpen, Globe, HardDrive, Network, Pin, PinOff, RefreshCw, Server } from "lucide-react";

import { QuickFolderIcon } from "./icons";
import { NETWORK_ROOT, formatExplorerSize, pathsEqual } from "./model";
import type { NetworkLocation, NetworkOverview, QuickAccessData } from "./types";

type Props = {
  quickAccess: QuickAccessData | null;
  network: NetworkOverview | null;
  networkLoading: boolean;
  currentPath: string;
  onNavigate: (path: string) => void;
  onTogglePin: (path: string) => void;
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
  onRefreshNetwork,
}: Props) {
  const locations = network?.locations ?? [];
  const hosts = locations.filter(l => l.kind === "host");
  const mounted = locations.filter(l => l.kind !== "host");
  const showNetworkRoot = network?.discoveryAvailable === true;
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
