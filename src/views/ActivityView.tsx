/** Atividade: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { ActivityProcessTable } from "../ActivityProcessTable";
import { TOP_PROCESS_LIMIT, processSortColumnLabel } from "../appShared";
import type { ProcessSortColumn, ProcessSortDirection, SystemOverview, TopProcess } from "../appShared";

export type ActivityViewProps = {
  activeArea: string;
  handleProcessSort: (column: ProcessSortColumn) => void;
  overview: SystemOverview | undefined;
  processSort: ProcessSortColumn;
  processSortDirection: ProcessSortDirection;
  sortedProcesses: TopProcess[];
  terminatingProcessId: number | null;
  setProcessToClose: (value: TopProcess | null) => void;
};

export function ActivityView({ activeArea, handleProcessSort, overview, processSort, processSortDirection, sortedProcesses, terminatingProcessId, setProcessToClose }: ActivityViewProps) {
  return (
    <>
        {activeArea === "Atividade" && (
          <section className="module-dashboard">
            <section className="panel tall-panel">
              <div className="panel-title">
                <div
                  className="panel-title-copy"
                  title="Passe o mouse sobre uma linha para ver a ação dela"
                >
                  <h3>Grupos monitorados</h3>
                  <small>
                    Até {TOP_PROCESS_LIMIT} grupos ordenados por {processSortColumnLabel[processSort]}
                  </small>
                </div>
                <span className="live-dot">AO VIVO</span>
              </div>
              <ActivityProcessTable
                processes={sortedProcesses}
                limit={TOP_PROCESS_LIMIT}
                memoryTotalGb={overview?.memoryTotalGb}
                onTerminate={setProcessToClose}
                terminatingId={terminatingProcessId}
                sortBy={processSort}
                sortDirection={processSortDirection}
                onSortChange={handleProcessSort}
              />
            </section>
          </section>
        )}
    </>
  );
}
