/** Armazenamento: view unificada (Fluxo e Limpeza + Análise de Disco TreeSize). */
import { Suspense } from "react";
import { PulseLoading } from "../Identity";
import { DiskAnalyzer, DiskFlow } from "../lazyModules";
import type { SystemOverview } from "../appShared";
import type { StorageSubTab } from "./viewTypes";

export type StorageViewProps = {
  activeArea: string;
  overview: SystemOverview | undefined;
  storageSubTab: StorageSubTab;
  setStorageSubTab: (value: StorageSubTab) => void;
  isForeground?: boolean | null;
};

export function StorageView({
  activeArea,
  overview,
  storageSubTab,
  setStorageSubTab,
  isForeground = null,
}: StorageViewProps) {
  return (
    <>
      {activeArea === "Armazenamento" && (
        <section className="module-dashboard storage-module">
          <nav className="storage-tabs-bar" aria-label="Ferramentas de armazenamento">
            <button
              type="button"
              className={`storage-tab-btn ${storageSubTab === "flow" ? "active" : ""}`}
              onClick={() => setStorageSubTab("flow")}
            >
              <span>FLUXO E LIMPEZA</span>
              <span className="storage-tab-badge">NOVO</span>
            </button>
            <button
              type="button"
              className={`storage-tab-btn ${storageSubTab === "analyzer" ? "active" : ""}`}
              onClick={() => setStorageSubTab("analyzer")}
            >
              <span>ANÁLISE DE DISCO (TREE SIZE)</span>
            </button>
          </nav>

          {storageSubTab === "flow" && (
            <div className="storage-subview">
              <Suspense fallback={<PulseLoading compact />}>
                <DiskFlow
                  overviewDiskUsedGb={overview?.diskUsedGb}
                  overviewDiskTotalGb={overview?.diskTotalGb}
                  onOpenTreeView={() => setStorageSubTab("analyzer")}
                  isForeground={isForeground}
                />
              </Suspense>
            </div>
          )}

          {storageSubTab === "analyzer" && (
            <div className="storage-subview">
              <Suspense fallback={<PulseLoading compact />}>
                <DiskAnalyzer
                  overviewDiskUsedGb={overview?.diskUsedGb}
                  overviewDiskTotalGb={overview?.diskTotalGb}
                  isForeground={isForeground}
                />
              </Suspense>
            </div>
          )}
        </section>
      )}
    </>
  );
}
