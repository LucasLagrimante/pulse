import { useEffect, type RefObject } from "react";

/**
 * Acessibilidade de diálogo (P1-5): um único lugar para as três regras que
 * todo modal do Pulse precisa cumprir e que, espalhadas por treze arquivos,
 * ficavam sempre pela metade — `Esc` fecha, o foco entra no diálogo e volta
 * para quem o abriu, e `Tab` não escapa para a tela atrás.
 *
 * O hook é deliberadamente sem DOM novo: recebe a `ref` do container que já
 * tem `role="dialog"`, então nenhum diálogo muda de estrutura para adotá-lo.
 * O que é específico de cada tela (fechar, estar ocupado, onde focar) vem por
 * opção, e nada aqui decide layout ou estilo.
 */

const SELETOR_FOCAVEL = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  'summary:not([aria-disabled="true"])',
  '[role="button"]:not([aria-disabled="true"])',
  '[tabindex]:not([tabindex="-1"])',
].join(",");

function focavel(el: Element | null): el is HTMLElement {
  if (!(el instanceof HTMLElement)) return false;
  if (el.getAttribute("aria-disabled") === "true") return false;
  return !el.closest('[hidden], [inert], [aria-hidden="true"]');
}

/** Elementos focáveis do diálogo, na ordem de tabulação. */
export function focaveisDentro(container: HTMLElement | null): HTMLElement[] {
  if (!container) return [];
  return Array.from(container.querySelectorAll(SELETOR_FOCAVEL)).filter(focavel);
}

export type DialogA11yOptions = {
  /** Fecha no `Esc`. Sem isso o atalho fica desligado (ex.: diálogo só informativo). */
  onClose?: (() => void) | undefined;
  /** Enquanto ocupado, `Esc` e o ciclo de `Tab` são ignorados — não se fecha no meio de uma escrita. */
  busy?: boolean;
  /** Foco inicial explícito; default = primeiro focável do diálogo. */
  initialFocus?: RefObject<HTMLElement | null> | null | undefined;
  /** `Tab` circula dentro do diálogo. Default `true`. */
  trapFocus?: boolean;
};

/**
 * Liga `Esc`, foco inicial/restaurado e contenção de `Tab` a um container de
 * diálogo. Pedir ao chamador só o `ref` e o `onClose` é o que faz a regra valer
 * igual em todos os modais, em vez de treze implementações parciais.
 */
export function useDialogA11y(
  ref: RefObject<HTMLElement | null>,
  { onClose, busy = false, initialFocus = null, trapFocus = true }: DialogA11yOptions = {},
): void {
  // Foco: entra no diálogo na montagem e devolve para o gatilho na desmontagem.
  useEffect(() => {
    const container = ref.current;
    const anterior = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const alvo = initialFocus?.current ?? focaveisDentro(container)[0] ?? container;
    if (alvo) {
      if (alvo === container && !container?.hasAttribute("tabindex")) container?.setAttribute("tabindex", "-1");
      alvo.focus({ preventScroll: true });
    }
    return () => {
      if (anterior?.isConnected) anterior.focus({ preventScroll: true });
    };
  }, [ref, initialFocus]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const container = ref.current;

      if (event.key === "Escape") {
        if (busy || !onClose) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
        return;
      }

      if (event.key !== "Tab" || !trapFocus || !container) return;
      const focaveis = focaveisDentro(container);
      if (focaveis.length === 0) {
        event.preventDefault();
        return;
      }
      const primeiro = focaveis[0];
      const ultimo = focaveis[focaveis.length - 1];
      const ativo = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const fora = !ativo || !container.contains(ativo);
      if (event.shiftKey) {
        if (fora || ativo === primeiro) {
          event.preventDefault();
          ultimo.focus();
        }
        return;
      }
      if (fora || ativo === ultimo) {
        event.preventDefault();
        primeiro.focus();
      }
    };

    document.addEventListener("keydown", onKeyDown, true);
    return () => document.removeEventListener("keydown", onKeyDown, true);
  }, [ref, onClose, busy, trapFocus]);
}

/**
 * Ponte para diálogos cujo container já existe no JSX: monta o hook e não
 * desenha nada. Tem que ser um componente separado — `useDialogA11y` lê a `ref`
 * só na montagem, então chamá-lo no corpo de quem renderiza o diálogo
 * condicionalmente ligaria o teclado a um container ainda nulo (o modal abriria
 * sem `Esc` e sem foco). Renderize dentro do próprio diálogo: um componente que
 * devolve `null` não muda o DOM.
 */
export function DialogA11y({
  target,
  ...options
}: { target: RefObject<HTMLElement | null> } & DialogA11yOptions): null {
  useDialogA11y(target, options);
  return null;
}
