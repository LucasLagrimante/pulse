/** Componentes de apresentação extraídos do shell (lista de processos, toasts,
 *  barra de pastas de varredura, ícones e listas de arquivos recentes).
 */
import { Component, type ErrorInfo, type ReactNode } from "react";
import { FileIcon, ProcessFallbackIcon } from "./Identity";
import {
  metric,
  TOP_PROCESS_LIMIT,
  type DiskCapacityHealth,
  type RecentFile,
  type TopProcess,
} from "./appShared";
import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { PulseMark, ModuleIcon } from "./Identity";
import { usePlatformCopy } from "./platform";

export function DiskHealthBadge({ health }: { health: DiskCapacityHealth }) {
  if (health !== "warning" && health !== "critical") return null;
  const label = health === "critical" ? "CRÍTICO" : "ATENÇÃO";
  return (
    <span className={`disk-health-badge ${health}`} title={health === "critical" ? "Espaço livre crítico" : "Armazenamento quase cheio"}>
      <i aria-hidden="true" />
      {label}
    </span>
  );
}

export function formatFileSize(bytes: number | undefined | null): string {
  if (!bytes || bytes <= 0 || typeof bytes !== "number" || Number.isNaN(bytes)) {
    return "0 B";
  }
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1).replace(".", ",")} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1).replace(".", ",")} GB`;
}

export function formatFileDate(timestampMs: number | undefined | null): string {
  if (!timestampMs || timestampMs <= 0 || typeof timestampMs !== "number" || Number.isNaN(timestampMs)) {
    return "Data indisponível";
  }
  const date = new Date(timestampMs);
  const now = new Date();
  const diffMs = now.getTime() - date.getTime();
  const diffMinutes = Math.floor(diffMs / 60000);
  const diffHours = Math.floor(diffMs / 3600000);
  const diffDays = Math.floor(diffMs / 86400000);

  const timeStr = date.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });

  if (diffMinutes < 1) return "Agora mesmo";
  if (diffMinutes < 60) return `Há ${diffMinutes} min`;
  if (diffHours < 24 && date.getDate() === now.getDate()) return `Hoje às ${timeStr}`;
  if (diffDays === 1 || (diffDays === 0 && date.getDate() !== now.getDate())) return `Ontem às ${timeStr}`;
  if (diffDays < 7) {
    const dayName = date.toLocaleDateString("pt-BR", { weekday: "short" });
    return `${dayName} às ${timeStr}`;
  }

  return date.toLocaleDateString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function formatStartupDuration(ms: number | undefined | null): string {
  if (ms == null || ms <= 0 || typeof ms !== "number" || Number.isNaN(ms)) {
    return "";
  }
  if (ms >= 1000) {
    return `${(ms / 1000).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} s`;
  }
  return `${ms} ms`;
}

export type CrashBoundaryProps = { children: ReactNode; onRecover: () => void };
export type CrashBoundaryState = { message?: string; details?: string };

export class CrashBoundary extends Component<CrashBoundaryProps, CrashBoundaryState> {
  state: CrashBoundaryState = {};

  static getDerivedStateFromError(error: Error): CrashBoundaryState {
    return {
      message: error.message || "Falha inesperada ao renderizar este módulo.",
      details: error.stack,
    };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    void invoke("record_client_error", {
      message: `${error.name}: ${error.message}`,
      componentStack: info.componentStack ?? "",
    }).catch(() => undefined);
  }

  render() {
    if (this.state.message) {
      return (
        <main className="crash-screen" role="alert">
          <p className="eyebrow">RECUPERAÇÃO LOCAL</p>
          <h1>Este módulo não pôde ser exibido.</h1>
          <p className="crash-message">{this.state.message}</p>
          {this.state.details && <pre className="crash-details">{this.state.details}</pre>}
          <div className="crash-actions">
            <button onClick={this.props.onRecover}>VOLTAR À VISÃO GERAL</button>
            <button className="crash-secondary" onClick={() => window.location.reload()}>
              REABRIR INTERFACE
            </button>
            <button className="crash-secondary" onClick={() => window.close()}>
              FECHAR
            </button>
          </div>
        </main>
      );
    }
    return this.props.children;
  }
}


export function ProcessList({ processes }: { processes: TopProcess[] }) {
  return (
    <div className="process-list-shell">
      <ol className="process-list">
        {processes.slice(0, TOP_PROCESS_LIMIT).map((p, i) => (
          <li key={`${p.id}-${p.name}`}>
            <span className="process-rank">{String(i + 1).padStart(2, "0")}</span>
            <div className="process-identity">
              <span className={`process-icon ${p.icon ? "" : "process-icon-empty"}`} aria-hidden="true">
                {p.icon ? (
                  <img src={p.icon} alt="" className="process-icon-img" />
                ) : (
                  <ProcessFallbackIcon kind={p.systemKind} />
                )}
              </span>
              <span className="process-name" title={[p.displayName || p.name, p.name, p.publisher].filter(Boolean).join(" · ")}>
                <strong>{p.displayName || p.name}</strong>
                <small>
                  {[p.name, p.publisher].filter(Boolean).join(" · ") || `PID ${p.id}`}
                  {(p.processCount ?? 1) > 1 ? ` · ${p.processCount} processos` : ""}
                </small>
              </span>
            </div>
            <span className="process-memory">{metric(p.memoryMb, " MB")}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}

export type ToastStatus = {
  type: "loading" | "success" | "info" | "error";
  message: string;
};

export function ToastNotification({
  toast,
  onDismiss,
}: {
  toast: ToastStatus | null;
  onDismiss: () => void;
}) {
  if (!toast) return null;

  return (
    <div
      className={`pulse-toast pulse-toast-${toast.type}`}
      role="status"
      aria-live="polite"
      onClick={onDismiss}
    >
      <div className="toast-icon">
        {toast.type === "loading" && <PulseMark animated />}
        {toast.type === "success" && <span className="toast-check" aria-hidden="true">✓</span>}
        {toast.type === "info" && <span className="toast-info-mark" aria-hidden="true">ℹ</span>}
        {toast.type === "error" && <span className="toast-err-mark" aria-hidden="true">✕</span>}
      </div>
      <div className="toast-content">
        <span className="toast-title">
          {toast.type === "loading" && "BUSCANDO"}
          {toast.type === "success" && "CONCLUÍDO"}
          {toast.type === "info" && "INFORMAÇÃO"}
          {toast.type === "error" && "ATENÇÃO"}
        </span>
        <span className="toast-message">{toast.message}</span>
      </div>
      <button
        className="toast-close"
        onClick={e => {
          e.stopPropagation();
          onDismiss();
        }}
        aria-label="Fechar notificação"
      >
        ×
      </button>
    </div>
  );
}

export function ScanFoldersBar({
  customFolders,
  newFolderPath,
  loading,
  onNewFolderPathChange,
  onAddFolder,
  onRemoveFolder,
}: {
  customFolders: string[];
  newFolderPath: string;
  loading: boolean;
  onNewFolderPathChange: (path: string) => void;
  onAddFolder: (path?: string) => void;
  onRemoveFolder: (path: string) => void;
}) {
  const [showConfig, setShowConfig] = useState(true);
  const pc = usePlatformCopy();

  return (
    <section className="panel scan-folders-panel" aria-labelledby="scan-folders-title">
      <div className="panel-title">
        <div>
          <p className="eyebrow">ESCOPO DE VARREDURA</p>
          <h3 id="scan-folders-title">Pastas monitoradas ({6 + customFolders.length})</h3>
        </div>
        <button
          type="button"
          className="text-button"
          onClick={() => setShowConfig(!showConfig)}
          aria-expanded={showConfig}
        >
          {showConfig ? "OCULTAR PASTAS" : "CONFIGURAR PASTAS"}
        </button>
      </div>

      {showConfig && (
        <div className="scan-folders-body">
          <div className="scan-folders-list">
            <div className="scan-folder-chip default-chip" title={pc.defaultFoldersTitle}>
              <FileIcon folder />
              <span className="folder-name">Padrão do Usuário (Downloads, Documentos, Desktop, Imagens, Vídeos, Músicas)</span>
              <span className="folder-badge">PADRÃO</span>
            </div>

            {customFolders.map(folder => (
              <div key={folder} className="scan-folder-chip custom-chip" title={folder}>
                <ModuleIcon index={3} />
                <span className="folder-name font-mono">{folder}</span>
                <span className="folder-badge custom-badge">PERSONALIZADA</span>
                <button
                  type="button"
                  className="folder-remove-btn"
                  title={`Remover pasta ${folder}`}
                  aria-label={`Remover pasta ${folder}`}
                  disabled={loading}
                  onClick={() => onRemoveFolder(folder)}
                >
                  ✕
                </button>
              </div>
            ))}
          </div>

          <form
            className="add-folder-form"
            onSubmit={e => {
              e.preventDefault();
              onAddFolder();
            }}
          >
            <input
              type="text"
              aria-label="Caminho da nova pasta para vasculhar"
              placeholder={pc.folderPlaceholder}
              value={newFolderPath}
              onChange={e => onNewFolderPathChange(e.target.value)}
              className="add-folder-input font-mono"
              disabled={loading}
            />
            <button
              type="submit"
              className="btn-primary add-folder-btn"
              disabled={loading || !newFolderPath.trim()}
            >
              + ADICIONAR PASTA
            </button>
          </form>
        </div>
      )}
    </section>
  );
}

export function FileTypeIcon({ category }: { category: string }) {
  switch (category) {
    case "image":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <rect x="3" y="3" width="18" height="18" rx="2" />
          <circle cx="8.5" cy="8.5" r="1.5" />
          <polyline points="21 15 16 10 5 21" />
        </svg>
      );
    case "code":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <polyline points="16 18 22 12 16 6" />
          <polyline points="8 6 2 12 8 18" />
        </svg>
      );
    case "document":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
          <polyline points="14 2 14 8 20 8" />
          <line x1="16" y1="13" x2="8" y2="13" />
          <line x1="16" y1="17" x2="8" y2="17" />
          <line x1="10" y1="9" x2="8" y2="9" />
        </svg>
      );
    case "media":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <polygon points="5 3 19 12 5 21 5 3" />
        </svg>
      );
    case "installer":
    case "archive":
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
          <polyline points="3.27 6.96 12 12.01 20.73 6.96" />
          <line x1="12" y1="22.08" x2="12" y2="12" />
        </svg>
      );
    default:
      return (
        <svg
          className="file-symbol"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z" />
          <polyline points="13 2 13 9 20 9" />
        </svg>
      );
  }
}

export function FileThumbnail({ file }: { file: RecentFile }) {
  const isImage = file.category === "image";
  const [preview, setPreview] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!isImage) return;
    let active = true;
    invoke<string | null>("get_image_preview", { path: file.path })
      .then(res => {
        if (active && res) {
          setPreview(res);
        }
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    return () => {
      active = false;
    };
  }, [file.path, isImage]);

  if (isImage && preview && !failed) {
    return (
      <span className="file-badge file-badge-image has-preview" aria-hidden="true">
        <img
          src={preview}
          alt=""
          className="file-preview-img"
          onError={() => setFailed(true)}
        />
      </span>
    );
  }

  return (
    <span className={`file-badge file-badge-${file.category || "generic"}`} aria-hidden="true">
      <FileTypeIcon category={file.category} />
    </span>
  );
}

export function FileList({
  files,
  busy,
  fileQuery,
  fileCategory,
  fileSort,
  onQueryChange,
  onCategoryChange,
  onSortChange,
  onRefresh,
  onOpen,
}: {
  files: RecentFile[];
  busy: boolean;
  fileQuery: string;
  fileCategory: string;
  fileSort: string;
  onQueryChange: (query: string) => void;
  onCategoryChange: (category: string) => void;
  onSortChange: (sort: string) => void;
  onRefresh: () => void;
  onOpen: (file: RecentFile, location?: boolean) => void;
}) {
  return (
    <section className="panel recent-panel" aria-labelledby="recent-title">
      <div className="panel-title">
        <div>
          <p className="eyebrow">ESCOPO LOCAL</p>
          <h3 id="recent-title">Arquivos recentes</h3>
        </div>
        <button className="text-button" onClick={onRefresh} disabled={busy}>
          {busy ? "ATUALIZANDO…" : "RELER"}
        </button>
      </div>
      <div className="file-tools">
        <input
          aria-label="Buscar arquivos"
          placeholder="Buscar por nome ou caminho"
          value={fileQuery}
          onChange={e => onQueryChange(e.target.value)}
        />
        <select
          aria-label="Filtrar categoria"
          value={fileCategory}
          onChange={e => onCategoryChange(e.target.value)}
        >
          <option value="">Todas as categorias</option>
          <option value="document">Documentos</option>
          <option value="image">Imagens</option>
          <option value="archive">Arquivos compactados</option>
          <option value="code">Código-fonte</option>
          <option value="media">Mídia</option>
        </select>
        <select
          aria-label="Ordenar arquivos"
          value={fileSort}
          onChange={e => onSortChange(e.target.value)}
          className="sort-select"
        >
          <option value="recent">Mais recentes</option>
          <option value="oldest">Mais antigos</option>
          <option value="name">Nome (A-Z)</option>
          <option value="size">Maior tamanho</option>
        </select>
      </div>
      <div className="recent-list">
        {busy ? (
          <div className="skeleton-file-list" aria-label="Carregando arquivos recentes…">
            {[1, 2, 3, 4, 5].map(i => (
              <div className="file-row skeleton-row" key={i}>
                <div className="file-main">
                  <div className="file-entry-group">
                    <div className="skeleton-file-badge" />
                    <div className="file-info">
                      <div className="skeleton-line skeleton-line-title" />
                      <div className="file-meta">
                        <div className="skeleton-line skeleton-line-tag" />
                        <div className="skeleton-line skeleton-line-size" />
                      </div>
                    </div>
                  </div>
                </div>
                <div className="file-date-block">
                  <div className="skeleton-line skeleton-line-date" />
                </div>
                <div className="file-actions">
                  <div className="skeleton-line skeleton-line-btn" />
                </div>
              </div>
            ))}
          </div>
        ) : files.length ? (
          files.map(file => {
            const formattedDate = formatFileDate(file.modifiedAtUnixMs);
            const fullDate = new Date(file.modifiedAtUnixMs).toLocaleString("pt-BR");
            return (
              <div className="file-row" key={file.path}>
                <div className="file-main">
                  <div className="file-entry-group">
                    <FileThumbnail file={file} />
                    <div className="file-info">
                      <span className="file-name" title={file.path}>
                        {file.name}
                      </span>
                      <div className="file-meta">
                        <span className="file-category-tag">{file.category}</span>
                        <span className="file-size">{formatFileSize(file.sizeBytes)}</span>
                      </div>
                    </div>
                  </div>
                </div>
                <div className="file-date-block" title={`Modificado em: ${fullDate}`}>
                  <span className="file-date-label">MODIFICAÇÃO</span>
                  <time className="file-date-value" dateTime={new Date(file.modifiedAtUnixMs).toISOString()}>
                    {formattedDate}
                  </time>
                </div>
                <div className="file-actions">
                  <button onClick={() => onOpen(file)}>Abrir</button>
                  <button onClick={() => onOpen(file, true)}>Localização</button>
                </div>
              </div>
            );
          })
        ) : (
          <p className="muted">Nenhum arquivo encontrado.</p>
        )}
      </div>
    </section>
  );
}
