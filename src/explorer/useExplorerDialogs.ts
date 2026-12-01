import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

import { formatErrorMessage } from "./model";
import type { DialogState, ExplorerEntry, StatusBanner } from "./types";

type Options = {
  currentPath: string;
  /** Recarrega a pasta atual preservando (ou limpando) a seleção. */
  reload: (options: { selectPath: string | null }) => Promise<void>;
  onBanner: (banner: StatusBanner) => void;
};

/**
 * Modais leves do Explorador (nova pasta, renomear, lixeira): estado, foco inicial,
 * validação e chamada ao backend.
 */
export function useExplorerDialogs({ currentPath, reload, onBanner }: Options) {
  const [dialog, setDialog] = useState<DialogState>(null);
  const [dialogBusy, setDialogBusy] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const modalInputRef = useRef<HTMLInputElement | null>(null);

  // Foca input de modal (Nova pasta / Renomear)
  useEffect(() => {
    if (dialog && (dialog.kind === "createFolder" || dialog.kind === "rename")) {
      modalInputRef.current?.focus();
      modalInputRef.current?.select();
    }
  }, [dialog]);

  const openCreateFolder = () => {
    setDialogError(null);
    setDialog({ kind: "createFolder", name: "" });
  };

  const openRename = (entry: ExplorerEntry) => {
    setDialogError(null);
    setDialog({ kind: "rename", entry, name: entry.name });
  };

  const openTrash = (entry: ExplorerEntry) => {
    setDialogError(null);
    setDialog({ kind: "trash", entry });
  };

  const closeDialog = () => setDialog(null);

  const changeName = (name: string) => {
    setDialog(prev => (prev && prev.kind !== "trash" ? { ...prev, name } : prev));
  };

  const submitDialog = async () => {
    if (!dialog || dialogBusy) return;
    setDialogBusy(true);
    setDialogError(null);
    try {
      if (dialog.kind === "createFolder") {
        const created = await invoke<ExplorerEntry>("explorer_create_folder", {
          parentPath: currentPath,
          name: dialog.name,
        });
        setDialog(null);
        onBanner({ tone: "info", text: `Pasta '${created.name}' criada.` });
        await reload({ selectPath: created.path });
      } else if (dialog.kind === "rename") {
        const renamed = await invoke<ExplorerEntry>("explorer_rename_entry", {
          path: dialog.entry.path,
          newName: dialog.name,
        });
        setDialog(null);
        onBanner({ tone: "info", text: `Renomeado para '${renamed.name}'.` });
        await reload({ selectPath: renamed.path });
      } else if (dialog.kind === "trash") {
        await invoke("explorer_trash_entry", { path: dialog.entry.path });
        setDialog(null);
        onBanner({
          tone: "info",
          text: `'${dialog.entry.name}' foi movido para a Lixeira do sistema.`,
        });
        await reload({ selectPath: null });
      }
    } catch (err) {
      setDialogError(formatErrorMessage(err, "Não foi possível concluir a operação."));
    } finally {
      setDialogBusy(false);
    }
  };

  return {
    dialog,
    dialogBusy,
    dialogError,
    modalInputRef,
    openCreateFolder,
    openRename,
    openTrash,
    closeDialog,
    changeName,
    submitDialog,
  };
}
