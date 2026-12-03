/** Barra lateral: marca, navegacao visivel, acoes de rodape e status local. Extraido do shell (P0-1); recebe estado e handlers por props. */
import { Suspense } from "react";
import { ModuleIcon, PulseMark } from "../Identity";
import { ALL_NAVIGATION_ITEMS, type NavigationItem } from "../appShared";
import type { BetaFeaturesConfig } from "../betaFeatures";
import { VoiceModelSelector } from "../lazyModules";
import type { PlatformCopy } from "../platform";

export type ShellSidebarProps = {
  activeArea: string;
  betaFeatures: BetaFeaturesConfig;
  pc: PlatformCopy;
  setActiveArea: (value: string) => void;
  setShowCloseDialog: (value: boolean) => void;
  visibleNavigationItems: NavigationItem[];
};

export function ShellSidebar({ activeArea, betaFeatures, pc, setActiveArea, setShowCloseDialog, visibleNavigationItems }: ShellSidebarProps) {
  return (
    <>
        <aside className="sidebar">
          <div className="brand">
            <PulseMark />
            <div>
              <h1>Pulse</h1>
              <p>{pc.brandSubtitle}</p>
            </div>
          </div>
          <nav aria-label="Navegação principal">
            <p className="nav-label">MÓDULOS</p>
            <ul>
              {visibleNavigationItems.map(item => (
                <li key={item}>
                  <button
                    aria-current={activeArea === item ? "page" : undefined}
                    className={`nav-item ${activeArea === item ? "active" : ""}`}
                    title={item}
                    onClick={() => setActiveArea(item)}
                  >
                    <ModuleIcon name={item} index={ALL_NAVIGATION_ITEMS.indexOf(item)} />
                    <span className="nav-title">{item}</span>
                  </button>
                </li>
              ))}
            </ul>
          </nav>
          <div className="sidebar-foot">
            <div className="sidebar-actions">
              <button
                type="button"
                className={`about-nav ${activeArea === "Recursos Beta" ? "active" : ""}`}
                aria-current={activeArea === "Recursos Beta" ? "page" : undefined}
                aria-label="Recursos Beta"
                title="Recursos Beta"
                onClick={() => setActiveArea("Recursos Beta")}
              >
                <span aria-hidden="true" className="beta-mark">β</span>
                {(betaFeatures.peripheralBattery ||
                  betaFeatures.customDock ||
                  betaFeatures.pulseRunner ||
                  betaFeatures.pulseAssistant) && (
                  <small className="beta-nav-count">
                    {Number(betaFeatures.peripheralBattery) +
                      Number(betaFeatures.customDock) +
                      Number(betaFeatures.pulseRunner) +
                      Number(betaFeatures.pulseAssistant)}
                  </small>
                )}
              </button>
              <button
                type="button"
                className={`about-nav ${activeArea === "Informações" ? "active" : ""}`}
                aria-current={activeArea === "Informações" ? "page" : undefined}
                aria-label="Sobre o Pulse"
                title="Sobre o Pulse"
                onClick={() => setActiveArea("Informações")}
              >
                <span aria-hidden="true">i</span>
              </button>
              <button
                type="button"
                className="about-nav about-nav-exit"
                aria-label="Sair do Pulse"
                title="Sair do Pulse"
                onClick={() => setShowCloseDialog(true)}
              >
                <span aria-hidden="true">⏻</span>
              </button>
            </div>
            <div className="sidebar-status">
              <span className="connection-state">LOCAL</span>
              <p>
                Sem nuvem
                <br />
                Sem conta
              </p>
            </div>
            {betaFeatures.pulseAssistant && (
              <Suspense fallback={null}>
                <VoiceModelSelector onOpenAssistant={() => setActiveArea("Assistente")} />
              </Suspense>
            )}
          </div>
        </aside>
    </>
  );
}
