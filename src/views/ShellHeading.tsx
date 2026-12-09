/** Cabecalho do modulo ativo (posicao/titulo/intro). Extraido do shell (P0-1); recebe estado e handlers por props. */
import { ALL_NAVIGATION_ITEMS } from "../appShared";
import type { ModuleCopy, NavigationItem, SystemOverview } from "../appShared";

export type ShellHeadingProps = {
  activeArea: string;
  module: ModuleCopy;
  overview?: SystemOverview;
};

/**
 * Posicao do modulo na dobra. O nome da tela ja aparece na navegacao e no
 * titulo; repeti-lo em caixa alta aqui era a terceira copia na mesma dobra.
 */
export function moduleEyebrow(activeArea: string): string {
  if (activeArea === "Informações") return "INFO";
  if (activeArea === "Recursos Beta") return "BETA";
  const index = ALL_NAVIGATION_ITEMS.indexOf(activeArea as NavigationItem) + 1;
  return `MÓDULO ${String(index).padStart(2, "0")}`;
}

export function ShellHeading({ activeArea, module }: ShellHeadingProps) {
  return (
    <div className={`overview-heading${activeArea === "Armazenamento" ? " storage-overview-heading" : ""}`}>
      <div>
        <p className="eyebrow">{moduleEyebrow(activeArea)}</p>
        <h2>{module.title}</h2>
      </div>
      <p className="intro">{module.intro}</p>
    </div>
  );
}
