import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { AutoCleanupPanel } from "./AutoCleanupPanel";
import {
  ensureDiskCleanupLoaded,
  getDiskCleanupState,
  refreshDiskCleanup,
  runDiskCleanupCategories,
  subscribeDiskCleanup,
  type CleanupCategory,
  type CleanupItem,
  type GuidedInsight,
} from "./diskCleanupStore";
import { useIsStandardUser } from "./PrivilegeIndicator";
import { usePlatformCopy } from "./platform";
import { useDialogA11y } from "./ui/dialogA11y";

export type { CleanupCategory, CleanupItem, GuidedInsight };

function formatCleanupSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1).replace(".", ",")} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1).replace(".", ",")} GB`;
}

function formatCleanupDate(timestampMs: number): string {
  if (!Number.isFinite(timestampMs) || timestampMs <= 0) return "Data indisponível";
  return new Intl.DateTimeFormat("pt-BR", { dateStyle: "short", timeStyle: "short" }).format(timestampMs);
}

/** Agrupamento visual por natureza do item; ids desconhecidos caem em "Outros". */
const CLEANUP_GROUPS: { id: string; title: string; hint: string; ids: string[] }[] = [
  { id: "system", title: "Sistema e temporários", hint: "", ids: ["user-temp", "windows-temp", "delivery-optimization", "internet-cache"] },
  { id: "browser", title: "Navegadores", hint: "Sites recarregam o cache na próxima visita", ids: ["browser-cache"] },
  { id: "gpu", title: "Jogos e GPU", hint: "Shaders recompilados na primeira abertura", ids: ["shader-cache", "nvidia-shader-cache", "nvidia-installers"] },
  { id: "dev", title: "Desenvolvimento", hint: "Pacotes baixados de novo sob demanda", ids: ["dev-package-caches"] },
  { id: "review", title: "Revisar antes de limpar", hint: "Podem conter algo que você ainda quer", ids: ["crash-dumps", "recycle-bin"] },
];

function groupCategories(categories: CleanupCategory[], systemHint: string) {
  const known = new Set(CLEANUP_GROUPS.flatMap(group => group.ids));
  const groups = CLEANUP_GROUPS.map(group => ({
    ...group,
    hint: group.id === "system" ? systemHint : group.hint,
    categories: categories.filter(category => group.ids.includes(category.id)),
  }));
  const others = categories.filter(category => !known.has(category.id));
  if (others.length > 0) groups.push({ id: "other", title: "Outros", hint: "", ids: [], categories: others });
  return groups.filter(group => group.categories.length > 0);
}

function sumBytes(categories: CleanupCategory[]): number {
  return categories.reduce((sum, category) => sum + (Number.isFinite(category.availableBytes) ? category.availableBytes : 0), 0);
}

function recommendedIds(categories: CleanupCategory[]): Set<string> {
  return new Set(categories.filter(category => category.recommended && category.availableBytes > 0).map(category => category.id));
}

function GuidedInsightCard({ insight }: { insight: GuidedInsight }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(insight.command);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  };
  return (
    <article className="cleanup-insight panel">
      <div className="cleanup-insight-head">
        <span>
          <strong>{insight.title}</strong>
          {insight.path && <small title={insight.path}>{insight.path}</small>}
        </span>
        <span className="cleanup-insight-size">
          {insight.sizeBytes != null ? (
            <>
              <b>{formatCleanupSize(insight.sizeBytes)}</b>
              <small>tamanho do arquivo</small>
            </>
          ) : (
            <small>{insight.unavailableReason ?? "Indisponível"}</small>
          )}
        </span>
      </div>
      <p>{insight.detail}</p>
      <p className="cleanup-insight-warning">{insight.warning}</p>
      <details className="cleanup-largest">
        <summary>VER COMANDOS</summary>
        <pre className="cleanup-insight-command">{insight.command}</pre>
        <button type="button" className="disk-scan-btn cleanup-secondary-btn" onClick={() => void copy()}>
          {copied ? "COPIADO" : "COPIAR COMANDOS"}
        </button>
      </details>
    </article>
  );
}

/** Confirmação da limpeza: foco inicial em CANCELAR e Esc cancela, exceto enquanto limpa. */
function CleanupConfirmDialog({ categories, selectedCount, selectedBytes, busy, onConfirm, onCancel }: {
  categories: CleanupCategory[];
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
      <div className="cleanup-dialog panel" role="dialog" aria-modal="true" aria-labelledby="cleanup-confirm-title" ref={ref}>
        <span className="eyebrow">CONFIRMAÇÃO OBRIGATÓRIA</span>
        <h3 id="cleanup-confirm-title">Liberar até {formatCleanupSize(selectedBytes)}?</h3>
        <p>Os itens das {selectedCount} categorias marcadas serão removidos permanentemente. Arquivos bloqueados ou protegidos serão ignorados.</p>
        <ul className="cleanup-dialog-list">
          {categories.map(category => (
            <li key={category.id}>
              <span>{category.name}</span>
              <b>{formatCleanupSize(category.availableBytes)}</b>
            </li>
          ))}
        </ul>
        <div>
          <button type="button" className="btn-primary disk-scan-btn cleanup-clean-btn" onClick={onConfirm}>CONFIRMAR LIMPEZA</button>
          <button type="button" className="disk-scan-btn cleanup-secondary-btn" onClick={onCancel} ref={cancelRef}>CANCELAR</button>
        </div>
      </div>
    </div>
  );
}

export function DiskCleanup() {
  const pc = usePlatformCopy();
  const standardUser = useIsStandardUser();
  const store = useSyncExternalStore(
    subscribeDiskCleanup,
    getDiskCleanupState,
    getDiskCleanupState,
  );
  const { analysis, insights, insightsError, loading, cleaning, error, lastResult: result } = store;

  const [selected, setSelected] = useState<Set<string>>(() =>
    analysis ? recommendedIds(analysis.categories) : new Set(),
  );
  const [confirming, setConfirming] = useState(false);
  const initializedFromTimestamp = useRef<number | null>(analysis?.scannedAtUnixMs ?? null);

  const categories = useMemo(() => analysis?.categories ?? [], [analysis]);
  const groups = useMemo(
    () => groupCategories(categories, pc.cleanupSystemGroupHint),
    [categories, pc.cleanupSystemGroupHint],
  );
  const totalBytes = useMemo(() => sumBytes(categories), [categories]);
  const largestBytes = useMemo(() => Math.max(0, ...categories.map(category => category.availableBytes || 0)), [categories]);
  const selectedCategories = useMemo(() => categories.filter(category => selected.has(category.id)), [categories, selected]);
  const selectedBytes = useMemo(() => sumBytes(selectedCategories), [selectedCategories]);
  const selectedShare = totalBytes > 0 ? Math.min(100, (selectedBytes / totalBytes) * 100) : 0;

  useEffect(() => {
    void ensureDiskCleanupLoaded();
  }, []);

  useEffect(() => {
    if (analysis && initializedFromTimestamp.current === null) {
      initializedFromTimestamp.current = analysis.scannedAtUnixMs;
      setSelected(recommendedIds(analysis.categories));
    }
  }, [analysis]);

  const analyze = async () => {
    const next = await refreshDiskCleanup();
    if (next) {
      initializedFromTimestamp.current = next.scannedAtUnixMs;
      setSelected(recommendedIds(next.categories));
    }
  };

  const toggle = (id: string, disabled: boolean) => {
    if (disabled) return;
    setSelected(current => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const clean = async () => {
    setConfirming(false);
    const cleaned = await runDiskCleanupCategories([...selected]);
    if (cleaned) {
      setSelected(new Set());
    }
  };

  const busy = loading || cleaning;

  return (
    <section className="disk-cleanup-container" aria-label="Limpeza de disco">
      <header className="cleanup-toolbar panel">
        <div className="cleanup-toolbar-row">
          <div className="cleanup-hero">
            <div className="cleanup-hero-stat">
              <span className="disk-toolbar-label">RECUPERÁVEL</span>
              <strong>{loading ? "Calculando…" : analysis ? formatCleanupSize(totalBytes) : "Indisponível"}</strong>
              <small>{analysis ? `Analisado em ${formatCleanupDate(analysis.scannedAtUnixMs)}` : loading ? "Analisando categorias…" : "Análise indisponível"}</small>
            </div>
            <div className="cleanup-selection-summary">
              <span className="disk-toolbar-label">ESPAÇO SELECIONADO</span>
              <div>
                <strong>{loading ? "Calculando…" : formatCleanupSize(selectedBytes)}</strong>
                <small>{selected.size} {selected.size === 1 ? "categoria selecionada" : "categorias selecionadas"}</small>
              </div>
              <span className="cleanup-share-track" aria-hidden="true">
                <span style={{ width: `${selectedShare}%` }} />
              </span>
            </div>
          </div>
          <div className="cleanup-toolbar-actions">
            <button type="button" className="disk-scan-btn cleanup-ghost-btn" onClick={() => setSelected(recommendedIds(categories))} disabled={busy || categories.length === 0}>
              RECOMENDADAS
            </button>
            <button type="button" className="disk-scan-btn cleanup-ghost-btn" onClick={() => setSelected(new Set())} disabled={busy || selected.size === 0}>
              LIMPAR SELEÇÃO
            </button>
            <button type="button" className="disk-scan-btn cleanup-secondary-btn" onClick={() => void analyze()} disabled={busy}>
              {loading ? "ANALISANDO…" : "ANALISAR NOVAMENTE"}
            </button>
            <button type="button" className="btn-primary disk-scan-btn cleanup-clean-btn" onClick={() => setConfirming(true)} disabled={selected.size === 0 || busy}>
              {cleaning ? "LIMPANDO…" : "REVISAR E LIMPAR"}
            </button>
          </div>
        </div>
      </header>

      <AutoCleanupPanel />

      {error && <div className="cleanup-message error" role="alert">{error}</div>}
      {result && (
        <div className="cleanup-message success" role="status">
          {formatCleanupSize(result.reclaimedBytes)} liberados · {result.deletedFiles} arquivos removidos
          {result.skippedItems > 0 ? ` · ${result.skippedItems} itens em uso ou protegidos preservados` : ""}
        </div>
      )}

      <div className="cleanup-category-list">
        {groups.map(group => (
          <section className="cleanup-group" key={group.id} aria-label={group.title}>
            <header className="cleanup-group-head">
              <span className="disk-toolbar-label">{group.title.toUpperCase()}</span>
              {group.hint && <small>{group.hint}</small>}
              <b>{formatCleanupSize(sumBytes(group.categories))}</b>
            </header>
            <div className="cleanup-group-grid">
              {group.categories.map(category => {
                const empty = category.availableBytes <= 0;
                const share = largestBytes > 0 ? Math.max(empty ? 0 : 2, (category.availableBytes / largestBytes) * 100) : 0;
                return (
                  <article className={`cleanup-category panel ${selected.has(category.id) ? "selected" : ""} ${empty ? "is-empty" : ""}`} key={category.id}>
                    <label className="cleanup-category-choice">
                      <input
                        type="checkbox"
                        checked={selected.has(category.id)}
                        disabled={empty}
                        onChange={() => toggle(category.id, empty)}
                      />
                      <span className="cleanup-checkmark" aria-hidden="true" />
                      <span>
                        <strong>{category.name}</strong>
                        <small>{category.description}</small>
                      </span>
                    </label>
                    <div className="cleanup-category-size">
                      <strong>{formatCleanupSize(category.availableBytes)}</strong>
                      <small>{category.unavailableReason ?? `${category.itemCount} itens${category.isPartial ? " · estimativa parcial" : ""}`}</small>
                      {category.recommended ? (
                        <span className="cleanup-badge is-safe">RECRIADO AUTOMATICAMENTE</span>
                      ) : (
                        <span className="cleanup-badge is-review">REVISE ANTES</span>
                      )}
                      {standardUser && category.requiresAdmin === true && (
                        <span
                          className="cleanup-badge is-admin"
                          title={pc.adminFolderHint}
                        >
                          EXIGE ADMINISTRADOR
                        </span>
                      )}
                    </div>
                    <span className="cleanup-size-track" aria-hidden="true">
                      <span style={{ width: `${share}%` }} />
                    </span>
                    {category.largestItems.length > 0 && (
                      <details className="cleanup-largest">
                        <summary>MAIORES ITENS NESTA CATEGORIA</summary>
                        <div>
                          {category.largestItems.slice(0, 5).map(item => (
                            <div className="cleanup-item" key={item.path} title={item.path}>
                              <span className={item.isDir ? "folder" : "file"} aria-hidden="true" />
                              <span><strong>{item.name}</strong><small>{item.modifiedAtUnixMs ? formatCleanupDate(item.modifiedAtUnixMs) : "Data indisponível"}</small></span>
                              <b>{formatCleanupSize(item.sizeBytes)}</b>
                            </div>
                          ))}
                        </div>
                      </details>
                    )}
                  </article>
                );
              })}
            </div>
          </section>
        ))}

        {(insights.length > 0 || insightsError) && (
          <section className="cleanup-group" aria-label="Recuperação guiada">
            <header className="cleanup-group-head">
              <span className="disk-toolbar-label">RECUPERAÇÃO GUIADA · VOCÊ EXECUTA</span>
              <small>Exigem administrador ou fechar programas; o Pulse só detecta e explica</small>
            </header>
            {insightsError ? (
              <div className="cleanup-message error" role="alert">
                Recuperação guiada indisponível: {insightsError}
              </div>
            ) : (
              <div className="cleanup-group-grid">
                {insights.map(insight => <GuidedInsightCard insight={insight} key={insight.id} />)}
              </div>
            )}
          </section>
        )}
      </div>

      {confirming && (
        <CleanupConfirmDialog
          categories={selectedCategories}
          selectedCount={selected.size}
          selectedBytes={selectedBytes}
          busy={cleaning}
          onConfirm={() => void clean()}
          onCancel={() => setConfirming(false)}
        />
      )}
    </section>
  );
}
