/** Barra de comando: estado de coleta, toggles e acoes rapidas. Extraido do shell (P0-1); recebe estado e handlers por props. */
import { PrivilegeIndicator } from "../PrivilegeIndicator";
import { Moon, Sun } from "lucide-react";
import type { SystemOverview } from "../appShared";
import type { PlatformCopy } from "../platform";

export type ShellCommandBarProps = {
  autoUpdateEnabled: boolean;
  debugEnabled: boolean;
  handleMinimizeToTray: (remember?: boolean) => void;
  theme: "light" | "dark";
  toggleTheme: () => void;
  overview: SystemOverview | undefined;
  pc: PlatformCopy;
  refresh: () => void;
  startupEnabled: boolean;
  toggleAutoUpdate: (enabled: boolean) => void;
  toggleDebug: (enabled: boolean) => void;
  togglePulse: (enabled: boolean) => void;
};

export function ShellCommandBar({ autoUpdateEnabled, debugEnabled, handleMinimizeToTray, overview, pc, refresh, startupEnabled, theme, toggleAutoUpdate, toggleDebug, togglePulse, toggleTheme }: ShellCommandBarProps) {
  return (
    <>
          <header className="command-bar">
            <div>
              <span>HOST</span>
              <b>ESTAÇÃO LOCAL</b>
            </div>
            <div>
              <span>COLETA</span>
              <b className={overview ? "state-good" : "state-pending"}>
                {overview ? "ATIVA" : "INICIANDO"}
              </b>
            </div>
            <PrivilegeIndicator />
            <label className="header-toggle">
              <span>{pc.startWithOs}</span>
              <input
                aria-label={pc.startWithOsAria}
                type="checkbox"
                checked={startupEnabled}
                onChange={e => void togglePulse(e.target.checked)}
              />
            </label>
            <label
              className="header-toggle"
              title="Verificar e instalar novas versões do Pulse automaticamente ao iniciar"
            >
              <span>ATUALIZAR AO INICIAR</span>
              <input
                aria-label="Atualizar ao iniciar"
                type="checkbox"
                checked={autoUpdateEnabled}
                onChange={e => void toggleAutoUpdate(e.target.checked)}
              />
            </label>
            <label className="header-toggle">
              <span>DEBUG</span>
              <input
                aria-label="Modo Debug"
                type="checkbox"
                checked={debugEnabled}
                onChange={e => void toggleDebug(e.target.checked)}
              />
            </label>
            <button
              type="button"
              className="theme-toggle-button"
              aria-label={`Alternar para tema ${theme === "light" ? "escuro" : "claro"}`}
              title={`Tema atual: ${theme === "light" ? "Claro (Porcelain)" : "Escuro (Obsidian)"}. Clique para alternar.`}
              onClick={toggleTheme}
            >
              {theme === "light" ? (
                <>CLARO <Sun className="theme-toggle-icon" size={16} aria-hidden="true" /></>
              ) : (
                <>ESCURO <Moon className="theme-toggle-icon" size={16} aria-hidden="true" /></>
              )}
            </button>
            <button
              type="button"
              aria-label="Minimizar para o tray icon"
              className="tray-minimize-button"
              title="Minimizar para a área de notificação da barra de tarefas"
              onClick={() => void handleMinimizeToTray()}
            >
              BANDEJA 🗕
            </button>
            <button className="refresh-button" onClick={() => void refresh()}>
              RELER DADOS <span>↻</span>
            </button>
          </header>
    </>
  );
}
