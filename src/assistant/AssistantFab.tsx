import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { PulseMark } from "../Identity";
import { ASSISTANT_STATE_EVENT, assistantApi, errorText, sanitizeOverlayState, type OverlayPhase } from "./assistantApi";
import "./AssistantFab.css";

const FAB_LABEL: Record<OverlayPhase, string> = {
  idle: "Falar com o assistente",
  listening: "Ouvindo — clique para cancelar",
  transcribing: "Entendendo o que você disse",
  thinking: "Pensando — clique para interromper",
  answer: "Respondendo — clique para falar de novo",
  error: "Tentar de novo",
};

/**
 * Botão flutuante do assistente dentro do app: mesmo efeito do atalho global.
 * A resposta aparece no overlay do sistema (canto inferior direito da tela).
 */
export function AssistantFab({ hotkeyLabel }: { hotkeyLabel?: string }) {
  const [phase, setPhase] = useState<OverlayPhase>("idle");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<unknown>(ASSISTANT_STATE_EVENT, event => setPhase(sanitizeOverlayState(event.payload).phase))
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!error) return;
    const timer = window.setTimeout(() => setError(null), 5000);
    return () => window.clearTimeout(timer);
  }, [error]);

  const press = async () => {
    setError(null);
    try {
      await assistantApi.toggleListening();
    } catch (err) {
      setError(errorText(err, "Não foi possível chamar o assistente."));
    }
  };

  const title = hotkeyLabel ? `${FAB_LABEL[phase]} (${hotkeyLabel})` : FAB_LABEL[phase];

  return (
    <div className="assistant-fab-wrap">
      {error && (
        <p className="assistant-fab-error" role="alert">
          {error}
        </p>
      )}
      <button
        type="button"
        className={`assistant-fab is-${phase}`}
        aria-label={FAB_LABEL[phase]}
        title={title}
        onClick={() => void press()}
      >
        <span className="assistant-fab-ring" aria-hidden="true" />
        <span className="assistant-fab-core">
          <PulseMark animated={phase === "thinking" || phase === "transcribing"} />
        </span>
      </button>
    </div>
  );
}
