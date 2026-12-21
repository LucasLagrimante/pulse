// Painéis de sistema do popup da Barra Superior: rede (NetworkManager no Linux,
// GetIfTable2/netsh/Configurações no Windows) e brilho da tela interna (Linux).
import { invoke } from "@tauri-apps/api/core";
import { EthernetPort, Lock, RefreshCw, Settings, ShieldCheck, Signal, SlidersHorizontal, Sun, Wifi, WifiLow, WifiOff, type LucideIcon } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import "./ShellSystemPanels.css";

export type ShellNetworkConnection = { name: string; kind: string; device: string; primary: boolean };
export type ShellWifiNetwork = { ssid: string; signal: number | null; secure: boolean; active: boolean; known: boolean };
export type ShellNetworkStatus = {
  available: boolean;
  unavailableReason: string | null;
  connections: ShellNetworkConnection[];
  wifiHardware: boolean;
  wifiEnabled: boolean | null;
  networks: ShellWifiNetwork[];
  canOpenSettings: boolean;
  canOpenWifiSettings: boolean;
  canOpenWiredSettings: boolean;
  canOpenAdapterOptions: boolean;
};

const POLL_MS = 8000;
const VISIBLE_NETWORKS = 6;

const str = (v: unknown) => (typeof v === "string" ? v : "");
const rec = (v: unknown): Record<string, unknown>[] =>
  Array.isArray(v) ? v.filter((x): x is Record<string, unknown> => x != null && typeof x === "object") : [];

/** Valida a resposta de `get_shell_network_status`; itens malformados caem fora. */
export function parseShellNetworkStatus(value: unknown): ShellNetworkStatus | null {
  const raw = value as Record<string, unknown> | null;
  if (raw == null || typeof raw !== "object") return null;
  return {
    available: raw.available === true,
    unavailableReason: str(raw.unavailableReason) || null,
    connections: rec(raw.connections)
      .filter(c => str(c.name) !== "")
      .map(c => ({ name: str(c.name), kind: str(c.kind), device: str(c.device), primary: c.primary === true })),
    wifiHardware: raw.wifiHardware === true,
    wifiEnabled: typeof raw.wifiEnabled === "boolean" ? raw.wifiEnabled : null,
    networks: rec(raw.networks)
      .filter(n => str(n.ssid) !== "")
      .map(n => ({
        ssid: str(n.ssid),
        signal: typeof n.signal === "number" && Number.isFinite(n.signal) ? n.signal : null,
        secure: n.secure === true,
        active: n.active === true,
        known: n.known === true,
      })),
    canOpenSettings: raw.canOpenSettings === true,
    canOpenWifiSettings: raw.canOpenWifiSettings === true,
    canOpenWiredSettings: raw.canOpenWiredSettings === true,
    canOpenAdapterOptions: raw.canOpenAdapterOptions === true,
  };
}

function connectionIcon(kind: string): LucideIcon {
  if (kind === "wifi") return Wifi;
  if (kind === "ethernet") return EthernetPort;
  if (kind === "vpn") return ShieldCheck;
  return Signal;
}

export function connectionKindLabel(kind: string): string {
  switch (kind) {
    case "wifi":
      return "Wi-Fi";
    case "ethernet":
      return "Cabo";
    case "vpn":
      return "VPN";
    case "mobile":
      return "Rede móvel";
    default:
      return "Rede";
  }
}

const errorText = (error: unknown) => (typeof error === "string" ? error : "Operação recusada pelo sistema.");

