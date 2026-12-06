/** Debug: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { debugCategoryLabel, debugOperationLabel } from "../appShared";
import type { DebugAuditInfo, DebugEntry, DebugEventGroup } from "../appShared";
import type { DebugStats } from "./viewTypes";
import { StatePanel } from "../ui/StatePanel";

export type DebugViewProps = {
  activeArea: string;
  clearDebugAudit: () => void;
  copyDebugAudit: () => void;
  debugAuditInfo: DebugAuditInfo | undefined;
  debugCategories: string[];
  debugCategory: string;
  debugEnabled: boolean;
  debugLoading: boolean;
  debugLog: DebugEntry[];
  debugOutcome: "all" | "ok" | "error";
  debugQuery: string;
  debugStats: DebugStats;
  exportDebugAudit: () => void;
  filteredDebugLog: DebugEntry[];
  groupedDebugLog: DebugEventGroup[];
  loadDebugAudit: () => void;
  toggleDebug: (enabled: boolean) => void;
  setDebugCategory: (value: string) => void;
  setDebugOutcome: (value: "all" | "ok" | "error") => void;
  setDebugQuery: (value: string) => void;
};

export function DebugView({ activeArea, clearDebugAudit, copyDebugAudit, debugAuditInfo, debugCategories, debugCategory, debugEnabled, debugLoading, debugLog, debugOutcome, debugQuery, debugStats, exportDebugAudit, filteredDebugLog, groupedDebugLog, loadDebugAudit, toggleDebug, setDebugCategory, setDebugOutcome, setDebugQuery }: DebugViewProps) {
  return (
    <>
        {activeArea === "Debug" && (
          <section className="module-dashboard debug-dashboard">
            <section className="panel debug-overview">
              <div className="debug-overview-heading">
                <div className="debug-control-copy">
                  <div className={`debug-live-indicator ${debugEnabled ? "is-active" : ""}`}>
                    <span aria-hidden="true" />
                    {debugEnabled ? "AUDITORIA ATIVA" : "AUDITORIA PAUSADA"}
                  </div>
                  <h3>Registro técnico da execução</h3>
                  <p>
                    Operações instrumentadas, duração e resultado — sem inspecionar arquivos ou enviar dados.
                  </p>
                </div>
                <label className="debug-switch">
                  <span>{debugEnabled ? "Registrando" : "Pausado"}</span>
                  <input
                    aria-label="Modo Debug"
                    type="checkbox"
                    checked={debugEnabled}
                    onChange={e => void toggleDebug(e.target.checked)}
                  />
                </label>
              </div>

              <div className="debug-summary">
                <section className="debug-stats" aria-label="Resumo da auditoria">
                  <article className="debug-stat"><span>EVENTOS</span><strong>{debugStats.total}</strong><small>nesta execução</small></article>
                  <article className={`debug-stat ${debugStats.errors ? "has-error" : ""}`}><span>FALHAS</span><strong>{debugStats.errors}</strong><small>resultado técnico</small></article>
                  <article className="debug-stat"><span>TEMPO MÉDIO</span><strong>{debugStats.average != null ? `${debugStats.average} ms` : "—"}</strong><small>operações medidas</small></article>
                  <article className="debug-stat"><span>MAIS LENTA</span><strong>{debugStats.slowest != null ? `${debugStats.slowest} ms` : "—"}</strong><small>nesta execução</small></article>
                </section>

                <section className="debug-transparency" aria-label="Escopo e privacidade da auditoria">
                  <div><span>VERSÃO / PLATAFORMA</span><strong>{debugAuditInfo ? `${debugAuditInfo.applicationVersion} · ${debugAuditInfo.platform}` : "Consultando…"}</strong></div>
                  <div><span>RETENÇÃO</span><strong>{debugAuditInfo ? `${debugAuditInfo.entryCount} de ${debugAuditInfo.retentionLimit} eventos` : "Consultando…"}</strong></div>
                  <div><span>PERSISTÊNCIA REAL</span><strong>{debugAuditInfo?.persistence ?? "Somente a execução atual"}</strong></div>
                  {debugAuditInfo?.enabled && debugAuditInfo.logDirectory && (
                    <div><span>PASTA DOS LOGS</span><strong className="debug-log-directory">{debugAuditInfo.logDirectory}</strong></div>
                  )}
                  <div><span>RESIDÊNCIA DOS DADOS</span><strong>{debugAuditInfo?.dataResidency ?? "Local neste computador"}</strong></div>
                </section>
              </div>
            </section>

            <section className="panel debug-events-panel">
              <div className="debug-toolbar">
                <div>
                  <p className="eyebrow">TRILHA DE EVENTOS</p>
                  <h3>
                    {filteredDebugLog.length} {filteredDebugLog.length === 1 ? "evento visível" : "eventos visíveis"}
                    {groupedDebugLog.length < filteredDebugLog.length && <small className="debug-group-summary"> · {groupedDebugLog.length} grupos</small>}
                  </h3>
                </div>
                <div className="debug-actions">
                  <button type="button" onClick={() => void loadDebugAudit()} disabled={debugLoading}>{debugLoading ? "LENDO…" : "ATUALIZAR"}</button>
                  <button type="button" onClick={() => void copyDebugAudit()} disabled={!debugLog.length}>COPIAR JSON</button>
                  <button type="button" onClick={exportDebugAudit} disabled={!debugLog.length}>EXPORTAR</button>
                  <button type="button" className="danger" onClick={() => void clearDebugAudit()} disabled={!debugLog.length}>LIMPAR</button>
                </div>
              </div>
              <div className="debug-filters">
                <input aria-label="Buscar na auditoria" value={debugQuery} onChange={e => setDebugQuery(e.target.value)} placeholder="Buscar operação, mensagem ou origem…" />
                <select aria-label="Filtrar resultado" value={debugOutcome} onChange={e => setDebugOutcome(e.target.value as "all" | "ok" | "error")}>
                  <option value="all">Todos os resultados</option>
                  <option value="ok">Somente concluídos</option>
                  <option value="error">Somente falhas</option>
                </select>
                <select aria-label="Filtrar categoria" value={debugCategory} onChange={e => setDebugCategory(e.target.value)}>
                  <option value="all">Todas as categorias</option>
                  {debugCategories.map(category => <option key={category} value={category}>{debugCategoryLabel(category)}</option>)}
                </select>
              </div>
              <div className="debug-event-list" aria-live="polite">
                {groupedDebugLog.length ? groupedDebugLog.map((group, index) => {
                  const entry = group.entries[0];
                  const oldestEntry = group.entries[group.entries.length - 1];
                  const grouped = group.entries.length > 1;
                  const totalDuration = group.entries.reduce(
                    (total, occurrence) => total + (Number.isFinite(occurrence.durationMs) ? occurrence.durationMs : 0),
                    0,
                  );
                  const isError = group.outcome === "error";
                  return (
                    <article
                      className={`debug-event${grouped ? " is-grouped" : ""}${isError ? " is-error" : ""}`}
                      key={`${group.key}-${entry.sequence ?? index}`}
                      aria-label={`${debugOperationLabel(group.operation)}${grouped ? `, ${group.entries.length} ocorrências agrupadas` : ""}`}
                    >
                      <div className="debug-event-marker" aria-hidden="true" />
                      <div className="debug-event-main">
                        <div className="debug-event-heading">
                          <span className={`debug-outcome ${isError ? "is-error" : ""}`}>{isError ? "FALHA" : "OK"}</span>
                          <strong>{debugOperationLabel(group.operation)}</strong>
                          <code>{group.operation}</code>
                          {grouped && <span className="debug-group-count">{group.entries.length} ocorrências</span>}
                        </div>
                        <p>{entry.message}</p>
                        {(entry.stage || entry.detail || entry.context) && (
                          <dl className="debug-event-diagnostic">
                            {entry.stage && <><dt>ETAPA</dt><dd><code>{entry.stage}</code></dd></>}
                            {entry.detail && <><dt>DETALHE</dt><dd>{entry.detail}</dd></>}
                            {entry.context && <><dt>CONTEXTO</dt><dd><code>{entry.context}</code></dd></>}
                          </dl>
                        )}
                        <div className="debug-event-meta">
                          {grouped ? (
                            <>
                              <span>Última: {new Date(entry.timestampUnixMs).toLocaleString("pt-BR")}</span>
                              <span>Primeira: {new Date(oldestEntry.timestampUnixMs).toLocaleString("pt-BR")}</span>
                            </>
                          ) : <span>{new Date(entry.timestampUnixMs).toLocaleString("pt-BR")}</span>}
                          <span>{debugCategoryLabel(group.category)}</span>
                          <span>{group.source ?? "rust-backend"}</span>
                          {!grouped && entry.sequence != null && <span>#{entry.sequence}</span>}
                        </div>
                        {grouped && (
                          <div className="debug-group-grid" aria-label="Ocorrências do grupo">
                            {group.entries.map((occurrence, occurrenceIndex) => (
                              <div className="debug-group-item" key={`${occurrence.sequence ?? occurrenceIndex}-${occurrence.timestampUnixMs}`}>
                                <div className="debug-group-item-meta">
                                  <span>{occurrence.sequence != null ? `#${occurrence.sequence}` : `#${occurrenceIndex + 1}`}</span>
                                  <time dateTime={new Date(occurrence.timestampUnixMs).toISOString()}>{new Date(occurrence.timestampUnixMs).toLocaleTimeString("pt-BR")}</time>
                                  <strong>{occurrence.durationMs} ms</strong>
                                </div>
                                <p>{occurrence.message}</p>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                      <strong className="debug-duration">{grouped ? `${totalDuration} ms total` : `${entry.durationMs} ms`}</strong>
                    </article>
                  );
                }) : (
                <StatePanel
                  kind="empty"
                  className="debug-empty"
                  title={
                    <strong>
                      {debugLog.length
                        ? "Nenhum evento corresponde aos filtros."
                        : "Nenhum evento registrado nesta execução."}
                    </strong>
                  }
                  description={
                    debugEnabled
                      ? "Use o Pulse normalmente e atualize esta trilha para ver as operações instrumentadas."
                      : "Ative a auditoria para registrar as próximas operações."
                  }
                />
                )}
              </div>
            </section>
          </section>
        )}
    </>
  );
}
