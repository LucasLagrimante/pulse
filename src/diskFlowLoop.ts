/** Decisão de rodar o laço de `requestAnimationFrame` do Sankey (função pura). */

export type FlowLoopConditions = {
  /** Usuário pediu menos movimento no sistema. */
  reducedMotion: boolean;
  /** Documento oculto (janela na bandeja/minimizada). */
  documentHidden: boolean;
  /** Janela em primeiro plano. `null`/`undefined` mantém o comportamento antigo. */
  isForeground: boolean | null | undefined;
};

/**
 * O canvas do fluxo de disco repinta a cada frame enquanto o laço está vivo.
 * Ele só faz sentido com o documento visível e a janela em primeiro plano: com
 * a janela visível atrás de outra ou na bandeja o laço para em vez de queimar
 * renderer + gpu sem ninguém olhando.
 */
export function shouldAnimateFlow({
  reducedMotion,
  documentHidden,
  isForeground,
}: FlowLoopConditions): boolean {
  if (reducedMotion || documentHidden) return false;
  return isForeground !== false;
}
