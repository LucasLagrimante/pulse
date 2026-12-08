/** Inicialização e segurança: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { formatStartupDuration } from "../appComponents";
import { Info, Search } from "lucide-react";

import type { StartupItem } from "../appShared";
import { StatePanel } from "../ui/StatePanel";
import type { PlatformCopy } from "../platform";
import type { StartupSort, StartupStats } from "./viewTypes";

const STARTUP_SORT_COLUMNS: { id: "name" | "slowest" | "status"; label: string; hint: string; start?: boolean }[] = [
  { id: "name", label: "Programa", hint: "Ordenar por nome (A-Z)", start: true },
  { id: "slowest", label: "Impacto", hint: "Mais lentos primeiro" },
  { id: "status", label: "Estado", hint: "Ativados primeiro" },
];

/** Metodologia da coleta: fica no title do ícone de ajuda, não ocupa a dobra. */
const STARTUP_SOURCES_FALLBACK =
  "Registro HKCU/HKLM, pasta Inicializar e pacotes do Windows. Ativar e desativar usa o StartupApproved, o mesmo do Gerenciador de Tarefas; impacto medido pelo log de desempenho de boot.";

export type StartupViewProps = {
  activeArea: string;
  filteredStartupItems: StartupItem[];
  handleToggleStartup: (item: StartupItem, nextChecked: boolean) => void;
  loadStartupItems: () => void;
  pc: PlatformCopy;
  startupItemsLoaded: boolean;
  startupLoadError: string;
  startupSearch: string;
  startupSort: StartupSort;
  startupStats: StartupStats;
  setStartupSearch: (value: string) => void;
  setStartupSort: (value: StartupSort) => void;
};

