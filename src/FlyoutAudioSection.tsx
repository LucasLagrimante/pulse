/** Seção de áudio do flyout: dispositivos padrão, mixer de volume e portas dev.
 *
 *  O JSX foi movido verbatim de `TrayFlyout.tsx` (mesmos nomes, mesma estrutura);
 *  o estado e os handlers continuam no shell e entram por props explícitas.
 */
import { invoke } from "@tauri-apps/api/core";
import {
  sanitizeMixerLevel,
  type AudioDevicesApi,
  type DevPortsApi,
  type MixerPanelApi,
} from "./flyoutMedia";
import type { PlatformCopy } from "./platform";

export function MixerSpeakerIcon({ muted }: { muted: boolean }) {
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M2 6v4h3l4 3V3L5 6H2z" fill="currentColor" />
      {muted ? (
        <path d="M11 6l4 4M15 6l-4 4" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
      ) : (
        <path d="M11.5 5.5a3.5 3.5 0 010 5M13.2 3.8a6 6 0 010 8.4" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
      )}
    </svg>
  );
}

export interface FlyoutAudioSectionProps {
  pc: PlatformCopy;
  showDevPortsSub: boolean;
  mixerOutputId: string | null;
  audioDevices: AudioDevicesApi["audioDevices"];
  audioBusy: AudioDevicesApi["audioBusy"];
  audioError: AudioDevicesApi["audioError"];
  changeAudioDevice: AudioDevicesApi["changeAudioDevice"];
  mixer: MixerPanelApi["mixer"];
  mixerLoading: MixerPanelApi["mixerLoading"];
  mixerError: MixerPanelApi["mixerError"];
  mixerBusy: MixerPanelApi["mixerBusy"];
  masterLevel: MixerPanelApi["masterLevel"];
  mixerAppCount: MixerPanelApi["mixerAppCount"];
  loadMixer: MixerPanelApi["loadMixer"];
  toggleMixer: MixerPanelApi["toggleMixer"];
  handleAppVolumeSlider: MixerPanelApi["handleAppVolumeSlider"];
  handleAppMuteToggle: MixerPanelApi["handleAppMuteToggle"];
  handleMasterVolumeSlider: MixerPanelApi["handleMasterVolumeSlider"];
  handleMasterMuteToggle: MixerPanelApi["handleMasterMuteToggle"];
  mixerOpen: boolean;
  legacyAudioError: string;
  setLegacyAudioError: (value: string) => void;
  devPorts: DevPortsApi["devPorts"];
  devPortsLoading: DevPortsApi["devPortsLoading"];
  devPortsError: DevPortsApi["devPortsError"];
  devPortsOpen: boolean;
  devPortCount: DevPortsApi["devPortCount"];
  killingPortId: DevPortsApi["killingPortId"];
  copiedPortId: DevPortsApi["copiedPortId"];
  loadDevPorts: DevPortsApi["loadDevPorts"];
  toggleDevPorts: DevPortsApi["toggleDevPorts"];
  handleCopyPortUrl: DevPortsApi["handleCopyPortUrl"];
  handleOpenPortUrl: DevPortsApi["handleOpenPortUrl"];
  handleKillDevPort: DevPortsApi["handleKillDevPort"];
}

