/** Dispositivos de áudio, mixer de volume e portas dev do flyout do tray.
 *
 *  O `TrayFlyout` carregava três subsistemas independentes no meio de 2.000
 *  linhas de componente: cada um é uma máquina de estado assíncrona com o
 *  próprio polling, os próprios erros e o próprio limpar de timers. Aqui eles
 *  viram hooks; o componente fica só com o layout e com a regra de qual painel
 *  está aberto (`mixerOpen`/`devPortsOpen`, que se alternam para caber nos
 *  740 px do flyout).
 *
 *  Regras preservadas do componente (AGENTS.md §3.3):
 *  - nada de polling com a janela em segundo plano (`isForeground`);
 *  - o poll pausa durante ajustes e comandos, para não brigar com o slider;
 *  - falha de IPC vira mensagem visível no painel, nunca dado inventado.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useRef, useState } from "react";
import { currentPlatformCopy } from "./platform";
import {
  MIXER_POLL_INTERVAL_MS,
  MIXER_VOLUME_DEBOUNCE_MS,
  type AudioDeviceInventory,
  type AudioMixerApp,
  type AudioMixerInventory,
  type DevPortEntry,
  type DevPortsInventory,
} from "./appShared";

type SetBoolean = (value: boolean) => void;

interface FlyoutForeground {
  isForeground: boolean | null;
}

/** Saídas e entradas de áudio do sistema, com troca do dispositivo padrão. */
export function useAudioDevices({ isForeground }: FlyoutForeground) {
  const [audioDevices, setAudioDevices] = useState<AudioDeviceInventory | null>(null);
  const [audioBusy, setAudioBusy] = useState<"input" | "output" | null>(null);
  const [audioError, setAudioError] = useState("");

  useEffect(() => {
    if (isForeground !== true) return;
    let disposed = false;
    void invoke<AudioDeviceInventory>("get_audio_devices")
      .then(result => {
        if (disposed) return;
        setAudioDevices(result && Array.isArray(result.input) && Array.isArray(result.output)
          ? result
          : {
              input: [],
              output: [],
              unavailableReason: `${currentPlatformCopy().osSubject} não retornou a lista de dispositivos de áudio.`,
            });
      })
      .catch(error => {
        if (!disposed) {
          setAudioDevices({
            input: [],
            output: [],
            unavailableReason: typeof error === "string" ? error : "Não foi possível consultar o Core Audio.",
          });
        }
      });
    return () => { disposed = true; };
  }, [isForeground]);

  const changeAudioDevice = async (direction: "input" | "output", deviceId: string) => {
    if (!deviceId || audioBusy) return;
    setAudioBusy(direction);
    setAudioError("");
    try {
      const result = await invoke<AudioDeviceInventory>("set_default_audio_device", {
        direction,
        deviceId,
      });
      if (result && Array.isArray(result.input) && Array.isArray(result.output)) {
        setAudioDevices(result);
      } else {
        setAudioError(`${currentPlatformCopy().osSubject} não confirmou a alteração do dispositivo.`);
      }
    } catch (error) {
      setAudioError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu alterar o dispositivo padrão.`);
    } finally {
      setAudioBusy(null);
    }
  };

  return { audioDevices, audioBusy, audioError, changeAudioDevice };
}

/** Normaliza um nível vindo do backend para 0–1; `undefined` quando não é número. */
export const sanitizeMixerLevel = (value: unknown): number | undefined =>
  typeof value === "number" && Number.isFinite(value)
    ? Math.max(0, Math.min(1, value))
    : undefined;

/** Mixer de volume da saída padrão atual (apps + volume geral). */
export function useMixerPanel({
  open,
  setOpen,
  setPortsOpen,
  isForeground,
  openOnAudioMode,
  outputDeviceId,
}: FlyoutForeground & {
  open: boolean;
  setOpen: SetBoolean;
  setPortsOpen: SetBoolean;
  openOnAudioMode: boolean;
  outputDeviceId: string | null;
}) {
  const [mixer, setMixer] = useState<AudioMixerInventory | null>(null);
  const [mixerLoading, setMixerLoading] = useState(false);
  const [mixerError, setMixerError] = useState("");
  const [mixerBusy, setMixerBusy] = useState<string | null>(null);
  const mixerTimers = useRef(new Map<string, number>());
  const mixerAdjusting = useRef(false);

  const loadMixer = useCallback(async (deviceId: string | null, silent = false) => {
    if (!silent) {
      setMixerLoading(true);
      setMixerError("");
    }
    try {
      const result = await invoke<AudioMixerInventory>("get_audio_mixer", {
        deviceId,
      });
      if (result && Array.isArray(result.apps)) {
        setMixer(result);
        if (!silent) setMixerError("");
      } else if (!silent) {
        setMixerError(`${currentPlatformCopy().osSubject} não retornou as sessões de áudio.`);
      }
    } catch (error) {
      if (!silent) {
        setMixerError(typeof error === "string" ? error : "Não foi possível consultar o mixer de volume.");
      }
    } finally {
      if (!silent) setMixerLoading(false);
    }
  }, []);

  useEffect(() => {
    if (openOnAudioMode && isForeground === true) {
      setOpen(true);
      void loadMixer(outputDeviceId);
    }
  }, [openOnAudioMode, isForeground, loadMixer, outputDeviceId, setOpen]);

  const toggleMixer = () => {
    const next = !open;
    setOpen(next);
    if (next) {
      setPortsOpen(false);
      void loadMixer(outputDeviceId);
    }
  };

  // Acompanha a saída padrão atual: trocou a saída com o mixer aberto,
  // o mixer passa a controlar a nova saída.
  useEffect(() => {
    if (!open || isForeground !== true) return;
    void loadMixer(outputDeviceId, true);
  }, [open, isForeground, outputDeviceId, loadMixer]);

  // Polling leve enquanto aberto; pausa durante ajustes e comandos para
  // não brigar com o slider arrastado.
  useEffect(() => {
    if (!open || isForeground !== true) return;
    const timer = window.setInterval(() => {
      if (mixerAdjusting.current || mixerBusy) return;
      void loadMixer(outputDeviceId, true);
    }, MIXER_POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [open, isForeground, outputDeviceId, mixerBusy, loadMixer]);

  useEffect(() => () => {
    mixerTimers.current.forEach(timer => window.clearTimeout(timer));
    mixerTimers.current.clear();
  }, []);

  const scheduleMixerCommit = (key: string, commit: () => void) => {
    const previous = mixerTimers.current.get(key);
    if (previous) window.clearTimeout(previous);
    mixerTimers.current.set(key, window.setTimeout(() => {
      mixerTimers.current.delete(key);
      mixerAdjusting.current = false;
      commit();
    }, MIXER_VOLUME_DEBOUNCE_MS));
  };

  const handleAppVolumeSlider = (appName: string, percent: number) => {
    if (!Number.isFinite(percent)) return;
    const level = Math.max(0, Math.min(1, percent / 100));
    mixerAdjusting.current = true;
    setMixer(previous => previous
      ? { ...previous, apps: previous.apps.map(app => app.appName === appName ? { ...app, volume: level } : app) }
      : previous);
    scheduleMixerCommit(`vol:${appName}`, () => {
      setMixerBusy(`vol:${appName}`);
      void invoke<AudioMixerInventory>("set_audio_mixer_app_volume", {
        deviceId: outputDeviceId,
        appName,
        volume: level,
      }).then(result => {
        if (result && Array.isArray(result.apps)) {
          setMixer(result);
          setMixerError("");
        }
      }).catch(error => {
        setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu ajustar o volume.`);
        void loadMixer(outputDeviceId, true);
      }).finally(() => setMixerBusy(null));
    });
  };

  const handleAppMuteToggle = (app: AudioMixerApp) => {
    const next = !app.muted;
    const key = `mute:${app.appName}`;
    setMixer(previous => previous
      ? { ...previous, apps: previous.apps.map(entry => entry.appName === app.appName ? { ...entry, muted: next } : entry) }
      : previous);
    setMixerBusy(key);
    void invoke<AudioMixerInventory>("set_audio_mixer_app_muted", {
      deviceId: outputDeviceId,
      appName: app.appName,
      muted: next,
    }).then(result => {
      if (result && Array.isArray(result.apps)) {
        setMixer(result);
        setMixerError("");
      }
    }).catch(error => {
      setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu silenciar o app.`);
      void loadMixer(outputDeviceId, true);
    }).finally(() => setMixerBusy(null));
  };

  const handleMasterVolumeSlider = (percent: number) => {
    if (!Number.isFinite(percent)) return;
    const level = Math.max(0, Math.min(1, percent / 100));
    mixerAdjusting.current = true;
    setMixer(previous => previous ? { ...previous, masterVolume: level } : previous);
    scheduleMixerCommit("__master_vol", () => {
      setMixerBusy("__master_vol");
      void invoke<AudioMixerInventory>("set_audio_mixer_master", {
        deviceId: outputDeviceId,
        volume: level,
      }).then(result => {
        if (result && Array.isArray(result.apps)) {
          setMixer(result);
          setMixerError("");
        }
      }).catch(error => {
        setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu ajustar o volume geral.`);
        void loadMixer(outputDeviceId, true);
      }).finally(() => setMixerBusy(null));
    });
  };

  const handleMasterMuteToggle = () => {
    const next = !(mixer?.masterMuted ?? false);
    setMixer(previous => previous ? { ...previous, masterMuted: next } : previous);
    setMixerBusy("__master_mute");
    void invoke<AudioMixerInventory>("set_audio_mixer_master", {
      deviceId: outputDeviceId,
      muted: next,
    }).then(result => {
      if (result && Array.isArray(result.apps)) {
        setMixer(result);
        setMixerError("");
      }
    }).catch(error => {
      setMixerError(typeof error === "string" ? error : `${currentPlatformCopy().osSubject} não permitiu ajustar o volume geral.`);
      void loadMixer(outputDeviceId, true);
    }).finally(() => setMixerBusy(null));
  };

  const masterLevel = sanitizeMixerLevel(mixer?.masterVolume);
  const mixerAppCount = mixer && Array.isArray(mixer.apps) ? mixer.apps.length : 0;

  return {
    mixer,
    mixerLoading,
    mixerError,
    mixerBusy,
    loadMixer,
    toggleMixer,
    handleAppVolumeSlider,
    handleAppMuteToggle,
    handleMasterVolumeSlider,
    handleMasterMuteToggle,
    masterLevel,
    mixerAppCount,
  };
}