export function ShellNetworkPanel({ isForeground }: { isForeground: boolean | null }) {
  const [status, setStatus] = useState<ShellNetworkStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [showAll, setShowAll] = useState(false);
  const disposed = useRef(false);

  const load = useCallback((rescan = false) => {
    return invoke<unknown>("get_shell_network_status", { rescan })
      .then(value => {
        if (disposed.current) return;
        setStatus(parseShellNetworkStatus(value));
        setLoadError(null);
      })
      .catch(error => {
        // Falha de leitura não pode ficar em "Lendo conexões…": mostra o motivo.
        if (!disposed.current) setLoadError(errorText(error));
      });
  }, []);

  useEffect(() => {
    disposed.current = false;
    return () => {
      disposed.current = true;
    };
  }, []);

  useEffect(() => {
    if (isForeground === false) return undefined;
    void load();
    const timer = window.setInterval(() => void load(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [isForeground, load]);

  const run = (key: string, action: () => Promise<unknown>, success?: string) => {
    setBusy(key);
    setMessage(null);
    action()
      .then(() => {
        if (success) setMessage({ text: success, error: false });
      })
      .catch(error => setMessage({ text: errorText(error), error: true }))
      .finally(() => {
        setBusy(null);
        void load();
      });
  };

  const connect = (network: ShellWifiNetwork) => {
    if (network.active) return;
    if (!network.known && network.secure) {
      setMessage({ text: `Digite a senha de "${network.ssid}" na janela do sistema.`, error: false });
    }
    run(`wifi:${network.ssid}`, () => invoke("shell_network_connect", { ssid: network.ssid }), `Conectado em "${network.ssid}".`);
  };

  const openSettings = (section?: "status" | "wifi" | "ethernet" | "adapter") => {
    const call = section
      ? invoke("shell_open_network_settings", { section })
      : invoke("shell_open_network_settings");
    void call.catch(error => setMessage({ text: errorText(error), error: true }));
  };

  if (status == null) {
    return (
      <section className="shell-net" aria-label="Rede">
        {loadError ? (
          <p className="shell-net-muted" role="alert">{loadError}</p>
        ) : (
          <p className="shell-net-muted">Lendo conexões…</p>
        )}
      </section>
    );
  }

  const networks = showAll ? status.networks : status.networks.slice(0, VISIBLE_NETWORKS);

  return (
    <section className="shell-net" aria-label="Rede">
      {!status.available ? (
        <p className="shell-net-muted">{status.unavailableReason ?? "Conexões indisponíveis."}</p>
      ) : (
        <>
          <div className="flyout-section-title"><span>CONEXÕES ATIVAS</span></div>
          {status.connections.length === 0 ? (
            <p className="shell-net-muted">Sem conexão de rede.</p>
          ) : (
            <ul className="shell-net-list">
              {status.connections.map(connection => {
                const Icon = connectionIcon(connection.kind);
                return (
                  <li key={`${connection.device}:${connection.name}`} className="shell-net-row is-static">
                    <Icon size={14} aria-hidden="true" />
                    <span className="shell-net-name">
                      <strong>{connection.name}</strong>
                      <small>{connectionKindLabel(connection.kind)} · {connection.device}</small>
                    </span>
                    {connection.primary && <span className="shell-net-badge" title="O tráfego sai por esta conexão">principal</span>}
                  </li>
                );
              })}
            </ul>
          )}

          {status.wifiHardware && (
            <>
              <div className="flyout-section-title shell-net-wifi-title">
                <span>WI-FI</span>
                <span className="shell-net-title-actions">
                  {status.wifiEnabled === true && (
                    <button
                      type="button"
                      className="shell-net-icon-btn"
                      title="Procurar redes"
                      aria-label="Procurar redes Wi-Fi"
                      disabled={busy != null}
                      onClick={() => run("rescan", () => load(true))}
                    >
                      <RefreshCw size={12} aria-hidden="true" className={busy === "rescan" ? "is-spinning" : undefined} />
                    </button>
                  )}
                  <button
                    type="button"
                    className={`shell-net-switch${status.wifiEnabled ? " is-on" : ""}`}
                    role="switch"
                    aria-checked={status.wifiEnabled === true}
                    aria-label="Wi-Fi ligado"
                    disabled={busy != null || status.wifiEnabled == null}
                    onClick={() => run("radio", () => invoke("shell_network_set_wifi", { enabled: status.wifiEnabled !== true }))}
                  >
                    <span />
                  </button>
                </span>
              </div>
              {status.wifiEnabled === false ? (
                <p className="shell-net-muted"><WifiOff size={12} aria-hidden="true" /> Wi-Fi desligado.</p>
              ) : networks.length === 0 ? (
                <p className="shell-net-muted">Nenhuma rede encontrada.</p>
              ) : (
                <ul className="shell-net-list">
                  {networks.map(network => {
                    const Icon = network.signal != null && network.signal < 40 ? WifiLow : Wifi;
                    const key = `wifi:${network.ssid}`;
                    return (
                      <li key={network.ssid}>
                        <button
                          type="button"
                          className={`shell-net-row${network.active ? " is-active" : ""}`}
                          disabled={busy != null || network.active}
                          title={network.active ? "Conectado" : network.known ? "Conectar (rede salva)" : "Conectar"}
                          onClick={() => connect(network)}
                        >
                          <Icon size={14} aria-hidden="true" />
                          <span className="shell-net-name">
                            <strong>{network.ssid}</strong>
                            <small>
                              {network.signal != null ? `${network.signal}%` : "sinal indisponível"}
                              {network.known ? " · salva" : ""}
                            </small>
                          </span>
                          {busy === key ? (
                            <RefreshCw size={12} aria-hidden="true" className="is-spinning" />
                          ) : network.active ? (
                            <span className="shell-net-badge">conectado</span>
                          ) : (
                            network.secure && <Lock size={12} aria-hidden="true" />
                          )}
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
              {status.wifiEnabled === true && status.networks.length > VISIBLE_NETWORKS && (
                <button type="button" className="shell-net-link" onClick={() => setShowAll(v => !v)}>
                  {showAll ? "Mostrar menos" : `Mostrar todas (${status.networks.length})`}
                </button>
              )}
            </>
          )}
        </>
      )}

      {message && (
        <p className={`shell-net-message${message.error ? " is-error" : ""}`} role={message.error ? "alert" : "status"}>
          {message.text}
        </p>
      )}

      {(status.canOpenWifiSettings || status.canOpenWiredSettings || status.canOpenAdapterOptions) ? (
        <div className="shell-net-actions" role="group" aria-label="Atalhos de configuração de rede">
          {status.canOpenWifiSettings && (
            <button type="button" className="shell-net-settings" onClick={() => openSettings("wifi")}>
              <Wifi size={13} aria-hidden="true" />
              Wi-Fi
            </button>
          )}
          {status.canOpenWiredSettings && (
            <button type="button" className="shell-net-settings" onClick={() => openSettings("ethernet")}>
              <EthernetPort size={13} aria-hidden="true" />
              Rede cabeada
            </button>
          )}
          {status.canOpenAdapterOptions && (
            <button type="button" className="shell-net-settings shell-net-action-wide" onClick={() => openSettings("adapter")}>
              <SlidersHorizontal size={13} aria-hidden="true" />
              Opções avançadas do adaptador
            </button>
          )}
          {status.canOpenSettings && (
            <button type="button" className="shell-net-settings shell-net-action-wide" onClick={() => openSettings("status")}>
              <Settings size={13} aria-hidden="true" />
              Configurações de rede
            </button>
          )}
        </div>
      ) : (
        status.canOpenSettings && (
          <button type="button" className="shell-net-settings" onClick={() => openSettings()}>
            <Settings size={13} aria-hidden="true" />
            Configurações de rede
          </button>
        )
      )}
    </section>
  );
}

/** Painel de brilho: arrasto aplica com pequeno atraso para não inundar o logind. */
export function ShellBrightnessPanel({ isForeground }: { isForeground: boolean | null }) {
  const [percent, setPercent] = useState<number | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef(0);
  const dragging = useRef(false);

  useEffect(() => {
    if (isForeground === false) return undefined;
    const read = () => {
      if (dragging.current) return;
      invoke<unknown>("get_shell_brightness")
        .then(value => setPercent(typeof value === "number" && Number.isFinite(value) ? value : null))
        .catch(() => setPercent(null))
        .finally(() => setLoaded(true));
    };
    read();
    const timer = window.setInterval(read, 3000);
    return () => window.clearInterval(timer);
  }, [isForeground]);

  useEffect(() => () => window.clearTimeout(pending.current), []);

  const apply = (next: number) => {
    setPercent(next);
    window.clearTimeout(pending.current);
    pending.current = window.setTimeout(() => {
      invoke<number>("shell_set_brightness", { percent: next })
        .then(() => setError(null))
        .catch(err => setError(errorText(err)));
    }, 80);
  };

  return (
    <section className="shell-brightness" aria-label="Brilho da tela">
      {percent == null ? (
        <p className="shell-net-muted">{loaded ? "Nenhuma tela interna com brilho ajustável (tampa fechada ou monitor externo)." : "Lendo brilho…"}</p>
      ) : (
        <label className="shell-brightness-row">
          <Sun size={16} aria-hidden="true" />
          <input
            type="range"
            min={1}
            max={100}
            step={1}
            value={Math.round(percent)}
            aria-label="Brilho da tela"
            onPointerDown={() => {
              dragging.current = true;
            }}
            onPointerUp={() => {
              dragging.current = false;
            }}
            onChange={event => apply(Number(event.currentTarget.value))}
          />
          <span className="shell-brightness-value">{Math.round(percent)}%</span>
        </label>
      )}
      {error && <p className="shell-net-message is-error" role="alert">{error}</p>}
    </section>
  );
}
