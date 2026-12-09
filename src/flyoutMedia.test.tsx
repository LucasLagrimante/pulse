import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import { useState } from "react";

import { invoke } from "@tauri-apps/api/core";
import type { AudioMixerInventory, DevPortEntry, DevPortsInventory } from "./appShared";
import { sanitizeMixerLevel, useAudioDevices, useDevPortsPanel, useMixerPanel } from "./flyoutMedia";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(async () => undefined) }));

const invokeMock = invoke as unknown as Mock;

const mixerInventory: AudioMixerInventory = {
  deviceId: "saida-1",
  deviceName: "Alto-falantes",
  masterVolume: 0.4,
  masterMuted: false,
  apps: [
    {
      appName: "pulse.exe",
      displayName: "Pulse",
      processIds: [42],
      sessionCount: 1,
      volume: 0.75,
      muted: false,
      isSystemSounds: false,
    },
  ],
};

const devPort: DevPortEntry = {
  id: "5173-4242",
  port: 5173,
  bindAddress: "127.0.0.1",
  url: "http://127.0.0.1:5173",
  pid: 4242,
  processName: "node",
  runtime: "node",
  projectName: "pulse-lp",
  environment: "windows",
};

const devPortsInventory: DevPortsInventory = { ports: [devPort], sampledAtUnixMs: 1 };

function useMixerHarness(initialOpen: boolean) {
  const [open, setOpen] = useState(initialOpen);
  const [portsOpen, setPortsOpen] = useState(false);
  const panel = useMixerPanel({
    open,
    setOpen,
    setPortsOpen,
    isForeground: true,
    openOnAudioMode: false,
    outputDeviceId: "saida-1",
  });
  return { ...panel, open, portsOpen };
}

function useDevPortsHarness() {
  const [open, setOpen] = useState(false);
  const [mixerOpen, setMixerOpen] = useState(false);
  const panel = useDevPortsPanel({ open, setOpen, setMixerOpen, isForeground: true });
  return { ...panel, open, mixerOpen };
}

describe("sanitizeMixerLevel", () => {
  it("limita a 0–1 e descarta o que não é número", () => {
    expect(sanitizeMixerLevel(0.42)).toBe(0.42);
    expect(sanitizeMixerLevel(2)).toBe(1);
    expect(sanitizeMixerLevel(-1)).toBe(0);
    expect(sanitizeMixerLevel("0,5")).toBeUndefined();
    expect(sanitizeMixerLevel(Number.NaN)).toBeUndefined();
  });
});

describe("useAudioDevices", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("carrega a lista do backend e expõe a saída padrão", async () => {
    invokeMock.mockResolvedValue({
      input: [],
      output: [{ id: "saida-1", name: "Alto-falantes" }],
      inputDefaultId: null,
      outputDefaultId: "saida-1",
    });

    const { result } = renderHook(() => useAudioDevices({ isForeground: true }));

    await waitFor(() => expect(result.current.audioDevices).not.toBeNull());
    expect(invokeMock).toHaveBeenCalledWith("get_audio_devices");
    expect(result.current.audioDevices?.outputDefaultId).toBe("saida-1");
  });

  it("falha de IPC vira motivo visível, nunca lista inventada", async () => {
    invokeMock.mockRejectedValue(new Error("Core Audio indisponível"));

    const { result } = renderHook(() => useAudioDevices({ isForeground: true }));

    await waitFor(() => expect(result.current.audioDevices?.unavailableReason).toBeTruthy());
    expect(result.current.audioDevices?.input).toEqual([]);
    expect(result.current.audioDevices?.output).toEqual([]);
    expect(result.current.audioDevices?.unavailableReason).toContain("Core Audio");
  });
});

describe("useMixerPanel", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "get_audio_mixer") return mixerInventory;
      return null;
    });
  });

  it("não consulta o mixer fechado e carrega ao abrir, fechando as portas", async () => {
    const { result } = renderHook(() => useMixerHarness(false));

    expect(invokeMock).not.toHaveBeenCalledWith("get_audio_mixer", expect.anything());

    act(() => {
      result.current.toggleMixer();
    });

    expect(result.current.open).toBe(true);
    expect(result.current.portsOpen).toBe(false);
    expect(invokeMock).toHaveBeenCalledWith("get_audio_mixer", { deviceId: "saida-1" });
    await waitFor(() => expect(result.current.masterLevel).toBeCloseTo(0.4));
    expect(result.current.mixerAppCount).toBe(1);
  });

  it("silenciar o volume geral usa o comando certo e adota a resposta", async () => {
    invokeMock.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "get_audio_mixer") return mixerInventory;
      if (command === "set_audio_mixer_master") {
        return { ...mixerInventory, masterMuted: args?.muted === true };
      }
      return null;
    });

    const { result } = renderHook(() => useMixerHarness(true));

    await waitFor(() => expect(result.current.mixer).not.toBeNull());

    act(() => {
      result.current.handleMasterMuteToggle();
    });

    expect(invokeMock).toHaveBeenCalledWith("set_audio_mixer_master", {
      deviceId: "saida-1",
      muted: true,
    });
    await waitFor(() => expect(result.current.mixer?.masterMuted).toBe(true));
  });
});

describe("useDevPortsPanel", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("carrega as portas em escuta no primeiro plano", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "get_dev_ports") return devPortsInventory;
      return null;
    });

    const { result } = renderHook(() => useDevPortsHarness());

    await waitFor(() => expect(result.current.devPorts).not.toBeNull());
    expect(result.current.devPortCount).toBe(1);
    expect(result.current.devPorts?.ports[0].projectName).toBe("pulse-lp");
  });

  it("falha ao encerrar a porta mantém a linha e explica o motivo", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "get_dev_ports") return devPortsInventory;
      if (command === "kill_dev_port") throw new Error("Acesso negado");
      return null;
    });

    const { result } = renderHook(() => useDevPortsHarness());

    await waitFor(() => expect(result.current.devPorts).not.toBeNull());

    await act(async () => {
      await result.current.handleKillDevPort(devPort);
    });

    expect(result.current.devPorts?.ports).toHaveLength(1);
    expect(result.current.devPortsError).toContain("pulse-lp");
    expect(result.current.killingPortId).toBeNull();
  });
});
