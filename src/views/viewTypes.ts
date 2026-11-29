/** Tipos derivados do shell que as views recebem por props (P0-1). */
export type StartupStats = { total: number; active: number; disabled: number; slowest: number };
export type DebugStats = { total: number; errors: number; slowest?: number; average?: number };
export type StartupSort = "recommended" | "slowest" | "name" | "status";
export type StorageSubTab = "analyzer" | "recent" | "cleanup";
