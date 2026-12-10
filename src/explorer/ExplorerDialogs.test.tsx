import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef } from "react";
import { describe, expect, it, vi } from "vitest";

import { ExplorerDialogs } from "./ExplorerDialogs";
import type { DialogState } from "./types";

/**
 * Teclado do diálogo do Explorador (P1-5). Antes o `Esc` morava no
 * `onKeyDown` do input de nome: com o foco em "Cancelar" ou em "Criar pasta"
 * a tecla não fazia nada. O `DialogA11y` liga no container, então o teste
 * pressiona a tecla com o foco fora do campo.
 */
function Harness({
  dialog,
  busy,
  onClose,
  onSubmit,
}: {
  dialog: DialogState;
  busy: boolean;
  onClose: () => void;
  onSubmit: () => void;
}) {
  const modalInputRef = useRef<HTMLInputElement | null>(null);
  return (
    <ExplorerDialogs
      dialog={dialog}
      dialogBusy={busy}
      dialogError={null}
      currentPath="C:\\Users\\dev\\Documentos"
      modalInputRef={modalInputRef}
      onChangeName={() => undefined}
      onClose={onClose}
      onSubmit={onSubmit}
    />
  );
}

function montar({
  dialog = { kind: "createFolder", name: "" } as DialogState,
  busy = false,
  onClose = vi.fn(),
  onSubmit = vi.fn(),
}: {
  dialog?: DialogState;
  busy?: boolean;
  onClose?: () => void;
  onSubmit?: () => void;
} = {}) {
  render(<Harness dialog={dialog} busy={busy} onClose={onClose} onSubmit={onSubmit} />);
  return { onClose, onSubmit };
}

describe("ExplorerDialogs · teclado", () => {
  it("foca o campo de nome ao abrir", () => {
    montar();
    expect(screen.getByRole("textbox", { name: "Nome da nova pasta" })).toHaveFocus();
  });

  it("fecha no Esc com o foco no botão Cancelar", async () => {
    const { onClose } = montar();
    screen.getByRole("button", { name: "Cancelar" }).focus();

    await userEvent.keyboard("{Escape}");

    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("ignora o Esc enquanto está ocupado", async () => {
    const { onClose } = montar({ busy: true });

    await userEvent.keyboard("{Escape}");

    expect(onClose).not.toHaveBeenCalled();
  });

  it("mantém o Tab dentro do diálogo", () => {
    montar();
    const criar = screen.getByRole("button", { name: "Criar pasta" });
    criar.focus();

    // `userEvent.tab()` move o foco por conta própria e ignora o
    // `preventDefault` do hook; a contenção é medida no keydown cru, que é o
    // único movimento de foco no jsdom.
    fireEvent.keyDown(criar, { key: "Tab" });

    expect(screen.getByRole("textbox", { name: "Nome da nova pasta" })).toHaveFocus();
  });
});
