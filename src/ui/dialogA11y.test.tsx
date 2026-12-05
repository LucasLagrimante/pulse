import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";

import { focaveisDentro, useDialogA11y } from "./dialogA11y";

function Dialogo({
  onClose,
  busy = false,
  comFocoInicial = false,
}: {
  onClose: () => void;
  busy?: boolean;
  comFocoInicial?: boolean;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  const extraRef = useRef<HTMLButtonElement | null>(null);
  useDialogA11y(ref, { onClose, busy, initialFocus: comFocoInicial ? extraRef : null });
  return (
    <div ref={ref} role="dialog" aria-modal="true" aria-label="Confirmação">
      <button type="button">Primeiro</button>
      <button ref={extraRef} type="button">
        Segundo
      </button>
      <button type="button">Último</button>
    </div>
  );
}

describe("useDialogA11y", () => {
  it("fecha no Esc", async () => {
    const onClose = vi.fn();
    render(<Dialogo onClose={onClose} />);

    await userEvent.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("ignora Esc enquanto o diálogo está ocupado", async () => {
    const onClose = vi.fn();
    render(<Dialogo onClose={onClose} busy />);

    await userEvent.keyboard("{Escape}");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("leva o foco para dentro do diálogo e o devolve ao gatilho ao fechar", async () => {
    function Hospede() {
      const [aberto, setAberto] = useState(false);
      return (
        <>
          <button type="button" onClick={() => setAberto(true)}>
            Abrir
          </button>
          {aberto ? <Dialogo onClose={() => setAberto(false)} /> : null}
        </>
      );
    }
    const gatilho = render(<Hospede />).getByRole("button", { name: "Abrir" });
    gatilho.focus();

    await userEvent.click(gatilho);
    expect(screen.getByRole("button", { name: "Primeiro" })).toHaveFocus();

    await userEvent.keyboard("{Escape}");
    expect(gatilho).toHaveFocus();
  });

  it("foca o elemento pedido, não o primeiro focável", () => {
    render(<Dialogo onClose={() => undefined} comFocoInicial />);
    expect(screen.getByRole("button", { name: "Segundo" })).toHaveFocus();
  });

  it("mantém Tab dentro do diálogo, nos dois sentidos", async () => {
    render(<Dialogo onClose={() => undefined} />);
    const primeiro = screen.getByRole("button", { name: "Primeiro" });
    const ultimo = screen.getByRole("button", { name: "Último" });

    expect(primeiro).toHaveFocus();
    ultimo.focus();
    await userEvent.keyboard("{Tab}");
    expect(primeiro).toHaveFocus();

    primeiro.focus();
    await userEvent.keyboard("{Shift>}{Tab}{/Shift}");
    expect(ultimo).toHaveFocus();
  });

  it("lista só focáveis habilitados", () => {
    const host = document.createElement("div");
    host.innerHTML =
      '<button type="button">ok</button><button type="button" disabled>off</button><div aria-hidden="true"><button type="button">oculto</button></div><a href="#x">link</a>';

    const nomes = focaveisDentro(host).map(el => el.textContent);
    expect(nomes).toEqual(["ok", "link"]);
  });
});
