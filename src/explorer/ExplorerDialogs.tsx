import { useRef, type RefObject } from "react";

import { DialogA11y } from "../ui/dialogA11y";
import type { DialogState } from "./types";

type Props = {
  dialog: DialogState;
  dialogBusy: boolean;
  dialogError: string | null;
  currentPath: string;
  modalInputRef: RefObject<HTMLInputElement | null>;
  onChangeName: (name: string) => void;
  onClose: () => void;
  onSubmit: () => void;
};

export function ExplorerDialogs(props: Props) {
  const { dialog, dialogBusy, dialogError, currentPath, modalInputRef, onChangeName, onClose, onSubmit } =
    props;
  // O card só existe com diálogo aberto, então o teclado é ligado aqui dentro:
  // fora do `if`, o hook leria uma `ref` nula e o modal abriria sem `Esc`.
  const cardRef = useRef<HTMLDivElement | null>(null);

  return (
    <>
      {dialog && (
        <div
          className="fe-modal-backdrop"
          onClick={() => {
            if (!dialogBusy) onClose();
          }}
        >
          <div
            className="fe-modal-card"
            role="dialog"
            aria-modal="true"
            aria-labelledby="fe-dialog-title"
            onClick={e => e.stopPropagation()}
            ref={cardRef}
          >
            <DialogA11y
              target={cardRef}
              onClose={onClose}
              busy={dialogBusy}
              initialFocus={modalInputRef}
            />
            {dialog.kind === "createFolder" && (
              <>
                <h3 id="fe-dialog-title">Criar nova pasta</h3>
                <p>Será criada dentro de: {currentPath}</p>
                <input
                  ref={modalInputRef}
                  type="text"
                  className="fe-modal-input"
                  aria-label="Nome da nova pasta"
                  placeholder="Nome da pasta"
                  value={dialog.name}
                  disabled={dialogBusy}
                  onChange={e => onChangeName(e.target.value)}
                  onKeyDown={e => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void onSubmit();
                    }
                  }}
                />
                {dialogError && (
                  <p className="fe-banner is-error" role="alert">
                    {dialogError}
                  </p>
                )}
                <div className="fe-modal-actions">
                  <button
                    type="button"
                    className="fe-pill-btn"
                    disabled={dialogBusy}
                    onClick={onClose}
                  >
                    Cancelar
                  </button>
                  <button
                    type="button"
                    className="fe-pill-btn is-accent"
                    disabled={dialogBusy || dialog.name.trim() === ""}
                    onClick={() => void onSubmit()}
                  >
                    {dialogBusy ? "Criando…" : "Criar pasta"}
                  </button>
                </div>
              </>
            )}

            {dialog.kind === "rename" && (
              <>
                <h3 id="fe-dialog-title">Renomear item</h3>
                <p>Novo nome para "{dialog.entry.name}" (não sobrescreve arquivos existentes).</p>
                <input
                  ref={modalInputRef}
                  type="text"
                  className="fe-modal-input"
                  aria-label="Novo nome"
                  value={dialog.name}
                  disabled={dialogBusy}
                  onChange={e => onChangeName(e.target.value)}
                  onKeyDown={e => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void onSubmit();
                    }
                  }}
                />
                {dialogError && (
                  <p className="fe-banner is-error" role="alert">
                    {dialogError}
                  </p>
                )}
                <div className="fe-modal-actions">
                  <button
                    type="button"
                    className="fe-pill-btn"
                    disabled={dialogBusy}
                    onClick={onClose}
                  >
                    Cancelar
                  </button>
                  <button
                    type="button"
                    className="fe-pill-btn is-accent"
                    disabled={dialogBusy || dialog.name.trim() === ""}
                    onClick={() => void onSubmit()}
                  >
                    {dialogBusy ? "Renomeando…" : "Renomear"}
                  </button>
                </div>
              </>
            )}

            {dialog.kind === "trash" && (
              <>
                <h3 id="fe-dialog-title">Mover para a Lixeira</h3>
                <p>
                  Deseja mover <strong>{dialog.entry.name}</strong> para a Lixeira do sistema? O item
                  não será apagado permanentemente e poderá ser restaurado depois.
                </p>
                {dialogError && (
                  <p className="fe-banner is-error" role="alert">
                    {dialogError}
                  </p>
                )}
                <div className="fe-modal-actions">
                  <button
                    type="button"
                    className="fe-pill-btn"
                    disabled={dialogBusy}
                    onClick={onClose}
                  >
                    Cancelar
                  </button>
                  <button
                    type="button"
                    className="fe-pill-btn fe-btn-danger-fill"
                    disabled={dialogBusy}
                    onClick={() => void onSubmit()}
                  >
                    {dialogBusy ? "Movendo…" : "Mover para Lixeira"}
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </>
  );
}
