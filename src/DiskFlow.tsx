import { invoke } from "@tauri-apps/api/core";
import {
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { AutoCleanupPanel } from "./AutoCleanupPanel";
import {
  clearDiskCleanupResult,
  ensureDiskCleanupLoaded,
  getDiskCleanupState,
  refreshDiskCleanup,
  runDiskCleanupCategories,
  setDiskCleanupError,
  subscribeDiskCleanup,
  type GuidedInsight,
} from "./diskCleanupStore";
import { DiskFlowCanvas, type AnchorBand } from "./DiskFlowCanvas";
import {
  buildDiskFlowGraph,
  classifyCleanupSource,
  formatFlowBytes,
  formatRelativeScanTime,
  resolveDriveUsage,
  type FlowSourceId,
  type FlowTargetId,
  type FlowTone,
} from "./diskFlowModel";
import {
  applyDiskScanResult,
  beginUserDiskScan,
  ensureDiskAnalyzerLoaded,
  getDiskAnalyzerState,
  reconcileDiskAnalyzer,
  setDiskAnalyzerError,
  setSelectedDiskPath,
  subscribeDiskAnalyzer,
  type DiskItemNode,
} from "./diskScanStore";
import { PulseLoading } from "./Identity";
import { DiskCleanup } from "./lazyModules";
import { useIsStandardUser } from "./PrivilegeIndicator";
import { usePlatformCopy } from "./platform";
import { useDialogA11y } from "./ui/dialogA11y";
import "./DiskFlow.css";

type DrillSelection =
  | { kind: "target"; id: FlowTargetId }
  | { kind: "source"; id: FlowSourceId }
  | { kind: "all-categories" }
  | null;

type DiskFlowProps = {
  overviewDiskUsedGb?: number | null;
  overviewDiskTotalGb?: number | null;
  onOpenTreeView?: () => void;
  /**
   * Janela em primeiro plano. `false` para o laço do canvas Sankey (o laço
   * some quando a janela está atrás de outra). Ausente ou `null` mantém o
   * comportamento antigo.
   */
  isForeground?: boolean | null;
};

const SOURCE_LABELS: Record<FlowSourceId, string> = {
  apps: "Apps e dados",
  media: "Documentos e mídia",
  games: "Jogos e GPU",
  dev: "Desenvolvimento e IA",
  system: "Sistema",
};

const TONE_CLASS: Record<FlowTone, string> = {
  success: "tone-success",
  info: "tone-info",
  warning: "tone-warning",
  muted: "tone-muted",
};

/**
 * Confirmação de limpeza do fluxo. É um modal (`aria-modal`): o fundo não pode
 * ser usado enquanto decide, então Tab fica preso e Esc cancela — salvo enquanto
 * a limpeza corre, quando o diálogo não pode sumir no meio da operação.
 */
function DiskFlowConfirmDialog({ categories, selectedCount, selectedBytes, busy, onConfirm, onCancel }: {
  categories: { id: string; name: string; availableBytes: number }[];
  selectedCount: number;
  selectedBytes: number;
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  useDialogA11y(ref, { onClose: onCancel, busy, initialFocus: cancelRef });
  return (
    <div className="cleanup-dialog-backdrop">
      <div className="cleanup-dialog panel" role="dialog" aria-modal="true" aria-labelledby="disk-flow-confirm-title" ref={ref}>
        <span className="eyebrow">CONFIRMAÇÃO OBRIGATÓRIA</span>
        <h3 id="disk-flow-confirm-title">
          Liberar até {formatFlowBytes(selectedBytes)}?
        </h3>
        <p>
          Os itens das {selectedCount} categorias selecionadas serão removidos
          permanentemente. Arquivos em uso ou protegidos pelo sistema serão ignorados.
        </p>
        <ul className="cleanup-dialog-list">
          {categories.map(cat => (
            <li key={cat.id}>
              <span>{cat.name}</span>
              <b>{formatFlowBytes(cat.availableBytes)}</b>
            </li>
          ))}
        </ul>
        <div>
          <button type="button" className="btn-primary disk-scan-btn cleanup-clean-btn" onClick={onConfirm}>
            CONFIRMAR LIMPEZA
          </button>
          <button type="button" className="disk-scan-btn cleanup-secondary-btn" onClick={onCancel} ref={cancelRef}>
            CANCELAR
          </button>
        </div>
      </div>
    </div>
  );
}

export function DiskFlow({
  overviewDiskUsedGb,
  overviewDiskTotalGb,
  onOpenTreeView,
  isForeground = null,
}: DiskFlowProps) {
  const pc = usePlatformCopy();
  const standardUser = useIsStandardUser();
  const analyzer = useSyncExternalStore(
    subscribeDiskAnalyzer,
    getDiskAnalyzerState,
    getDiskAnalyzerState,
  );
  const cleanupStore = useSyncExternalStore(
    subscribeDiskCleanup,
    getDiskCleanupState,
    getDiskCleanupState,
  );
  const {
    analysis,
    insights,
    autoCleanup,
    loading: cleanupLoading,
    cleaning,
    error: cleanupError,
    lastResult: lastCleanupResult,
  } = cleanupStore;

  const [showAutoSettings, setShowAutoSettings] = useState(false);
  const [hoveredSourceId, setHoveredSourceId] = useState<FlowSourceId | null>(null);
  const [hoveredTargetId, setHoveredTargetId] = useState<FlowTargetId | null>(null);
  const [drill, setDrill] = useState<DrillSelection>(null);
  const [filterChip, setFilterChip] = useState<string>("all");

  const [selectedCategories, setSelectedCategories] = useState<Set<string>>(new Set());
  const [confirming, setConfirming] = useState(false);
  const [copiedInsightId, setCopiedInsightId] = useState<string | null>(null);

  // Referências para medir exatamente as barras verticais e alinhar o canvas Sankey
  const stageRef = useRef<HTMLDivElement | null>(null);
  const sourceBarRefs = useRef<Partial<Record<FlowSourceId, HTMLSpanElement | null>>>({});
  const targetBarRefs = useRef<Partial<Record<FlowTargetId, HTMLSpanElement | null>>>({});
  const [sourceAnchors, setSourceAnchors] = useState<Partial<Record<FlowSourceId, AnchorBand>>>({});
  const [targetAnchors, setTargetAnchors] = useState<Partial<Record<FlowTargetId, AnchorBand>>>({});

  const loadCleanupData = useCallback(async () => {
    await refreshDiskCleanup();
  }, []);

  useEffect(() => {
    void ensureDiskAnalyzerLoaded();
    void ensureDiskCleanupLoaded();
  }, []);

  const categories = useMemo(() => analysis?.categories ?? [], [analysis]);

  const graph = useMemo(
    () =>
      buildDiskFlowGraph({
        scanResult: analyzer.scanResult,
        categories,
        insights,
        autoCleanup,
      }),
    [analyzer.scanResult, categories, insights, autoCleanup],
  );

  const driveUsage = useMemo(
    () =>
      resolveDriveUsage({
        drives: analyzer.drives,
        selectedPath: analyzer.selectedPath,
        overviewDiskUsedGb,
        overviewDiskTotalGb,
      }),
    [analyzer.drives, analyzer.selectedPath, overviewDiskUsedGb, overviewDiskTotalGb],
  );

  const measureAnchors = useCallback(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const canvasHost = stage.querySelector(".disk-flow-canvas-host");
    const hostRect = (canvasHost ?? stage).getBoundingClientRect();
    if (hostRect.height <= 0) return;

    const nextSources: Partial<Record<FlowSourceId, AnchorBand>> = {};
    for (const source of graph.sources) {
      const el = sourceBarRefs.current[source.id];
      if (!el) continue;
      const rect = el.getBoundingClientRect();
      nextSources[source.id] = {
        top: rect.top - hostRect.top,
        bottom: rect.bottom - hostRect.top,
      };
    }

    const nextTargets: Partial<Record<FlowTargetId, AnchorBand>> = {};
    for (const target of graph.targets) {
      const el = targetBarRefs.current[target.id];
      if (!el) continue;
      const rect = el.getBoundingClientRect();
      nextTargets[target.id] = {
        top: rect.top - hostRect.top,
        bottom: rect.bottom - hostRect.top,
      };
    }

    setSourceAnchors(nextSources);
    setTargetAnchors(nextTargets);
  }, [graph.sources, graph.targets]);

  useEffect(() => {
    if (drill !== null) return;
    const stage = stageRef.current;
    if (!stage) return;
    const raf = window.requestAnimationFrame(measureAnchors);
    const observer =
      typeof ResizeObserver !== "undefined" ? new ResizeObserver(measureAnchors) : null;
    observer?.observe(stage);
    return () => {
      window.cancelAnimationFrame(raf);
      observer?.disconnect();
    };
  }, [drill, measureAnchors, showAutoSettings]);

  const handleStartScan = async () => {
    if (!analyzer.selectedPath) return;
    beginUserDiskScan(analyzer.selectedPath);
    try {
      const result = await invoke<DiskItemNode>("start_disk_scan", {
        path: analyzer.selectedPath,
        maxDepth: 64,
      });
      if (result) applyDiskScanResult(result);
      await reconcileDiskAnalyzer();
    } catch (err) {
      setDiskAnalyzerError(typeof err === "string" ? err : "Falha ao escanear o disco.");
      await reconcileDiskAnalyzer();
    }
  };

  const handleCancelScan = async () => {
    try {
      await invoke("cancel_disk_scan");
    } catch {
      // Melhor esforço
    }
    await reconcileDiskAnalyzer();
  };

  const handleOpenItem = async (path: string) => {
    try {
      await invoke("open_disk_item", { path, reveal: true });
    } catch (err) {
      setDiskCleanupError(typeof err === "string" ? err : "Não foi possível abrir o item.");
    }
  };

  const openDrill = (selection: DrillSelection) => {
    setDrill(selection);
    setFilterChip("all");
    clearDiskCleanupResult();
    setConfirming(false);

    if (!selection || selection.kind === "all-categories") {
      setSelectedCategories(new Set());
      return;
    }

    const cats =
      selection.kind === "target"
        ? graph.targets.find(t => t.id === selection.id)?.categories ?? []
        : graph.sources.find(s => s.id === selection.id)?.categories ?? [];

    // Pré-seleciona apenas categorias recomendadas e com espaço > 0
    const preselected = new Set(
      cats
        .filter(c => c.availableBytes > 0 && (selection.kind === "target" && selection.id !== "review" ? true : c.recommended))
        .map(c => c.id),
    );
    setSelectedCategories(preselected);
  };

  const toggleCategorySelection = (id: string, disabled: boolean) => {
    if (disabled || cleaning) return;
    setSelectedCategories(prev => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const runClean = async () => {
    if (selectedCategories.size === 0) return;
    setConfirming(false);
    const cleaned = await runDiskCleanupCategories([...selectedCategories]);
    if (cleaned) {
      setSelectedCategories(new Set());
    }
  };

  const copyCommand = async (insight: GuidedInsight) => {
    try {
      await navigator.clipboard.writeText(insight.command);
      setCopiedInsightId(insight.id);
      window.setTimeout(() => setCopiedInsightId(null), 2000);
    } catch {
      setCopiedInsightId(null);
    }
  };

  const lastScanTimestamp =
    analyzer.cachedScan?.completedAtUnixMs ?? analysis?.scannedAtUnixMs ?? null;

  const activeDrillTarget =
    drill?.kind === "target" ? graph.targets.find(t => t.id === drill.id) ?? null : null;
  const activeDrillSource =
    drill?.kind === "source" ? graph.sources.find(s => s.id === drill.id) ?? null : null;

  const drillCategories = useMemo(
    () => activeDrillTarget?.categories ?? activeDrillSource?.categories ?? [],
    [activeDrillTarget, activeDrillSource],
  );
  const drillInsights = useMemo(
    () => activeDrillTarget?.insights ?? activeDrillSource?.insights ?? [],
    [activeDrillTarget, activeDrillSource],
  );
  const drillDirectories = useMemo(
    () => (activeDrillTarget?.directories ?? activeDrillSource?.directories ?? []).slice(0, 24),
    [activeDrillTarget, activeDrillSource],
  );

  // Chips de filtro no drill-down
  const drillChips = useMemo(() => {
    const chips: { id: string; label: string }[] = [{ id: "all", label: "Todos" }];
    if (activeDrillTarget) {
      const presentSources = new Set<FlowSourceId>();
      for (const cat of drillCategories) presentSources.add(classifyCleanupSource(cat.id));
      for (const id of presentSources) {
        chips.push({ id: `src:${id}`, label: SOURCE_LABELS[id] });
      }
    }
    if (drillDirectories.length > 0) {
      chips.push({ id: "dirs", label: "Pastas no disco" });
    }
    if (drillInsights.length > 0) {
      chips.push({ id: "insights", label: "Ações guiadas" });
    }
    return chips;
  }, [activeDrillTarget, drillCategories, drillDirectories.length, drillInsights.length]);

  const visibleDrillCategories = useMemo(() => {
    if (filterChip === "dirs" || filterChip === "insights") return [];
    if (filterChip.startsWith("src:")) {
      const sourceId = filterChip.slice(4) as FlowSourceId;
      return drillCategories.filter(cat => classifyCleanupSource(cat.id) === sourceId);
    }
    return drillCategories;
  }, [drillCategories, filterChip]);

  const visibleDrillDirectories = useMemo(() => {
    if (filterChip !== "all" && filterChip !== "dirs") return [];
    return drillDirectories;
  }, [drillDirectories, filterChip]);

  const visibleDrillInsights = useMemo(() => {
    if (filterChip !== "all" && filterChip !== "insights") return [];
    return drillInsights;
  }, [drillInsights, filterChip]);

  const selectedDrillCategoriesList = useMemo(
    () => drillCategories.filter(cat => selectedCategories.has(cat.id)),
    [drillCategories, selectedCategories],
  );
  const selectedDrillBytes = useMemo(
    () =>
      selectedDrillCategoriesList.reduce(
        (sum, cat) => sum + (Number.isFinite(cat.availableBytes) ? cat.availableBytes : 0),
        0,
      ),
    [selectedDrillCategoriesList],
  );

  const errorMessage = cleanupError || analyzer.error || "";

  // ==================== VISÃO COMPLETA DE CATEGORIAS (SINCRONIZADA) ====================
  if (drill?.kind === "all-categories") {
    return (
      <section className="disk-flow-root" aria-label="Todas as categorias de limpeza">
        <header className="disk-flow-header">
          <div className="disk-flow-header-left">
            <button
              type="button"
              className="disk-flow-back-btn"
              onClick={() => openDrill(null)}
            >
              ‹ Voltar ao fluxo
            </button>
            <h2>Todas as categorias de limpeza</h2>
            <p className="disk-flow-subtitle">
              Visão em grade sincronizada com o mapa de fluxo e a limpeza automática
            </p>
          </div>
          <div className="disk-flow-header-right">
            <strong className="disk-flow-usage-line">
              {driveUsage.usedBytes != null && driveUsage.totalBytes != null
                ? `${formatFlowBytes(driveUsage.usedBytes)} de ${formatFlowBytes(driveUsage.totalBytes)} usados`
                : "Uso do disco indisponível"}
            </strong>
            <span className="disk-flow-scan-meta">
              {formatRelativeScanTime(lastScanTimestamp)}
            </span>
          </div>
        </header>
        <div className="disk-flow-embedded-cleanup">
          <Suspense fallback={<PulseLoading compact />}>
            <DiskCleanup />
          </Suspense>
        </div>
      </section>
    );
  }

  // ==================== VISÃO DE DRILL-DOWN ====================
  if (drill && (activeDrillTarget || activeDrillSource)) {
    const title = activeDrillTarget ? activeDrillTarget.label : activeDrillSource!.label;
    const subtitle = activeDrillTarget
      ? activeDrillTarget.subtitle
      : "Pastas e categorias detectadas nesta área do disco";
    const totalBytes = activeDrillTarget ? activeDrillTarget.bytes : activeDrillSource!.bytes;
    const toneClass = activeDrillTarget ? TONE_CLASS[activeDrillTarget.tone] : "tone-muted";
    const hasCleanable = drillCategories.some(cat => cat.availableBytes > 0);

    return (
      <section className="disk-flow-root" aria-label={`Detalhes de ${title}`}>
        <header className="disk-flow-header">
          <div className="disk-flow-header-left">
            <button
              type="button"
              className="disk-flow-back-btn"
              onClick={() => openDrill(null)}
            >
              ‹ Voltar ao fluxo
            </button>
            <div className="disk-flow-drill-title">
              <span className={`disk-flow-dot ${toneClass}`} aria-hidden="true" />
              <h2>{title}</h2>
              <strong className="disk-flow-drill-total">{formatFlowBytes(totalBytes)}</strong>
            </div>
            <p className="disk-flow-subtitle">{subtitle}</p>
          </div>
          <div className="disk-flow-header-right">
            <strong className="disk-flow-usage-line">
              {driveUsage.usedBytes != null && driveUsage.totalBytes != null
                ? `${formatFlowBytes(driveUsage.usedBytes)} de ${formatFlowBytes(driveUsage.totalBytes)} usados`
                : "Uso do disco indisponível"}
            </strong>
            <span className="disk-flow-scan-meta">
              {formatRelativeScanTime(lastScanTimestamp)}
            </span>
          </div>
        </header>

        {errorMessage && (
          <div className="cleanup-message error" role="alert">
            {errorMessage}
          </div>
        )}

        <div className="disk-flow-chips" role="tablist" aria-label="Filtrar itens">
          {drillChips.map(chip => (
            <button
              type="button"
              role="tab"
              key={chip.id}
              aria-selected={filterChip === chip.id}
              className={`disk-flow-chip ${filterChip === chip.id ? "is-active" : ""}`}
              onClick={() => setFilterChip(chip.id)}
            >
              {chip.label}
            </button>
          ))}
        </div>

        <div className="disk-flow-drill-scroll">
          {lastCleanupResult && (
            <div className="disk-flow-recovered-card" role="status">
              <span className="disk-flow-recovered-badge">✓ Limpeza concluída</span>
              <strong>{formatFlowBytes(lastCleanupResult.reclaimedBytes)} recuperados</strong>
              <p>
                {lastCleanupResult.deletedFiles} arquivos removidos
                {lastCleanupResult.skippedItems > 0
                  ? ` · ${lastCleanupResult.skippedItems} itens em uso preservados`
                  : " · Seus arquivos intactos, mais espaço livre"}
              </p>
              <button
                type="button"
                className="disk-flow-pill-btn"
                onClick={() => openDrill(null)}
              >
                Concluir
              </button>
            </div>
          )}

          {visibleDrillCategories.length > 0 && (
            <div className="disk-flow-table-wrap">
              <div className="disk-flow-table-head" aria-hidden="true">
                <span />
                <span>Nome</span>
                <span>Tipo</span>
                <span className="is-right">Tamanho</span>
              </div>
              {visibleDrillCategories.map(category => {
                const empty = category.availableBytes <= 0;
                const checked = selectedCategories.has(category.id);
                const isCleaningRow = cleaning && checked;
                const isAuto = Boolean(autoCleanup?.categoryIds.includes(category.id));
                return (
                  <div
                    key={category.id}
                    className={`disk-flow-row ${checked ? "is-selected" : ""} ${empty ? "is-empty" : ""} ${isCleaningRow ? "is-cleaning" : ""}`}
                  >
                    <label className="disk-flow-check">
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={empty || cleaning}
                        aria-label={`Selecionar ${category.name}`}
                        onChange={() => toggleCategorySelection(category.id, empty)}
                      />
                    </label>
                    <div className="disk-flow-row-main">
                      <strong>{category.name}</strong>
                      <small>
                        {category.unavailableReason ??
                          `${category.description} · ${category.itemCount} itens`}
                      </small>
                      <div className="disk-flow-row-tags">
                        {isAuto && <span className="disk-flow-tag tone-success">Automática</span>}
                        {category.recommended ? (
                          <span className="disk-flow-tag tone-info">Seguro</span>
                        ) : (
                          <span className="disk-flow-tag tone-warning">Revisar</span>
                        )}
                        {standardUser && category.requiresAdmin === true && (
                          <span className="disk-flow-tag tone-danger" title={pc.adminFolderHint}>
                            Exige admin
                          </span>
                        )}
                      </div>
                    </div>
                    <span className="disk-flow-row-type">
                      {SOURCE_LABELS[classifyCleanupSource(category.id)]}
                    </span>
                    <strong className="disk-flow-row-size">
                      {formatFlowBytes(category.availableBytes)}
                    </strong>
                  </div>
                );
              })}
            </div>
          )}

          {visibleDrillDirectories.length > 0 && (
            <div className="disk-flow-table-wrap">
              <div className="disk-flow-table-head" aria-hidden="true">
                <span />
                <span>Pasta ou arquivo no disco</span>
                <span>Itens</span>
                <span className="is-right">Tamanho</span>
              </div>
              {visibleDrillDirectories.map(node => (
                <div key={node.id} className="disk-flow-row is-readonly">
                  <button
                    type="button"
                    className="disk-flow-reveal-btn"
                    title="Revelar no explorador"
                    onClick={() => void handleOpenItem(node.path)}
                  >
                    ↗
                  </button>
                  <div className="disk-flow-row-main">
                    <strong>{node.name}</strong>
                    <small title={node.path}>{node.path}</small>
                  </div>
                  <span className="disk-flow-row-type">
                    {node.isDir ? `${node.fileCount.toLocaleString("pt-BR")} arq.` : "Arquivo"}
                  </span>
                  <strong className="disk-flow-row-size">
                    {formatFlowBytes(node.sizeBytes)}
                  </strong>
                </div>
              ))}
            </div>
          )}

          {visibleDrillInsights.length > 0 && (
            <div className="disk-flow-insights-list">
              {visibleDrillInsights.map(insight => (
                <article className="disk-flow-insight-card" key={insight.id}>
                  <div className="disk-flow-insight-head">
                    <div>
                      <strong>{insight.title}</strong>
                      {insight.path && <small title={insight.path}>{insight.path}</small>}
                    </div>
                    <strong>
                      {insight.sizeBytes != null
                        ? formatFlowBytes(insight.sizeBytes)
                        : insight.unavailableReason ?? "Indisponível"}
                    </strong>
                  </div>
                  <p>{insight.detail}</p>
                  <p className="disk-flow-insight-warn">{insight.warning}</p>
                  <div className="disk-flow-insight-actions">
                    <code>{insight.command}</code>
                    <button
                      type="button"
                      className="disk-flow-ghost-btn"
                      onClick={() => void copyCommand(insight)}
                    >
                      {copiedInsightId === insight.id ? "Copiado" : "Copiar comando"}
                    </button>
                  </div>
                </article>
              ))}
            </div>
          )}

          {visibleDrillCategories.length === 0 &&
            visibleDrillDirectories.length === 0 &&
            visibleDrillInsights.length === 0 && (
              <div className="disk-flow-empty">
                <p>Nenhum item encontrado nesta categoria até o momento.</p>
                {!graph.hasDiskScan && (
                  <button
                    type="button"
                    className="disk-flow-pill-btn"
                    onClick={() => {
                      openDrill(null);
                      void handleStartScan();
                    }}
                  >
                    Escanear disco para mapear pastas
                  </button>
                )}
              </div>
            )}
        </div>

        <footer className="disk-flow-footer">
          <div className="disk-flow-footer-left">
            {hasCleanable ? (
              <>
                <button
                  type="button"
                  className="disk-flow-link-btn"
                  disabled={cleaning}
                  onClick={() =>
                    setSelectedCategories(
                      selectedCategories.size > 0
                        ? new Set()
                        : new Set(
                            drillCategories.filter(c => c.availableBytes > 0).map(c => c.id),
                          ),
                    )
                  }
                >
                  {selectedCategories.size > 0 ? "Desmarcar tudo" : "Selecionar tudo"}
                </button>
                <span className="disk-flow-selection-meta">
                  {selectedCategories.size}{" "}
                  {selectedCategories.size === 1 ? "selecionada" : "selecionadas"} ·{" "}
                  {formatFlowBytes(selectedDrillBytes)}
                </span>
              </>
            ) : (
              <span className="disk-flow-selection-meta">
                Visualização somente leitura · Nenhum arquivo será removido automaticamente
              </span>
            )}
          </div>
          <div className="disk-flow-footer-right">
            {hasCleanable ? (
              <button
                type="button"
                className="disk-flow-pill-btn is-primary"
                disabled={selectedCategories.size === 0 || cleaning}
                onClick={() => setConfirming(true)}
              >
                {cleaning ? "Limpando…" : `Limpar ${formatFlowBytes(selectedDrillBytes)}`}
              </button>
            ) : (
              <button
                type="button"
                className="disk-flow-pill-btn"
                onClick={() => openDrill(null)}
              >
                Voltar
              </button>
            )}
          </div>
        </footer>

        {confirming && (
          <DiskFlowConfirmDialog
            categories={selectedDrillCategoriesList}
            selectedCount={selectedCategories.size}
            selectedBytes={selectedDrillBytes}
            busy={cleaning}
            onConfirm={() => void runClean()}
            onCancel={() => setConfirming(false)}
          />
        )}
      </section>
    );
  }

  // ==================== VISÃO PRINCIPAL (FLUXO SANKEY) ====================
  return (
    <section className="disk-flow-root" aria-label="Fluxo de espaço em disco">
      <header className="disk-flow-header">
        <div className="disk-flow-header-left">
          <h2>Liberar espaço em disco</h2>
          <button
            type="button"
            className="disk-flow-auto-trigger"
            aria-expanded={showAutoSettings}
            onClick={() => setShowAutoSettings(prev => !prev)}
          >
            <span
              className={`disk-flow-auto-dot ${autoCleanup?.enabled ? "is-on" : ""}`}
              aria-hidden="true"
            />
            <span>
              Limpeza automática ·{" "}
              {autoCleanup ? (autoCleanup.enabled ? "Ativada" : "Desativada") : "Verificando…"}
            </span>
            <span aria-hidden="true">{showAutoSettings ? "⌄" : "›"}</span>
          </button>
        </div>

        <div className="disk-flow-header-right">
          {analyzer.drives.length > 1 && (
            <select
              className="disk-flow-drive-select"
              aria-label="Selecionar unidade de disco"
              value={analyzer.selectedPath}
              disabled={analyzer.isScanning}
              onChange={event => setSelectedDiskPath(event.target.value)}
            >
              {analyzer.drives.map(drive => (
                <option key={drive.path} value={drive.path}>
                  {drive.label || drive.path}
                </option>
              ))}
            </select>
          )}
          <strong className="disk-flow-usage-line">
            {driveUsage.usedBytes != null && driveUsage.totalBytes != null
              ? `${formatFlowBytes(driveUsage.usedBytes)} de ${formatFlowBytes(driveUsage.totalBytes)} usados`
              : "Uso do disco indisponível"}
          </strong>
          <span className="disk-flow-scan-meta">
            {analyzer.isScanning
              ? `Varrendo… ${(analyzer.progress?.itemsScanned ?? 0).toLocaleString("pt-BR")} itens`
              : cleanupLoading && !analysis
                ? "Analisando categorias…"
                : graph.hasDiskScan
                  ? formatRelativeScanTime(lastScanTimestamp)
                  : "Disco não escaneado"}
          </span>
        </div>
      </header>

      {showAutoSettings && (
        <div className="disk-flow-auto-drawer">
          <AutoCleanupPanel />
        </div>
      )}

      {errorMessage && (
        <div className="cleanup-message error" role="alert">
          {errorMessage}
        </div>
      )}

      <div className="disk-flow-stage" ref={stageRef}>
        <div className="disk-flow-rail is-sources" role="group" aria-label="Origem do uso de disco">
          {graph.sources.map(source => {
            const active = hoveredSourceId === source.id;
            const unmeasured = source.bytes <= 0 && !graph.hasDiskScan;
            const dimmed =
              (hoveredSourceId !== null && !active) ||
              (hoveredTargetId !== null &&
                !graph.links.some(
                  l => l.sourceId === source.id && l.targetId === hoveredTargetId,
                ));
            return (
              <button
                type="button"
                key={source.id}
                aria-label={unmeasured ? `${source.label} — disco não escaneado` : undefined}
                className={`disk-flow-node is-source ${active ? "is-active" : ""} ${dimmed ? "is-dimmed" : ""}`}
                onMouseEnter={() => setHoveredSourceId(source.id)}
                onMouseLeave={() => setHoveredSourceId(null)}
                onFocus={() => setHoveredSourceId(source.id)}
                onBlur={() => setHoveredSourceId(null)}
                onClick={() => openDrill({ kind: "source", id: source.id })}
              >
                <span className="disk-flow-node-copy">
                  <strong>{source.label}</strong>
                  {!unmeasured && <small>{formatFlowBytes(source.bytes)}</small>}
                </span>
                <span
                  className="disk-flow-bar is-source-bar"
                  ref={el => {
                    sourceBarRefs.current[source.id] = el;
                  }}
                  aria-hidden="true"
                />
              </button>
            );
          })}
        </div>

        <DiskFlowCanvas
          graph={graph}
          sourceAnchors={sourceAnchors}
          targetAnchors={targetAnchors}
          hoveredSourceId={hoveredSourceId}
          hoveredTargetId={hoveredTargetId}
          isScanning={analyzer.isScanning}
          isForeground={isForeground}
        />

        <div
          className="disk-flow-rail is-targets"
          role="group"
          aria-label="Destino e ação sobre o espaço"
        >
          {graph.targets.map(target => {
            const active = hoveredTargetId === target.id;
            const dimmed =
              (hoveredTargetId !== null && !active) ||
              (hoveredSourceId !== null &&
                !graph.links.some(
                  l => l.targetId === target.id && l.sourceId === hoveredSourceId,
                ));
            return (
              <button
                type="button"
                key={target.id}
                className={`disk-flow-node is-target ${TONE_CLASS[target.tone]} ${active ? "is-active" : ""} ${dimmed ? "is-dimmed" : ""}`}
                onMouseEnter={() => setHoveredTargetId(target.id)}
                onMouseLeave={() => setHoveredTargetId(null)}
                onFocus={() => setHoveredTargetId(target.id)}
                onBlur={() => setHoveredTargetId(null)}
                onClick={() => openDrill({ kind: "target", id: target.id })}
              >
                <span
                  className={`disk-flow-bar is-target-bar ${TONE_CLASS[target.tone]}`}
                  ref={el => {
                    targetBarRefs.current[target.id] = el;
                  }}
                  aria-hidden="true"
                />
                <span className="disk-flow-node-copy">
                  <strong>
                    {target.label} <span className="disk-flow-chevron" aria-hidden="true">›</span>
                  </strong>
                  <small>{formatFlowBytes(target.bytes)}</small>
                </span>
              </button>
            );
          })}
        </div>
      </div>

      <footer className="disk-flow-footer">
        <div className="disk-flow-footer-left">
          <span className="disk-flow-reclaim-pill">
            Pronto para liberar:{" "}
            <strong>
              {cleanupLoading && !analysis
                ? "Calculando…"
                : formatFlowBytes(graph.reclaimableBytes)}
            </strong>
          </span>
        </div>

        <div className="disk-flow-footer-center">
          {analyzer.isScanning ? (
            <button
              type="button"
              className="disk-flow-pill-btn is-danger"
              onClick={() => void handleCancelScan()}
            >
              Cancelar varredura
            </button>
          ) : (
            <button
              type="button"
              className="disk-flow-pill-btn is-primary"
              title="Varre o disco e mapeia pastas, jogos e mídia além das categorias de limpeza"
              onClick={() => void handleStartScan()}
            >
              Escanear disco
            </button>
          )}
          <button
            type="button"
            className="disk-flow-icon-btn"
            title="Reanalisar categorias de limpeza"
            aria-label="Reanalisar categorias de limpeza"
            disabled={cleanupLoading}
            onClick={() => void loadCleanupData()}
          >
            ↻
          </button>
        </div>

        <div className="disk-flow-footer-right">
          <button
            type="button"
            className="disk-flow-link-btn"
            onClick={() => openDrill({ kind: "all-categories" })}
          >
            Todas as categorias
          </button>
          {onOpenTreeView && (
            <button
              type="button"
              className="disk-flow-link-btn"
              onClick={onOpenTreeView}
            >
              Abrir árvore detalhada ›
            </button>
          )}
        </div>
      </footer>
    </section>
  );
}
