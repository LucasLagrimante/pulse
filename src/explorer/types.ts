// Tipos do Explorador de Arquivos. O contrato publico segue reexportado por `FileExplorer.tsx`.
export type ExplorerDrive = {
  path: string;
  label: string;
  kind: string;
  totalBytes: number | null;
  freeBytes: number | null;
};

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