/** Portas locais em escuta com dono (projeto dev) e ação de encerrar. */
export function useDevPortsPanel({
  open,
  setOpen,
  setMixerOpen,
  isForeground,
}: FlyoutForeground & {
  open: boolean;
  setOpen: SetBoolean;
  setMixerOpen: SetBoolean;
}) {
  const [devPorts, setDevPorts] = useState<DevPortsInventory | null>(null);
  const [devPortsLoading, setDevPortsLoading] = useState(false);
  const [devPortsError, setDevPortsError] = useState("");
  const [killingPortId, setKillingPortId] = useState<string | null>(null);
  const [copiedPortId, setCopiedPortId] = useState<string | null>(null);

  const loadDevPorts = useCallback(async (forceRefresh = false, silent = false) => {
    if (!silent) {
      setDevPortsLoading(true);
      setDevPortsError("");
    }
    try {
      const result = await invoke<DevPortsInventory>("get_dev_ports", { forceRefresh });
      if (result && Array.isArray(result.ports)) {
        setDevPorts(result);
        if (!silent) setDevPortsError("");
      } else if (!silent) {
        setDevPortsError("Não foi possível consultar as portas em escuta.");
      }
    } catch (error) {
      if (!silent) {
        setDevPortsError(typeof error === "string" ? error : "Falha ao consultar portas locais.");
      }
    } finally {
      if (!silent) setDevPortsLoading(false);
    }
  }, []);

  const toggleDevPorts = () => {
    const next = !open;
    setOpen(next);
    if (next) {
      setMixerOpen(false);
      void loadDevPorts(true);
    }
  };

  const handleCopyPortUrl = async (entry: DevPortEntry) => {
    try {
      await navigator.clipboard.writeText(entry.url);
      setCopiedPortId(entry.id);
      window.setTimeout(() => {
        setCopiedPortId(current => (current === entry.id ? null : current));
      }, 1600);
    } catch {
      // Clipboard pode não estar disponível em ambientes restritos
    }
  };

  const handleOpenPortUrl = (entry: DevPortEntry) => {
    void Promise.resolve(openUrl(entry.url)).catch(() => undefined);
  };

  const handleKillDevPort = async (entry: DevPortEntry) => {
    if (killingPortId) return;
    setKillingPortId(entry.id);
    setDevPortsError("");
    try {
      const updated = await invoke<DevPortsInventory>("kill_dev_port", {
        port: entry.port,
        pid: entry.pid,
        environment: entry.environment,
        wslDistro: entry.wslDistro ?? null,
      });
      if (updated && Array.isArray(updated.ports)) {
        setDevPorts(updated);
      } else {
        setDevPorts(previous =>
          previous
            ? { ...previous, ports: previous.ports.filter(item => item.id !== entry.id) }
            : previous,
        );
      }
    } catch (error) {
      setDevPortsError(
        typeof error === "string"
          ? error
          : `Não foi possível encerrar ${entry.projectName} (PID ${entry.pid}).`,
      );
    } finally {
      setKillingPortId(null);
    }
  };

  useEffect(() => {
    if (isForeground !== true) return;
    void loadDevPorts(false, true);
  }, [isForeground, loadDevPorts]);

  useEffect(() => {
    if (!open || isForeground !== true) return;
    const timer = window.setInterval(() => {
      if (killingPortId) return;
      void loadDevPorts(true, true);
    }, MIXER_POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [open, isForeground, killingPortId, loadDevPorts]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen("pulse://dev-ports-changed", () => {
      void loadDevPorts(false, true);
    })
      .then(cleanup => {
        unlisten = cleanup;
      })
      .catch(() => undefined);
    return () => {
      if (unlisten) unlisten();
    };
  }, [loadDevPorts]);

  const devPortCount = devPorts && Array.isArray(devPorts.ports) ? devPorts.ports.length : 0;

  return {
    devPorts,
    devPortsLoading,
    devPortsError,
    killingPortId,
    copiedPortId,
    devPortCount,
    loadDevPorts,
    toggleDevPorts,
    handleCopyPortUrl,
    handleOpenPortUrl,
    handleKillDevPort,
  };
}

/** Contratos dos hooks acima, para telas que recebem o estado por props. */
export type AudioDevicesApi = ReturnType<typeof useAudioDevices>;
export type MixerPanelApi = ReturnType<typeof useMixerPanel>;
export type DevPortsApi = ReturnType<typeof useDevPortsPanel>;
