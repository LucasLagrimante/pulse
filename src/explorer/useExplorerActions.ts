import { invoke } from "@tauri-apps/api/core";
import { useCallback } from "react";

import { formatErrorMessage } from "./model";
import type { ExplorerEntry, PinnedFolder, QuickAccessData, StatusBanner } from "./types";

type Options = {
  navigateTo: (path: string) => void;
  onBanner: (banner: StatusBanner) => void;
  onPinsUpdated: (updater: (prev: QuickAccessData | null) => QuickAccessData | null) => void;
};

/** Ações de entrada do Explorador: abrir, terminal, copiar caminho e fixar pasta. */
export function useExplorerActions({ navigateTo, onBanner, onPinsUpdated }: Options) {
  const handleOpenEntry = useCallback(
    async (entry: ExplorerEntry, forceSystemOpen = false) => {
      if (entry.isDir && !forceSystemOpen) {
        navigateTo(entry.path);
        return;
      }
      try {
        await invoke("explorer_open_entry", { path: entry.path });
      } catch (err) {
        onBanner({
          tone: "error",
          text: formatErrorMessage(err, `Não foi possível abrir '${entry.name}'.`),
        });
      }
    },
    [navigateTo, onBanner],
  );

  const handleOpenInTerminal = async (path: string) => {
    try {
      await invoke("explorer_open_in_terminal", { path });
    } catch (err) {
      onBanner({
        tone: "error",
        text: formatErrorMessage(err, "Não foi possível abrir o terminal nesta pasta."),
      });
    }
  };

  const handleCopyPath = async (path: string) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(path);
      }
      onBanner({ tone: "info", text: `Caminho copiado: ${path}` });
    } catch {
      onBanner({ tone: "error", text: "Não foi possível copiar para a área de transferência." });
    }
  };

  const handleTogglePin = async (path: string) => {
    try {
      const updatedPins = await invoke<PinnedFolder[]>("explorer_toggle_pin", { path });
      onPinsUpdated(prev => (prev ? { ...prev, pins: updatedPins } : prev));
    } catch (err) {
      onBanner({
        tone: "error",
        text: formatErrorMessage(err, "Não foi possível atualizar os favoritos."),
      });
    }
  };

  const handleReorderPins = useCallback(
    async (orderedPins: PinnedFolder[], previousPins: PinnedFolder[]) => {
      // Atualização otimista para resposta instantânea ao soltar o item.
      onPinsUpdated(prev => (prev ? { ...prev, pins: orderedPins } : prev));
      try {
        const persisted = await invoke<PinnedFolder[]>("explorer_reorder_pins", {
          paths: orderedPins.map(p => p.path),
        });
        onPinsUpdated(prev => (prev ? { ...prev, pins: persisted } : prev));
      } catch (err) {
        onPinsUpdated(prev => (prev ? { ...prev, pins: previousPins } : prev));
        onBanner({
          tone: "error",
          text: formatErrorMessage(err, "Não foi possível reordenar os favoritos."),
        });
      }
    },
    [onBanner, onPinsUpdated],
  );

  const handlePinAt = useCallback(
    async (path: string, index?: number) => {
      try {
        const updatedPins = await invoke<PinnedFolder[]>("explorer_pin_at", {
          path,
          index: index ?? null,
        });
        onPinsUpdated(prev => (prev ? { ...prev, pins: updatedPins } : prev));
      } catch (err) {
        onBanner({
          tone: "error",
          text: formatErrorMessage(err, "Não foi possível fixar a pasta nesta posição."),
        });
      }
    },
    [onBanner, onPinsUpdated],
  );

  const handleStartDrag = useCallback(
    async (entry: ExplorerEntry) => {
      try {
        await invoke("explorer_start_drag", { paths: [entry.path] });
      } catch (err) {
        onBanner({
          tone: "error",
          text: formatErrorMessage(err, `Não foi possível arrastar '${entry.name}'.`),
        });
      }
    },
    [onBanner],
  );

  return {
    handleOpenEntry,
    handleOpenInTerminal,
    handleCopyPath,
    handleTogglePin,
    handleReorderPins,
    handlePinAt,
    handleStartDrag,
  };
}
