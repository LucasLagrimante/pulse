import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { PulseMark } from "./Identity";
import "./LinuxSplash.css";

const FADE_EVENT = "pulse://splash-fade";

/**
 * Splash do Linux (janela `splash`): só a marca animada, sem fundo, sem texto e sem
 * botão, como a splash nativa do Windows. O Rust dispara o fade ao abrir a `main`
 * e fecha a janela logo depois.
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
      <PulseMark animated />
    </div>
  );
}