export function StartupView({ activeArea, filteredStartupItems, handleToggleStartup, loadStartupItems, pc, startupItemsLoaded, startupLoadError, startupSearch, startupSort, startupStats, setStartupSearch, setStartupSort }: StartupViewProps) {
  const startupSources = pc.startupSources || STARTUP_SOURCES_FALLBACK;
  return (
    <>
        {activeArea === "Inicialização e segurança" && (
          <section className="module-dashboard st-hub" aria-label="Inicialização e segurança">
            <div className="dt dt--startup">
              <div className="dt-toolbar">
                <div className="dt-toolbar-start">
                  <label className="dt-search">
                    <Search size={15} aria-hidden="true" />
                    <input
                      type="search"
                      placeholder="Filtrar por nome, comando ou origem"
                      value={startupSearch}
                      onChange={e => setStartupSearch(e.target.value)}
                      aria-label="Buscar itens de inicialização"
                    />
                  </label>
                  <span className="st-sources" role="img" aria-label={startupSources} title={startupSources}>
                    <Info size={14} aria-hidden="true" />
                  </span>
                </div>
                <dl className="dt-summary" aria-label="Resumo dos itens de inicialização">
                  <div>
                    <dt>Itens</dt>
                    <dd>{startupItemsLoaded ? startupStats.total : "—"}</dd>
                  </div>
                  <div>
                    <dt>Ativados</dt>
                    <dd className="st-summary-active">{startupItemsLoaded ? startupStats.active : "—"}</dd>
                  </div>
                  <div>
                    <dt>Desativados</dt>
                    <dd>{startupItemsLoaded ? startupStats.disabled : "—"}</dd>
                  </div>
                  <div>
                    <dt>Alto impacto</dt>
                    <dd className={startupStats.slowest > 0 ? "st-summary-slow" : undefined}>
                      {startupItemsLoaded ? startupStats.slowest : "—"}
                    </dd>
                  </div>
                </dl>
              </div>

              {startupStats.slowest > 0 && (
                <div className="startup-alert" role="note">
                  <p>
                    <strong>{startupStats.slowest} {startupStats.slowest === 1 ? "aplicativo de alto impacto detectado" : "aplicativos de alto impacto detectados"}.</strong> Desative os que você não usa para acelerar o boot.
                  </p>
                </div>
              )}

              <div className="dt-table">
                <div className="dt-head">
                  {STARTUP_SORT_COLUMNS.map(({ id, label, hint, start }) => {
                    const isActive = startupSort === id;
                    return (
                      <button
                        key={id}
                        type="button"
                        className={`dt-sort${start ? " is-start" : ""}${isActive ? " is-active" : ""}`}
                        aria-label={`Ordenar por ${label.toLowerCase()}`}
                        aria-pressed={isActive}
                        title={isActive ? "Voltar à ordem recomendada (ativos e mais lentos primeiro)" : hint}
                        onClick={() => setStartupSort(isActive ? "recommended" : id)}
                      >
                        {label}
                        {isActive && (
                          <span className="dt-sort-arrow" aria-hidden="true">
                            {id === "name" ? "↑" : "↓"}
                          </span>
                        )}
                      </button>
                    );
                  })}
                  <span className="dt-center" aria-hidden="true">Iniciar</span>
                </div>

                {startupLoadError && !startupItemsLoaded ? (
                  <StatePanel
                    kind="error"
                    className="dt-empty"
                    description={<>Não foi possível ler os itens de inicialização: {startupLoadError}</>}
                    actions={
                      <button type="button" className="dt-empty-reset" onClick={() => void loadStartupItems()}>
                        Tentar de novo
                      </button>
                    }
                  />
                ) : !startupItemsLoaded ? (
                  <StatePanel kind="loading" className="dt-empty" description={pc.startupReading} />
                ) : filteredStartupItems.length === 0 ? (
                  <StatePanel
                    kind="empty"
                    className="dt-empty"
                    description={
                      startupSearch.trim()
                        ? <>Nenhum item corresponde a “{startupSearch.trim()}”.</>
                        : "Nenhum item de inicialização encontrado."
                    }
                    actions={
                      startupSearch.trim() ? (
                        <button type="button" className="dt-empty-reset" onClick={() => setStartupSearch("")}>
                          Limpar filtro
                        </button>
                      ) : undefined
                    }
                  />
                ) : (
                  <ul className="dt-list" role="list">
                    {filteredStartupItems.map(item => {
                      const isHigh =
                        item.impact === "Alto impacto" ||
                        (item.startupTimeMs != null && item.startupTimeMs >= 1000);
                      const isMed =
                        item.impact === "Médio impacto" ||
                        (item.startupTimeMs != null &&
                          item.startupTimeMs >= 300 &&
                          item.startupTimeMs < 1000);
                      const impactClass = isHigh
                        ? "impact-high"
                        : isMed
                          ? "impact-medium"
                          : "impact-low";
                      const durationStr = formatStartupDuration(item.startupTimeMs);

                      return (
                        <li
                          className={`dt-row row-hl st-row${!item.enabled ? " is-disabled" : ""}${isHigh ? " is-high-impact" : ""}`}
                          key={`${item.origin}-${item.name}`}
                        >
                          <div className="dt-identity" title={item.command}>
                            <span className="dt-icon" aria-hidden="true">
                              {item.icon ? (
                                <img src={item.icon} alt="" loading="lazy" />
                              ) : (
                                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth={1.6}>
                                  <rect x="3.75" y="3.75" width="16.5" height="16.5" rx="4.5" />
                                  <path d="M8.25 9.25h7.5M8.25 13h4.75" strokeLinecap="round" />
                                </svg>
                              )}
                            </span>
                            <span className="dt-name">
                              <strong>{item.name}</strong>
                              <small>{item.origin}</small>
                              <span className="sr-only">{item.command}</span>
                            </span>
                          </div>
                          <span className="st-impact-cell">
                            <span className={`impact-badge ${impactClass}`}>
                              {item.impact || "Não medido"}
                              {durationStr ? ` · ${durationStr}` : ""}
                            </span>
                          </span>
                          <span className="st-status-cell">
                            <span className={`status-badge ${item.enabled ? "status-enabled" : "status-disabled"}`}>
                              {item.enabled ? "Ativado" : "Desativado"}
                            </span>
                          </span>
                          <span className="dt-action">
                            {item.canChange ? (
                              <span className="startup-toggle-cell">
                                <input
                                  aria-label={`${item.enabled ? "Desativar" : "Ativar"} ${item.name}`}
                                  type="checkbox"
                                  checked={item.enabled}
                                  onChange={e => handleToggleStartup(item, e.target.checked)}
                                />
                              </span>
                            ) : (
                              <small className="st-readonly" title={item.unavailableReason ?? "Somente leitura"}>
                                Somente leitura
                              </small>
                            )}
                          </span>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
            </div>
          </section>
        )}
    </>
  );
}
