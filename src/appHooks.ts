/** Hooks de janela usados pelo shell e pelo flyout do tray. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

export function useWindowForeground(): boolean | null {
  const [isForeground, setIsForeground] = useState<boolean | null>(null);

  useEffect(() => {
    let disposed = false;
    let receivedNativeEvent = false;
    let unlisten: (() => void) | undefined;

    listen<boolean>("pulse://foreground-changed", event => {
      receivedNativeEvent = true;
      setIsForeground(event.payload === true);
    })
      .then(cleanup => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => undefined);

    invoke<boolean>("is_current_window_foreground")
      .then(active => {
        if (!disposed && !receivedNativeEvent) {
          // O fallback mantém os testes/web preview funcionais; no Tauri o comando sempre retorna boolean.
          setIsForeground(typeof active === "boolean" ? active : true);
        }
      })
      .catch(() => {
        if (!disposed && !receivedNativeEvent) setIsForeground(true);
      });

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  return isForeground;
}

export function useNeumorphicTheme(): ["light" | "dark", () => void] {
  const [theme, setTheme] = useState<"light" | "dark">(() => {
    try {
      const saved = localStorage.getItem("pulse-theme");
      if (saved === "dark" || saved === "light") return saved;
    } catch {}
    return "light";
  });
  const themeSwitchToken = useRef(0);

  // Aplicado antes da pintura para o tema nunca aparecer atrasado em relação ao
  // botão. A classe .theme-switching desliga as transições só neste recálculo,
  // evitando o cross-fade lento das cores e sombras do shell.
  useLayoutEffect(() => {
    const root = document.documentElement;
    const ticket = ++themeSwitchToken.current;
    // Mantém as transições desligadas até o novo tema ser efetivamente pintado;
    // religá-las antes disso faria o navegador animar o cross-fade. Dois frames
    // garantem que o tema novo já foi pintado sem transição.
    root.classList.add("theme-switching");
    root.setAttribute("data-theme", theme);
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => {
        if (themeSwitchToken.current === ticket) root.classList.remove("theme-switching");
      });
    });

    try {
      localStorage.setItem("pulse-theme", theme);
    } catch {}

    // O ícone nativo vive fora do WebView e precisa acompanhar a escolha feita
    // no shell. Falhas aqui não podem impedir a interface de trocar de tema.
    void Promise.resolve(invoke("set_tray_icon_theme", { theme })).catch(() => undefined);
  }, [theme]);

  useEffect(() => {
    const handleStorage = (event: StorageEvent) => {
      if (event.key !== "pulse-theme" || (event.newValue !== "light" && event.newValue !== "dark")) return;
      setTheme(event.newValue);
    };
    window.addEventListener("storage", handleStorage);
    return () => window.removeEventListener("storage", handleStorage);
  }, []);

  const toggleTheme = () => {
    setTheme(prev => (prev === "light" ? "dark" : "light"));
  };

  return [theme, toggleTheme];
}
