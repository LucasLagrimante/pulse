import {
  Copy,
  ExternalLink,
  FolderOpen,
  KeyRound,
  Pencil,
  Pin,
  Terminal,
  Trash2,
} from "lucide-react";

import { isPathPinned } from "./model";
import type { ContextMenuState, ExplorerEntry, QuickAccessData } from "./types";

type Props = {
  contextMenu: ContextMenuState;
  quickAccess: QuickAccessData | null;
  onOpenEntry: (entry: ExplorerEntry, forceSystemOpen?: boolean) => void;
  onOpenInTerminal: (path: string) => void;
  onCopyPath: (path: string) => void;
  onTogglePin: (path: string) => void;
  onRename: (entry: ExplorerEntry) => void;
  onTrash: (entry: ExplorerEntry) => void;
  onClose: () => void;
  /** Lista virtual de rede: sem terminal, renomear nem lixeira. */
  virtualLocation?: boolean;
  /** Presente para locais `smb://`: esquece a senha salva do servidor/compartilhamento. */
  onForgetPassword?: (path: string) => void;
};

export function ExplorerContextMenu(props: Props) {
  const {
    contextMenu,
    quickAccess,
    onOpenEntry,
    onOpenInTerminal,
    onCopyPath,
    onTogglePin,
    onRename,
    onTrash,
    onClose,
    virtualLocation = false,
    onForgetPassword,
  } = props;

  return (
    <>
      {contextMenu && (
        <div
          className="fe-context-menu"
          role="menu"
          aria-label={`Ações para ${contextMenu.entry.name}`}
          style={{ left: contextMenu.x, top: contextMenu.y }}
          onMouseDown={e => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="fe-context-item"
            onClick={() => {
              const target = contextMenu.entry;
              onClose();
              void onOpenEntry(target);
            }}
          >
            <ExternalLink size={14} aria-hidden="true" />
            <span>{contextMenu.entry.isDir ? "Abrir pasta" : "Abrir arquivo"}</span>
          </button>
          {contextMenu.entry.isDir && (
            <button
              type="button"
              role="menuitem"
              className="fe-context-item"
              onClick={() => {
                const target = contextMenu.entry;
                onClose();
                void onOpenEntry(target, true);
              }}
            >
              <FolderOpen size={14} aria-hidden="true" />
              <span>Abrir no gerenciador do sistema</span>
            </button>
          )}
          {!virtualLocation && (
            <button
              type="button"
              role="menuitem"
              className="fe-context-item"
              onClick={() => {
                const target = contextMenu.entry;
                onClose();
                void onOpenInTerminal(target.path);
              }}
            >
              <Terminal size={14} aria-hidden="true" />
              <span>Abrir no Terminal</span>
            </button>
          )}
          <button
            type="button"
            role="menuitem"
            className="fe-context-item"
            onClick={() => {
              const target = contextMenu.entry;
              onClose();
              void onCopyPath(target.path);
            }}
          >
            <Copy size={14} aria-hidden="true" />
            <span>Copiar caminho</span>
          </button>
          {contextMenu.entry.isDir && (
            <button
              type="button"
              role="menuitem"
              className="fe-context-item"
              onClick={() => {
                const target = contextMenu.entry;
                onClose();
                void onTogglePin(target.path);
              }}
            >
              <Pin size={14} aria-hidden="true" />
              <span>
                {quickAccess && isPathPinned(quickAccess.pins, contextMenu.entry.path)
                  ? "Desafixar pasta"
                  : "Fixar pasta"}
              </span>
            </button>
          )}
          {onForgetPassword && contextMenu.entry.isDir && (
            <button
              type="button"
              role="menuitem"
              className="fe-context-item"
              onClick={() => {
                const target = contextMenu.entry;
                onClose();
                onForgetPassword(target.path);
              }}
            >
              <KeyRound size={14} aria-hidden="true" />
              <span>Esquecer senha salva</span>
            </button>
          )}
          {!virtualLocation && (
            <>
              <div className="fe-context-divider" role="separator" />
              <button
                type="button"
                role="menuitem"
                className="fe-context-item"
                onClick={() => {
                  const target = contextMenu.entry;
                  onClose();
                  onRename(target);
                }}
              >
                <Pencil size={14} aria-hidden="true" />
                <span>Renomear</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="fe-context-item is-danger"
                onClick={() => {
                  const target = contextMenu.entry;
                  onClose();
                  onTrash(target);
                }}
              >
                <Trash2 size={14} aria-hidden="true" />
                <span>Mover para Lixeira</span>
              </button>
            </>
          )}
        </div>
      )}
    </>
  );
}
