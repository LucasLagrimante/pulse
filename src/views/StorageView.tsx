/** Armazenamento: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { PulseLoading } from "../Identity";
import { FileList, ScanFoldersBar } from "../appComponents";
import { Suspense } from "react";
import { DiskAnalyzer, DiskCleanup } from "../lazyModules";
import type { RecentFile, SystemOverview } from "../appShared";
import type { StorageSubTab } from "./viewTypes";

export type StorageViewProps = {
  activeArea: string;
  busy: boolean;
  customFolders: string[];
  fileCategory: string;
  fileQuery: string;
  fileSort: string;
  filesLoading: boolean;
  filteredFiles: RecentFile[];
  folderActionLoading: boolean;
  handleAddCustomFolder: (folderToAdd?: string) => void;
  handleRemoveCustomFolder: (pathToRemove: string) => void;
  newFolderPath: string;
  openFile: (file: RecentFile, location?: boolean) => void;
  overview: SystemOverview | undefined;
  refresh: () => void;
  storageSubTab: StorageSubTab;
  setFileCategory: (value: string) => void;
  setFileQuery: (value: string) => void;
  setFileSort: (value: string) => void;
  setNewFolderPath: (value: string) => void;
  setStorageSubTab: (value: StorageSubTab) => void;
};

export function StorageView({ activeArea, busy, customFolders, fileCategory, fileQuery, fileSort, filesLoading, filteredFiles, folderActionLoading, handleAddCustomFolder, handleRemoveCustomFolder, newFolderPath, openFile, overview, refresh, storageSubTab, setFileCategory, setFileQuery, setFileSort, setNewFolderPath, setStorageSubTab }: StorageViewProps) {
  return (
    <>
        {activeArea === "Armazenamento" && (
          <section className="module-dashboard storage-module">
            <nav className="storage-tabs-bar" aria-label="Ferramentas de armazenamento">
              <button
                type="button"
                className={`storage-tab-btn ${storageSubTab === "analyzer" ? "active" : ""}`}
                onClick={() => setStorageSubTab("analyzer")}
              >
                <span>ANÁLISE DE DISCO (TREE SIZE)</span>
                <span className="storage-tab-badge">NOVO</span>
              </button>
              <button
                type="button"
                className={`storage-tab-btn ${storageSubTab === "recent" ? "active" : ""}`}
                onClick={() => setStorageSubTab("recent")}
              >
                <span>ARQUIVOS RECENTES</span>
              </button>
              <button
                type="button"
                className={`storage-tab-btn ${storageSubTab === "cleanup" ? "active" : ""}`}
                onClick={() => setStorageSubTab("cleanup")}
              >
                <span>LIMPEZA DE DISCO</span>
                <span className="storage-tab-badge">SEGURO</span>
              </button>
            </nav>

            <div className="storage-subview" hidden={storageSubTab !== "analyzer"}>
              <Suspense fallback={<PulseLoading compact />}>
                <DiskAnalyzer
                  overviewDiskUsedGb={overview?.diskUsedGb}
                  overviewDiskTotalGb={overview?.diskTotalGb}
                />
              </Suspense>
            </div>

            <div className="storage-subview" hidden={storageSubTab !== "recent"}>
              <ScanFoldersBar
                customFolders={customFolders}
                newFolderPath={newFolderPath}
                loading={folderActionLoading}
                onNewFolderPathChange={setNewFolderPath}
                onAddFolder={handleAddCustomFolder}
                onRemoveFolder={handleRemoveCustomFolder}
              />
              <FileList
                files={filteredFiles}
                busy={busy || filesLoading}
                fileQuery={fileQuery}
                fileCategory={fileCategory}
                fileSort={fileSort}
                onQueryChange={setFileQuery}
                onCategoryChange={setFileCategory}
                onSortChange={setFileSort}
                onRefresh={() => void refresh()}
                onOpen={openFile}
              />
            </div>

            <div className="storage-subview" hidden={storageSubTab !== "cleanup"}>
              <Suspense fallback={<PulseLoading compact />}>
                <DiskCleanup />
              </Suspense>
            </div>
          </section>
        )}
    </>
  );
}
