import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./LinuxSplash.css";

const FADE_EVENT = "pulse://splash-fade";

// Geometria da PulseMark (viewBox 48). Os traços usam pathLength="1" para que a
// animação do sinal cubra exatamente o contorno, qualquer que seja o seu tamanho.
const RAIL_D = "M8 34V14a6 6 0 0 1 6-6h20a6 6 0 0 1 6 6v20a6 6 0 0 1-6 6H20";
const SIGNAL_D = "M4 26h10l5-12v24l7-20 4 8h14";

/** Avisa o Rust que o traço terminou: ele só revela a `main` depois disso. */
function reportDrawn() {
  void Promise.resolve(invoke("splash_drawn")).catch(() => undefined);
}

/**
 * Splash do Linux (janela `splash`): só a marca, sem fundo, texto ou botão, como a
 * splash nativa do Windows. O Rust espera o fim do traço (`splash_drawn`) para
 * abrir a `main`, dispara o fade e fecha a janela.
 */
export function LinuxSplash() {
  const [fading, setFading] = useState(false);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen(FADE_EVENT, () => setFading(true))
      .then(stop => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  return (
    <div className={`linux-splash${fading ? " is-fading" : ""}`} role="status" aria-label="Iniciando o Pulse">
      <svg className="linux-splash-mark" viewBox="0 0 48 48" fill="none" aria-hidden="true">
        <path className="linux-splash-rail" d={RAIL_D} pathLength={1} />
        <path className="linux-splash-signal" d={SIGNAL_D} pathLength={1} onAnimationEnd={reportDrawn} />
      </svg>
    </div>
  );
}
