import {
  Copy,
  ExternalLink,
  FolderOpen,
  Pencil,
  Pin,
  PinOff,
  Terminal,
  Trash2,
} from "lucide-react";

import { EntryGlyph } from "./icons";
import { entryTypeLabel } from "./model";
import type { ExplorerEntry, ExplorerTab } from "./types";

type Props = {
  activeTab: ExplorerTab;
  selectedEntry: ExplorerEntry | null;
  selectedEntryPinned: boolean;
  currentFolderPinned: boolean;
  onOpenEntry: (entry: ExplorerEntry) => void;
  onOpenInTerminal: (path: string) => void;
  onCopyPath: (path: string) => void;
  onTogglePin: (path: string) => void;
  onRename: (entry: ExplorerEntry) => void;
  onTrash: (entry: ExplorerEntry) => void;
  /** Lista virtual de rede: só abrir, copiar e fixar fazem sentido. */
  virtualLocation?: boolean;
};

export function ExplorerActionBar(props: Props) {
  const {
    activeTab,
    selectedEntry,
    selectedEntryPinned,
    currentFolderPinned,
    onOpenEntry,
    onOpenInTerminal,
    onCopyPath,
    onTogglePin,
    onRename,
    onTrash,
    virtualLocation = false,
  } = props;

  return (
          <div className="fe-action-bar">
            {selectedEntry ? (
              <>
                <div className="fe-action-summary">
                  <EntryGlyph entry={selectedEntry} size={15} />
                  <strong>{selectedEntry.name}</strong>
                  <span>{entryTypeLabel(selectedEntry)}</span>
                </div>
                <div className="fe-action-buttons">
                  <button
                    type="button"
                    className="fe-pill-btn"
                    onClick={() => void onOpenEntry(selectedEntry)}
                  >
                    <ExternalLink size={13} aria-hidden="true" />
                    <span>Abrir</span>
                  </button>
                  {!virtualLocation && (
                    <button
                      type="button"
                      className="fe-pill-btn"
                      onClick={() => void onOpenInTerminal(selectedEntry.path)}
                    >
                      <Terminal size={13} aria-hidden="true" />
                      <span>Terminal</span>
                    </button>
                  )}
                  <button
                    type="button"
                    className="fe-pill-btn"
                    onClick={() => void onCopyPath(selectedEntry.path)}
                  >
                    <Copy size={13} aria-hidden="true" />
                    <span>Copiar caminho</span>
                  </button>
                  {selectedEntry.isDir && (
                    <button
                      type="button"
                      className="fe-pill-btn"
                      onClick={() => void onTogglePin(selectedEntry.path)}
                    >
                      {selectedEntryPinned ? (
                        <PinOff size={13} aria-hidden="true" />
                      ) : (
                        <Pin size={13} aria-hidden="true" />
                      )}
                      <span>{selectedEntryPinned ? "Desafixar" : "Fixar pasta"}</span>
                    </button>
                  )}
                  {!virtualLocation && (
                    <>
                      <button
                        type="button"
                        className="fe-pill-btn"
                        onClick={() => onRename(selectedEntry)}
                      >
                        <Pencil size={13} aria-hidden="true" />
                        <span>Renomear</span>
                      </button>
                      <button
                        type="button"
                        className="fe-pill-btn is-danger"
                        onClick={() => onTrash(selectedEntry)}
                      >
                        <Trash2 size={13} aria-hidden="true" />
                        <span>Lixeira</span>
                      </button>
                    </>
                  )}
                </div>
              </>
            ) : (
              <>
                <div className="fe-action-summary">
                  <FolderOpen size={15} aria-hidden="true" />
                  <span>
                    {activeTab.listing
                      ? `${activeTab.listing.dirCount} ${activeTab.listing.dirCount === 1 ? "pasta" : "pastas"} · ${activeTab.listing.fileCount} ${activeTab.listing.fileCount === 1 ? "arquivo" : "arquivos"}`
                      : "Carregando pasta…"}
                  </span>
                </div>
                <div className="fe-action-buttons">
                  {activeTab.currentPath && (
                    <>
                      <button
                        type="button"
                        className="fe-pill-btn"
                        onClick={() => void onTogglePin(activeTab.currentPath)}
                      >
                        {currentFolderPinned ? (
                          <PinOff size={13} aria-hidden="true" />
                        ) : (
                          <Pin size={13} aria-hidden="true" />
                        )}
                        <span>{currentFolderPinned ? "Desafixar pasta atual" : "Fixar pasta atual"}</span>
                      </button>
                      {!virtualLocation && (
                        <button
                          type="button"
                          className="fe-pill-btn"
                          onClick={() => void onOpenInTerminal(activeTab.currentPath)}
                        >
                          <Terminal size={13} aria-hidden="true" />
                          <span>Terminal aqui</span>
                        </button>
                      )}
                    </>
                  )}
                </div>
              </>
            )}
          </div>
  );
}
