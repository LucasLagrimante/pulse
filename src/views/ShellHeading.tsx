/** Cabecalho do modulo ativo (eyebrow/titulo/intro). Extraido do shell (P0-1); recebe estado e handlers por props. */
import { ALL_NAVIGATION_ITEMS } from "../appShared";
import type { ModuleCopy, NavigationItem, SystemOverview } from "../appShared";

export type ShellHeadingProps = {
  activeArea: string;
  module: ModuleCopy;
  overview?: SystemOverview;
};

export function ShellHeading({ activeArea, module }: ShellHeadingProps) {
  return (
    <>
          <div className={`overview-heading${activeArea === "Armazenamento" ? " storage-overview-heading" : ""}`}>
            <div>
              <p className="eyebrow">
                {module.eyebrow} /{" "}
                {activeArea === "Informações"
                  ? "INFO"
                  : activeArea === "Recursos Beta"
                    ? "BETA"
                    : `0${ALL_NAVIGATION_ITEMS.indexOf(activeArea as NavigationItem) + 1}`}
              </p>
              <h2>{module.title}</h2>
            </div>
            <p className="intro">{module.intro}</p>
          </div>
    </>
  );
}
