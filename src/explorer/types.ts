// Tipos do Explorador de Arquivos. O contrato publico segue reexportado por `FileExplorer.tsx`.
export type ExplorerDrive = {
  path: string;
  label: string;
  kind: string;
  totalBytes: number | null;
  freeBytes: number | null;
};

export type NetworkLocation = {
  /** `smb://HOST` para servidores; caminho local para compartilhamentos montados. */
  path: string;
  label: string;
  kind: "host" | "share" | "mount" | string;
  detail: string | null;
};

export type NetworkOverview = {
  discoveryAvailable: boolean;
  unavailableReason: string | null;
  locations: NetworkLocation[];
};

/** Servidor/compartilhamento que exigiu usuário e senha ao abrir. */
export type NetworkAuthRequest = {
  /** `smb://HOST` ou `smb://HOST/SHARE`: destino a abrir depois do login. */
  path: string;
  host: string;
  share: string | null;
  /** `form`: o Pulse pede e guarda no cofre do sistema; `native`: o próprio sistema pede (Windows). */
  mode: "form" | "native";
  message: string;
  savedRejected: boolean;
  username: string | null;
  domain: string | null;
};

export type NetworkLoginOutcome = {
  path: string;
  remembered: boolean;
  note: string | null;
};

export type SearchOutcome = {
  entries: ExplorerEntry[];
  totalMatches: number;
  /** O índice não cobriu a subárvore inteira (prazo, cota ou profundidade). */
  partial: boolean;
  scanned: number;
};

export type SearchScope = "deep" | "folder";

export type QuickAccessFolder = {
  id: string;
  name: string;
  path: string;
};

export type PinnedFolder = {
  name: string;
  path: string;
  pinnedAtUnixMs: number;
};

export type QuickAccessData = {
  drives: ExplorerDrive[];
  userFolders: QuickAccessFolder[];
  pins: PinnedFolder[];
  defaultPath: string;
};

export type ExplorerEntry = {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  isHidden: boolean;
  sizeBytes: number | null;
  modifiedUnixMs: number | null;
  extension: string | null;
  readonly: boolean;
};

export type BreadcrumbSegment = {
  name: string;
  path: string;
};

export type DirectoryListing = {
  path: string;
  parentPath: string | null;
  breadcrumbs: BreadcrumbSegment[];
  entries: ExplorerEntry[];
  truncated: boolean;
  totalSeen: number;
  dirCount: number;
  fileCount: number;
  /** Lista virtual de rede (servidores/compartilhamentos): sem ações de escrita nem busca. */
  isVirtual?: boolean;
};

export type FilePreview = {
  path: string;
  name: string;
  isDir: boolean;
  isSymlink: boolean;
  isHidden: boolean;
  readonly: boolean;
  sizeBytes: number | null;
  modifiedUnixMs: number | null;
  createdUnixMs: number | null;
  extension: string | null;
  kind: "directory" | "text" | "image" | "binary" | string;
  textSnippet: string | null;
  textTruncated: boolean;
  imageDataUrl: string | null;
  note: string | null;
};

export type SortColumn = "name" | "modified" | "type" | "size";
export type SortDirection = "asc" | "desc";
export type ViewMode = "list" | "grid";
/** Degraus do zoom, do mais compacto ao maior (Ctrl + roda do mouse). */
export type ViewLevel = "list" | "small" | "medium" | "large" | "xlarge";
export type IconSize = Exclude<ViewLevel, "list">;
export type GroupBy = "none" | "name" | "type" | "modified" | "size";

export type ExplorerTab = {
  id: string;
  title: string;
  currentPath: string;
  history: string[];
  historyIndex: number;
  listing: DirectoryListing | null;
  loading: boolean;
  error: string | null;
  selectedPath: string | null;
  searchResults: ExplorerEntry[] | null;
  searchLoading: boolean;
  searchQueryApplied: string | null;
  searchTotal: number;
  searchPartial: boolean;
};

export type DialogState =
  | { kind: "createFolder"; name: string }
  | { kind: "rename"; entry: ExplorerEntry; name: string }
  | { kind: "trash"; entry: ExplorerEntry }
  | null;

export type ContextMenuState = {
  x: number;
  y: number;
  entry: ExplorerEntry;
};

export type StatusBanner = {
  tone: "info" | "error";
  text: string;
};