export function FlyoutAudioSection({
  pc,
  showDevPortsSub,
  mixerOutputId,
  audioDevices,
  audioBusy,
  audioError,
  changeAudioDevice,
  mixer,
  mixerLoading,
  mixerError,
  mixerBusy,
  masterLevel,
  mixerAppCount,
  loadMixer,
  toggleMixer,
  handleAppVolumeSlider,
  handleAppMuteToggle,
  handleMasterVolumeSlider,
  handleMasterMuteToggle,
  mixerOpen,
  legacyAudioError,
  setLegacyAudioError,
  devPorts,
  devPortsLoading,
  devPortsError,
  devPortsOpen,
  devPortCount,
  killingPortId,
  copiedPortId,
  loadDevPorts,
  toggleDevPorts,
  handleCopyPortUrl,
  handleOpenPortUrl,
  handleKillDevPort,
}: FlyoutAudioSectionProps) {
  return (
        <section className="flyout-audio" aria-labelledby="flyout-audio-title">
          <div className="flyout-section-title">
            <span id="flyout-audio-title">{pc.flyoutAudio}</span>
            <small>PADRÕES</small>
          </div>
          {audioDevices?.unavailableReason ? (
            <p className="flyout-audio-unavailable" role="status">{audioDevices.unavailableReason}</p>
          ) : (
            <div className="flyout-audio-grid">
              <label className="flyout-audio-field">
                <span>SAÍDA PADRÃO</span>
                <select
                  aria-label="Dispositivo de saída padrão"
                  value={audioDevices?.outputDefaultId || ""}
                  disabled={!audioDevices || audioDevices.output.length === 0 || audioBusy != null}
                  onChange={event => void changeAudioDevice("output", event.target.value)}
                >
                  {!audioDevices && <option value="">Consultando dispositivos…</option>}
                  {audioDevices?.output.length === 0 && <option value="">Nenhuma saída disponível</option>}
                  {audioDevices?.output.map(device => <option value={device.id} key={device.id}>{device.name}</option>)}
                </select>
              </label>
              <label className="flyout-audio-field">
                <span>ENTRADA PADRÃO</span>
                <select
                  aria-label="Dispositivo de entrada padrão"
                  value={audioDevices?.inputDefaultId || ""}
                  disabled={!audioDevices || audioDevices.input.length === 0 || audioBusy != null}
                  onChange={event => void changeAudioDevice("input", event.target.value)}
                >
                  {!audioDevices && <option value="">Consultando dispositivos…</option>}
                  {audioDevices?.input.length === 0 && <option value="">Nenhuma entrada disponível</option>}
                  {audioDevices?.input.map(device => <option value={device.id} key={device.id}>{device.name}</option>)}
                </select>
              </label>
            </div>
          )}
          {audioBusy && <p className="flyout-audio-status" role="status">Aplicando dispositivo de {audioBusy === "input" ? "entrada" : "saída"}…</p>}
          {audioError && <p className="flyout-audio-error" role="alert">{audioError}</p>}
          <div className="flyout-mixer">
            <button
              type="button"
              className="flyout-mixer-toggle"
              aria-expanded={mixerOpen}
              aria-controls="flyout-volume-mixer"
              onClick={toggleMixer}
            >
              <span className="flyout-mixer-chevron" aria-hidden="true">{mixerOpen ? "▾" : "▸"}</span>
              VOLUME MIXER
              {mixerOpen && mixerAppCount > 0 && (
                <small>{mixerAppCount} {mixerAppCount === 1 ? "APP" : "APPS"}</small>
              )}
            </button>
            {mixerOpen && (
              <div className="flyout-mixer-body" id="flyout-volume-mixer">
                {mixerLoading && !mixer ? (
                  <p className="flyout-audio-status" role="status">Consultando apps com áudio…</p>
                ) : mixerError ? (
                  <p className="flyout-audio-error" role="alert">{mixerError}</p>
                ) : mixer?.unavailableReason ? (
                  <p className="flyout-audio-unavailable" role="status">{mixer.unavailableReason}</p>
                ) : (
                  <>
                    {masterLevel != null && (
                      <div className="flyout-mixer-row flyout-mixer-master">
                        <div className="flyout-mixer-head">
                          <span className="flyout-mixer-name" title={mixer?.deviceName ?? "Saída atual"}>VOLUME GERAL</span>
                          <span className="flyout-mixer-pct">{Math.round(masterLevel * 100)}%</span>
                        </div>
                        <div className="flyout-mixer-controls">
                          <button
                            type="button"
                            className="flyout-mixer-mute"
                            aria-pressed={mixer?.masterMuted ?? false}
                            aria-label={`${mixer?.masterMuted ? "Ativar som da saída " : "Silenciar saída "}${mixer?.deviceName ?? "atual"}`}
                            disabled={mixerBusy != null}
                            onClick={handleMasterMuteToggle}
                          >
                            <MixerSpeakerIcon muted={mixer?.masterMuted ?? false} />
                          </button>
                          <input
                            type="range"
                            min={0}
                            max={100}
                            step={1}
                            value={Math.round(masterLevel * 100)}
                            aria-label={`Volume geral da saída ${mixer?.deviceName ?? "atual"}`}
                            disabled={mixerBusy != null}
                            onChange={event => handleMasterVolumeSlider(Number(event.target.value))}
                          />
                        </div>
                      </div>
                    )}
                    {mixer && mixerAppCount > 0 ? (
                      <ul className="flyout-mixer-list">
                        {mixer.apps.map(app => {
                          const level = sanitizeMixerLevel(app.volume) ?? 0;
                          const label = app.displayName || app.appName;
                          return (
                            <li key={app.appName} className="flyout-mixer-row">
                              <div className="flyout-mixer-head">
                                <span className="flyout-mixer-icon" aria-hidden="true">
                                  {app.icon ? (
                                    <img src={app.icon} alt="" loading="lazy" />
                                  ) : (
                                    <MixerSpeakerIcon muted={app.muted} />
                                  )}
                                </span>
                                <span
                                  className="flyout-mixer-name"
                                  title={`${label}${app.sessionCount > 1 ? ` · ${app.sessionCount} sessões` : ""}`}
                                >
                                  {label}
                                </span>
                                <span className="flyout-mixer-pct">{app.muted ? "MUDO" : `${Math.round(level * 100)}%`}</span>
                              </div>
                              <div className="flyout-mixer-controls">
                                <button
                                  type="button"
                                  className="flyout-mixer-mute"
                                  aria-pressed={app.muted}
                                  aria-label={app.muted ? `Ativar som de ${label}` : `Silenciar ${label}`}
                                  disabled={mixerBusy != null}
                                  onClick={() => handleAppMuteToggle(app)}
                                >
                                  <MixerSpeakerIcon muted={app.muted} />
                                </button>
                                <input
                                  type="range"
                                  min={0}
                                  max={100}
                                  step={1}
                                  value={Math.round(level * 100)}
                                  aria-label={`Volume de ${label}`}
                                  disabled={mixerBusy != null}
                                  onChange={event => handleAppVolumeSlider(app.appName, Number(event.target.value))}
                                />
                              </div>
                            </li>
                          );
                        })}
                      </ul>
                    ) : (
                      <p className="flyout-audio-unavailable" role="status">Nenhum app com áudio ativo nesta saída.</p>
                    )}
                    <button
                      type="button"
                      className="flyout-mixer-refresh"
                      disabled={mixerLoading}
                      onClick={() => void loadMixer(mixerOutputId)}
                    >
                      ⟳ ATUALIZAR
                    </button>
                  </>
                )}
              </div>
            )}
            {pc.osLabel === "Windows" && (
              <div className="flyout-audio-legacy">
                <button
                  type="button"
                  className="flyout-mixer-toggle"
                  onClick={() => {
                    setLegacyAudioError("");
                    void invoke("open_legacy_audio_panel").catch(error => {
                      setLegacyAudioError(typeof error === "string" ? error : "Não foi possível abrir o painel de áudio do Windows.");
                    });
                  }}
                >
                  Abrir painel de áudio clássico do Windows
                </button>
                {legacyAudioError && <p className="flyout-audio-error" role="alert">{legacyAudioError}</p>}
              </div>
            )}
          </div>
          {showDevPortsSub && (
          <div className="flyout-dev-ports">
            <button
              type="button"
              className="flyout-mixer-toggle flyout-dev-ports-toggle"
              aria-expanded={devPortsOpen}
              aria-controls="flyout-dev-ports-list"
              onClick={toggleDevPorts}
            >
              <span className="flyout-mixer-chevron" aria-hidden="true">{devPortsOpen ? "▾" : "▸"}</span>
              PORTAS &amp; PROJETOS DEV
              <small className={devPortCount > 0 ? "is-active" : undefined}>
                {devPortCount > 0 ? `${devPortCount} ${devPortCount === 1 ? "ATIVO" : "ATIVOS"}` : "0 ATIVOS"}
              </small>
            </button>
            {devPortsOpen && (
              <div className="flyout-dev-ports-body" id="flyout-dev-ports-list">
                {devPortsLoading && !devPorts ? (
                  <p className="flyout-audio-status" role="status">Verificando portas locais e WSL…</p>
                ) : devPortsError ? (
                  <p className="flyout-audio-error" role="alert">{devPortsError}</p>
                ) : devPorts?.unavailableReason ? (
                  <p className="flyout-audio-unavailable" role="status">{devPorts.unavailableReason}</p>
                ) : devPorts && devPortCount > 0 ? (
                  <ul className="flyout-dev-ports-list">
                    {devPorts.ports.map(entry => {
                      const envLabel = entry.environment === "wsl"
                        ? `WSL${entry.wslDistro ? ` (${entry.wslDistro})` : ""}`
                        : "Win";
                      const detailsTitle = [
                        entry.projectName,
                        entry.url,
                        entry.projectPath,
                        entry.commandLine,
                      ]
                        .filter(Boolean)
                        .join("\n");
                      const isKilling = killingPortId === entry.id;
                      const isCopied = copiedPortId === entry.id;

                      return (
                        <li key={entry.id} className="flyout-port-row">
                          <button
                            type="button"
                            className="flyout-port-badge"
                            title={`Abrir ${entry.url} no navegador`}
                            aria-label={`Abrir porta ${entry.port} de ${entry.projectName} (${entry.url})`}
                            onClick={() => handleOpenPortUrl(entry)}
                          >
                            :{entry.port}
                          </button>
                          <div className="flyout-port-identity" title={detailsTitle}>
                            <strong>{entry.projectName}</strong>
                            <small>
                              {entry.runtime} · {envLabel} · PID {entry.pid}
                            </small>
                          </div>
                          <div className="flyout-port-actions">
                            <button
                              type="button"
                              className={`flyout-port-action-btn${isCopied ? " is-copied" : ""}`}
                              title={isCopied ? "URL copiada!" : `Copiar ${entry.url}`}
                              aria-label={`Copiar URL de ${entry.projectName} (${entry.url})`}
                              onClick={() => void handleCopyPortUrl(entry)}
                            >
                              {isCopied ? "✓" : "⧉"}
                            </button>
                            <button
                              type="button"
                              className="flyout-port-action-btn"
                              title={`Abrir ${entry.url}`}
                              aria-label={`Abrir ${entry.url} no navegador`}
                              onClick={() => handleOpenPortUrl(entry)}
                            >
                              ↗
                            </button>
                            <button
                              type="button"
                              className="flyout-process-close"
                              title={`Encerrar ${entry.processName} (PID ${entry.pid}) na porta ${entry.port}`}
                              aria-label={`Encerrar ${entry.projectName} na porta ${entry.port}`}
                              disabled={killingPortId != null}
                              onClick={() => void handleKillDevPort(entry)}
                            >
                              {isKilling ? "…" : "✕"}
                            </button>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                ) : (
                  <p className="flyout-audio-unavailable" role="status">
                    Nenhuma porta de desenvolvimento em escuta.
                  </p>
                )}
                <button
                  type="button"
                  className="flyout-mixer-refresh"
                  disabled={devPortsLoading}
                  onClick={() => void loadDevPorts(true)}
                >
                  ⟳ ATUALIZAR
                </button>
              </div>
            )}
          </div>
          )}
        </section>
  );
}
