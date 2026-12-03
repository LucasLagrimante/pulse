/** Visão geral: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { MiniCapacityBar, SparklineChart } from "../Charts";
import { DiskHealthBadge, FileList, ProcessList, ScanFoldersBar } from "../appComponents";
import { diskCapacityColor, metric } from "../appShared";
import type { DiskCapacityHealth, RecentFile, SystemOverview, TopProcess } from "../appShared";
import type { PlatformCopy } from "../platform";
import type { StartupStats } from "./viewTypes";

export type OverviewViewProps = {
  activeArea: string;
  busy: boolean;
  cpuChartLoading: boolean;
  cpuHistory: number[];
  customFolders: string[];
  diskHealth: DiskCapacityHealth;
  diskPercent: number | null | undefined;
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
  overviewLoading: boolean;
  pc: PlatformCopy;
  processes: TopProcess[];
  ramChartLoading: boolean;
  ramHistory: number[];
  refresh: () => void;
  startupItemsLoaded: boolean;
  startupStats: StartupStats;
  setActiveArea: (value: string) => void;
  setFileCategory: (value: string) => void;
  setFileQuery: (value: string) => void;
  setFileSort: (value: string) => void;
  setNewFolderPath: (value: string) => void;
};

export function OverviewView({ activeArea, busy, cpuChartLoading, cpuHistory, customFolders, diskHealth, diskPercent, fileCategory, fileQuery, fileSort, filesLoading, filteredFiles, folderActionLoading, handleAddCustomFolder, handleRemoveCustomFolder, newFolderPath, openFile, overview, overviewLoading, pc, processes, ramChartLoading, ramHistory, refresh, startupItemsLoaded, startupStats, setActiveArea, setFileCategory, setFileQuery, setFileSort, setNewFolderPath }: OverviewViewProps) {
  return (
    <>
        {activeArea === "Visão geral" && (
          <section className="dashboard">
            <h3 className="sr-only">Painel de telemetria local</h3>
            <div className="metric-grid">
              <span className="sr-only">Inicialização e cobertura</span>
              <button
                aria-label="Abrir desempenho — CPU"
                className="metric-card"
                onClick={() => setActiveArea("Desempenho")}
              >
                <div className="metric-card-top">
                  <p>CPU agora</p>
                  <span className="metric-badge-live">AO VIVO</span>
                </div>
                <strong>{metric(overview?.cpuPercent, "%")}</strong>
                <SparklineChart
                  data={cpuHistory}
                  loading={cpuChartLoading}
                  color="var(--neu-accent)"
                  height={32}
                  showGrid
                  ariaLabel="Gráfico de tendência de CPU"
                />
              </button>
              <button
                className="metric-card"
                onClick={() => setActiveArea("Desempenho")}
              >
                <div className="metric-card-top">
                  <p>Memória RAM</p>
                  <span className="metric-badge-live">AO VIVO</span>
                </div>
                <strong>{metric(overview?.memoryUsedGb, " GB")}</strong>
                <SparklineChart
                  data={ramHistory}
                  loading={ramChartLoading}
                  color="var(--neu-signal-secondary)"
                  height={32}
                  showGrid
                  ariaLabel="Gráfico de tendência de memória RAM"
                />
              </button>
              <button
                className={`metric-card disk-health-card disk-health-${diskHealth}`}
                aria-label={`Abrir armazenamento — ${diskHealth === "critical" ? "espaço crítico" : diskHealth === "warning" ? "armazenamento quase cheio" : "capacidade local"}`}
                onClick={() => setActiveArea("Armazenamento")}
              >
                <div className="metric-card-top">
                  <p>{pc.systemDisk}</p>
                  <DiskHealthBadge health={diskHealth} />
                </div>
                <strong>{metric(overview?.diskUsedGb, " GB")}</strong>
                <MiniCapacityBar
                  usedGb={overview?.diskUsedGb}
                  totalGb={overview?.diskTotalGb}
                  percent={diskPercent}
                  color={diskCapacityColor(diskHealth)}
                  ariaLabel="Gráfico de ocupação de disco"
                  loading={overviewLoading}
                />
              </button>
              <button
                aria-label="Abrir inicialização e segurança"
                className="metric-card"
                onClick={() => setActiveArea("Inicialização e segurança")}
              >
                <div className="metric-card-top">
                  <p>Inicialização</p>
                  <span className="startup-active-badge">
                    {startupItemsLoaded
                      ? `${startupStats.active} ${startupStats.active === 1 ? "ATIVO" : "ATIVOS"}`
                      : "ATIVOS —"}
                  </span>
                </div>
                <strong>{overview?.startupItemCount ?? "—"}</strong>
                <div className="startup-metric-visual" aria-hidden="true">
                  <div className="startup-dots">
                    {Array.from({ length: Math.min(8, overview?.startupItemCount ?? 0) }).map(
                      (_, i) => (
                        <span key={i} className="startup-dot active" />
                      ),
                    )}
                  </div>
                </div>
                <small>{pc.startupDetected}</small>
              </button>
            </div>

            <div className="detail-grid">
              <section className="panel process-panel">
                <div className="panel-title">
                  <h3>Processos com mais RAM</h3>
                  <span className="live-dot">AO VIVO</span>
                </div>
                <ProcessList processes={processes} />
              </section>
              <div className="overview-recent-column">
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
            </div>
          </section>
        )}
    </>
  );
}
