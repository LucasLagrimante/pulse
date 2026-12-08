import { useCallback, useEffect, useRef, useState } from "react";

import type { ToastStatus } from "../appComponents";

/**
 * Estado do toast da janela principal.
 *
 * O auto-dismiss vive num timer que precisa morrer junto com a janela. No jsdom o teste pode
 * terminar antes do prazo, o timer órfão dispara depois do desmonte e o `setState` acessa o
 * `window` já inexistente (`ReferenceError: window is not defined` no CI). Guardar o id num ref
 * permite limpar o timer no unmount e antes de agendar o próximo.
 */
export function useToast() {
  const [toast, setToast] = useState<ToastStatus | null>(null);
  const timerRef = useRef<number | null>(null);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  useEffect(() => clearTimer, [clearTimer]);

  const dismissToast = useCallback(() => {
    clearTimer();
    setToast(null);
  }, [clearTimer]);

  const showToast = useCallback(
    (type: ToastStatus["type"], message: string, autoDismissMs?: number) => {
      clearTimer();
      setToast({ type, message });
      if (!autoDismissMs) {
        return;
      }
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        setToast(current => (current?.message === message ? null : current));
      }, autoDismissMs);
    },
    [clearTimer],
  );

  return { toast, showToast, dismissToast };
}
