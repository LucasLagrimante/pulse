import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { ExplorerNetworkLogin } from "./ExplorerNetworkLogin";
import type { NetworkAuthRequest } from "./types";

function requisicao(extra: Partial<NetworkAuthRequest> = {}): NetworkAuthRequest {
  return {
    path: "smb://srv",
    host: "srv",
    share: null,
    mode: "form",
    message: "Informe as credenciais do servidor.",
    savedRejected: false,
    username: null,
    domain: null,
    ...extra,
  };
}

function montar({
  request = requisicao(),
  busy = false,
  onCancel = vi.fn(),
}: { request?: NetworkAuthRequest; busy?: boolean; onCancel?: () => void } = {}) {
  render(
    <ExplorerNetworkLogin
      request={request}
      busy={busy}
      error={null}
      onSubmit={() => undefined}
      onCancel={onCancel}
    />,
  );
  return { onCancel };
}

/**
 * Teclado do login SMB (P1-5): o `Esc` era tratado no `onKeyDown` do `<form>`,
 * então só valia com o foco dentro dele, e o foco inicial era feito à mão com
 * um efeito próprio. Agora as duas regras vêm do `DialogA11y`.
 */
describe("ExplorerNetworkLogin · teclado", () => {
  it("põe o foco no usuário quando ainda não há nome", () => {
    montar();
    expect(screen.getByLabelText("Usuário")).toHaveFocus();
  });

  it("vai direto à senha quando o nome já é conhecido", () => {
    montar({ request: requisicao({ username: "dev" }) });
    expect(screen.getByLabelText("Senha")).toHaveFocus();
  });

  it("fecha no Esc com o foco no botão Entrar", async () => {
    const { onCancel } = montar();
    screen.getByRole("button", { name: "Entrar" }).focus();

    await userEvent.keyboard("{Escape}");

    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("ignora o Esc enquanto conecta", async () => {
    const { onCancel } = montar({ busy: true });

    await userEvent.keyboard("{Escape}");

    expect(onCancel).not.toHaveBeenCalled();
  });

  it("mantém o Tab dentro do diálogo", () => {
    montar();
    const entrar = screen.getByRole("button", { name: "Entrar" });
    entrar.focus();

    fireEvent.keyDown(entrar, { key: "Tab" });

    expect(screen.getByLabelText("Usuário")).toHaveFocus();
  });
});
