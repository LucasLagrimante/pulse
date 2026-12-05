import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { SkeletonRows, SkeletonText, StatePanel } from "./StatePanel";

describe("StatePanel", () => {
  it("marca carregamento como status ocupado", () => {
    render(<StatePanel kind="loading" title="Lendo diretório…" className="fe-empty-state" />);

    const painel = screen.getByRole("status");
    expect(painel).toHaveAttribute("aria-busy", "true");
    expect(painel).toHaveAttribute("data-state", "loading");
    expect(painel).toHaveClass("state-panel", "fe-empty-state");
    expect(painel).toHaveTextContent("Lendo diretório…");
  });

  it("anuncia erro e permissão negada como alerta, sem aria-busy", () => {
    const { rerender } = render(<StatePanel kind="error" title="Falha ao carregar" />);
    expect(screen.getByRole("alert")).toHaveTextContent("Falha ao carregar");
    expect(screen.getByRole("alert")).not.toHaveAttribute("aria-busy");

    rerender(<StatePanel kind="denied" title="Acesso negado" />);
    expect(screen.getByRole("alert")).toHaveTextContent("Acesso negado");
  });

  it("trata vazio e indisponível como status, não como erro", () => {
    const { rerender } = render(<StatePanel kind="empty" title="Nenhum item" />);
    expect(screen.getByRole("status")).toHaveTextContent("Nenhum item");
    expect(screen.queryByRole("alert")).toBeNull();

    rerender(<StatePanel kind="unavailable" title="Não medido" />);
    expect(screen.getByRole("status")).toHaveTextContent("Não medido");
  });

  it("separa descrição, motivo técnico e ações", () => {
    render(
      <StatePanel
        kind="unavailable"
        title="Cota indisponível"
        description="A fonte oficial não retornou percentuais."
        detail="HTTP 503 · provider=codex"
        actions={<button type="button">Tentar novamente</button>}
      />,
    );

    expect(screen.getByText("A fonte oficial não retornou percentuais.")).toHaveClass("state-panel-text");
    expect(screen.getByText("HTTP 503 · provider=codex")).toHaveClass("state-panel-detail");
    expect(screen.getByRole("button", { name: "Tentar novamente" })).toBeInTheDocument();
  });

  it("usa ícone padrão só nos estados de falha e respeita ícone do chamador", () => {
    const { container, rerender } = render(<StatePanel kind="empty" title="Vazio" />);
    expect(container.querySelector(".state-panel-icon")).toBeNull();

    rerender(<StatePanel kind="error" title="Erro" />);
    expect(container.querySelector(".state-panel-icon")).not.toBeNull();

    rerender(<StatePanel kind="error" title="Erro" icon={<span>!</span>} />);
    expect(container.querySelector(".state-panel-icon")).toHaveTextContent("!");
    expect(container.querySelector(".state-panel-icon")).toHaveAttribute("aria-hidden", "true");
  });

  it("permite preservar o anúncio do chamador quando a falha é aviso local", () => {
    render(<StatePanel kind="error" role="status" description="Histórico indisponível." />);

    expect(screen.getByRole("status")).toHaveTextContent("Histórico indisponível.");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("omite partes ausentes sem deixar nó vazio", () => {
    const { container } = render(<StatePanel kind="empty" />);
    expect(container.querySelector(".state-panel-title")).toBeNull();
    expect(container.querySelector(".state-panel-text")).toBeNull();
    expect(container.querySelector(".state-panel-detail")).toBeNull();
    expect(container.querySelector(".state-panel-actions")).toBeNull();
  });
});

describe("SkeletonText / SkeletonRows", () => {
  it("não anuncia blocos isolados de shimmer", () => {
    const { container } = render(<SkeletonText width={80} height={14} />);
    const bloco = container.querySelector(".state-skeleton");
    expect(bloco).toHaveAttribute("aria-hidden", "true");
    expect(bloco).toHaveStyle({ width: "80px", height: "14px" });
  });

  it("anuncia a fileira uma vez como status ocupado", () => {
    render(<SkeletonRows rows={4} label="Carregando serviços" />);

    const fileira = screen.getByRole("status", { name: "Carregando serviços" });
    expect(fileira).toHaveAttribute("aria-busy", "true");
    expect(fileira.querySelectorAll(".state-skeleton")).toHaveLength(4);
  });
});
