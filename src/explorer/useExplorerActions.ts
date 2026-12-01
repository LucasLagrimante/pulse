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

  return { handleOpenEntry, handleOpenInTerminal, handleCopyPath, handleTogglePin };
}
