import { invoke } from "@tauri-apps/api/core";

/** Contratos IPC do Pulse Assistente (espelham `src-tauri/src/assistant`). */

export const ASSISTANT_STATE_EVENT = "pulse://assistant-state";
export const ASSISTANT_MODEL_STATE_EVENT = "pulse://assistant-model-state";
export const ASSISTANT_DOWNLOAD_EVENT = "pulse://assistant-download";
export const ASSISTANT_CONFIG_CHANGED_EVENT = "pulse://assistant-config-changed";
export const DICTATION_STATE_EVENT = "pulse://dictation-state";
export const DICTATION_CHANGED_EVENT = "pulse://dictation-changed";
export const MEETING_STATE_EVENT = "pulse://meeting-state";
export const MEETINGS_CHANGED_EVENT = "pulse://meetings-changed";
export const MEETING_INVITE_EVENT = "pulse://meeting-invite";

export type VoiceModelStateName = "unloaded" | "loading" | "ready" | "error";

export type VoiceModelState = {
  state: VoiceModelStateName;
  error: string | null;
};

export type HotkeyConfig = { ctrl: boolean; alt: boolean; shift: boolean; win: boolean; key: number };

export type PrivacyConfig = {
  zeroDataRetention: boolean;
  denyDataCollection: boolean;
  allowedProviders: string[];
  blockedProviders: string[];
  allowFallbacks: boolean;
};

export type VaultConfig = { path: string; outputFolder: string; excludedFolders: string[] };

export type DictationPrompt = {
  id: string;
  name: string;
  prompt: string;
};

export type DictationPasteMode =
  | "ctrl_v"
  | "ctrl_shift_v"
  | "shift_insert"
  | "direct"
  | "none";

export type DictationClipboardHandling = "dont_modify" | "copy_to_clipboard";

export type DictationConfig = {
  enabled: boolean;
  hotkey: HotkeyConfig;
  postProcessEnabled: boolean;
  postProcessModel: string;
  postProcessPromptId: string;
  postProcessPrompts: DictationPrompt[];
  customWords: string[];
  pasteMode: DictationPasteMode;
  clipboardHandling?: DictationClipboardHandling;
  autoSubmit: boolean;
  removeFillerWords: boolean;
  learnedWordsEnabled?: boolean;
};

export type MeetingConfig = {
  autoDetectCalls: boolean;
  summaryModel: string;
  hotkeyEnabled?: boolean;
  hotkey?: HotkeyConfig;
};

export type DictationState = {
  phase: "idle" | "listening" | "transcribing" | "polishing" | "done" | "error";
  partial: string;
  level: number;
  lastText: string;
  lastError: string | null;
  postProcessed: boolean;
};

/** O que a colagem automática do ditado precisa nesta máquina. */
export type DictationPasteSupport = {
  autoPaste: boolean;
  clipboard: boolean;
  missing: string[];
  installCommand: string | null;
  session: "x11" | "wayland" | "windows" | "other";
};

export type DictationEntry = {
  id: number;
  createdAtMs: number;
  rawText: string;
  finalText: string;
  postProcessed: boolean;
  promptName: string | null;
  model: string | null;
  audioMs: number;
  sttMs: number;
  pasted: boolean;
  /** Modelo de voz que transcreveu o ditado (ausente em ditados antigos). */
  sttModel?: string | null;
  /** Já lido pelo aprendizado de palavras. */
  vocabReviewed?: boolean;
  /** `true` quando o arquivo de áudio original existe na pasta de ditados. */
  hasAudio?: boolean;
};

export const VOCABULARY_PROGRESS_EVENT = "pulse://vocabulary-progress";
export const VOCABULARY_CHUNK_EVENT = "pulse://vocabulary-chunk";
export const VOCABULARY_FINISHED_EVENT = "pulse://vocabulary-finished";

export type LearnedWord = { word: string; count: number; heardAs: string[]; lastSeen: number };
export type VocabularySuspect = {
  heardAs: string;
  count: number;
  context: string;
  lastSeen: number;
  dismissed: boolean;
};
export type ModelVocabulary = { words: LearnedWord[]; suspects: VocabularySuspect[] };
export type LearnedVocabulary = { models: Record<string, ModelVocabulary>; referenceModel: string | null };
export type LearnProgress = {
  phase: "transcribing" | "comparing";
  done: number;
  total: number;
  block?: number;
  totalBlocks?: number;
};
export type LearnReport = {
  /** Ditados lidos. */
  analyzed: number;
  /** Falas de reunião lidas. */
  meetingLines?: number;
  learned: Record<string, string[]>;
  reinforced: Record<string, string[]>;
  suspects: Record<string, string[]>;
  withoutReference: string[];
  cancelled: boolean;
};
export type LearnChunk = {
  report: LearnReport;
  pending: number;
  pendingMeetings?: number;
};
export type LearnOutcome = { report: LearnReport | null; error: string | null };
export type LearnStatus = {
  running: boolean;
  progress: LearnProgress | null;
  last: LearnOutcome | null;
  /** Ditados ainda não lidos pelo aprendizado. */
  pending: number;
  /** Reuniões com falas ainda não lidas. */
  pendingMeetings?: number;
};

export type MeetingStopAction = "transcribe" | "summarize" | "nothing";

export type MeetingOverlayPhase =
  | "idle"
  | "recording"
  | "stopmenu"
  | "finishing"
  | "done"
  | "summarizing"
  | "summarized";

export type MeetingStatus = {
  phase: MeetingOverlayPhase;
  name: string | null;
  elapsedSecs: number;
  micLevel: number;
  systemLevel: number;
  lines: number;
  detectedCall: string | null;
  inviteDismissed: boolean;
  inviteVisible?: boolean;
  overlayCardName?: string | null;
  overlayCardNote?: string | null;
  overlayChained?: boolean;
  lastError: string | null;
};

export type MeetingState =
  | "recording"
  | "finishing"
  | "unfinished"
  | "transcribed"
  | "summarizing"
  | "summarized";

export type MeetingInfo = {
  name: string;
  timestampMs: number;
  durationSecs: number;
  speakers: string[];
  lines: number;
  preview: string;
  state: MeetingState;
  files: string[];
  participants: string[];
};

export const DEFAULT_DICTATION_CONFIG: DictationConfig = {
  enabled: false,
  hotkey: { ctrl: true, alt: false, shift: true, win: false, key: 0x44 },
  postProcessEnabled: false,
  postProcessModel: "",
  postProcessPromptId: "clean",
  postProcessPrompts: [
    {
      id: "clean",
      name: "Limpar e pontuar",
      prompt:
        "Corrija pontuação, capitalização e ortografia da transcrição ditada, removendo vícios de linguagem e repetições sem alterar o sentido nem adicionar informações. Devolva apenas o texto final pronto para colar.",
    },
  ],
  customWords: [],
  pasteMode: "ctrl_v",
  clipboardHandling: "dont_modify",
  autoSubmit: false,
  removeFillerWords: true,
  learnedWordsEnabled: false,
};

export const DEFAULT_MEETING_CONFIG: MeetingConfig = {
  autoDetectCalls: true,
  summaryModel: "",
  hotkeyEnabled: false,
  hotkey: { ctrl: true, alt: false, shift: true, win: false, key: 0x4d },
};

export type AssistantConfig = {
  hotkey: HotkeyConfig;
  wakeWord: boolean;
  wakeName: string;
  /** Gravações do treino do nome (texto literal + apelido que ensina). */
  wakeSamples: WakeSample[];
  speakAnswers: boolean;
  followUp: boolean;
  speechRate: number;
  voice: string;
  /** Locutor dentro do modelo de voz (-1 = padrão). */
  voiceSid: number;
  /** Fala→texto preferido (vazio = o melhor instalado). */
  sttModel: string;
  /** Idioma forçado na transcrição ("" = detectar); só o Whisper aceita. */
  speechLanguage: string;
  model: string;
  visionModel: string;
  privacy: PrivacyConfig;
  webSearch: "openrouter" | "brave";
  dailyBudgetUsd: number;
  monthlyBudgetUsd: number;
  vault: VaultConfig;
  cardSeconds: number;
  /** Minutos sem falar até abrir conversa nova (0 = nunca). */
  conversationIdleMinutes: number;
  /** Contexto cheio: resumir e continuar (true) ou começar outra (false). */
  compactContext: boolean;
  /** Usa a memória do usuário nas respostas (e a tool de guardar fatos). */
  memoryEnabled: boolean;
  /** Curadoria automática quando a conversa fica parada. */
  memoryAutoCurate: boolean;
  /** Preferências do Ditado (Speech-to-Text + pós-processamento OpenRouter). */
  dictation?: DictationConfig;
  /** Preferências do Gerenciamento de Reuniões. */
  meeting?: MeetingConfig;
};

export type MemoryKind = "alma" | "memoria";

export type MemoryItem = { id: string; text: string; source: string };

export type MemoryFile = { items: MemoryItem[]; used: number; limit: number; path: string };

export type MemoryView = {
  soul: MemoryFile;
  memory: MemoryFile;
  lastCurationMs: number | null;
  pendingConversations: number;
  curating: boolean;
};

export type CurationReport = {
  conversations: number;
  added: number;
  updated: number;
  promoted: number;
  removed: number;
  skipped: number;
};

const finiteNumber = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : null);

function sanitizeMemoryFile(value: unknown): MemoryFile {
  const raw = (value != null && typeof value === "object" ? value : {}) as Record<string, unknown>;
  const items = Array.isArray(raw.items)
    ? raw.items
        .filter((i): i is Record<string, unknown> => i != null && typeof i === "object")
        .filter(i => typeof i.id === "string" && typeof i.text === "string" && i.text.trim() !== "")
        .map(i => ({
          id: i.id as string,
          text: i.text as string,
          source: typeof i.source === "string" ? i.source : "manual",
        }))
    : [];
  const used = finiteNumber(raw.used) ?? items.reduce((sum, i) => sum + [...i.text].length, 0);
  return {
    items,
    used: Math.max(0, used),
    limit: Math.max(1, finiteNumber(raw.limit) ?? 1),
    path: typeof raw.path === "string" ? raw.path : "",
  };
}

/** Valida a resposta dos comandos de memória; item malformado cai fora. */
export function sanitizeMemoryView(value: unknown): MemoryView {
  const raw = (value != null && typeof value === "object" ? value : {}) as Record<string, unknown>;
  return {
    soul: sanitizeMemoryFile(raw.soul),
    memory: sanitizeMemoryFile(raw.memory),
    lastCurationMs: finiteNumber(raw.lastCurationMs),
    pendingConversations: Math.max(0, finiteNumber(raw.pendingConversations) ?? 0),
    curating: raw.curating === true,
  };
}

export type LocalModelKind = "vad" | "stt" | "tts" | "embed";

export type LocalModelStatus = {
  id: string;
  kind: LocalModelKind;
  label: string;
  description: string;
  bytes: number;
  installed: boolean;
};

export type DownloadProgress = { id: string; downloaded: number; total: number; stage: string };

export type IndexReport = {
  notes: number;
  chunks: number;
  vectors: number;
  updated: number;
  removed: number;
  skipped: number;
  semanticUnavailable: string | null;
  limited: boolean;
};

export type VaultStatus = {
  configured: boolean;
  path: string;
  exists: boolean;
  indexing: boolean;
  lastReport: IndexReport | null;
  lastSyncMs: number | null;
  error: string | null;
};

export type BudgetState = { blocked: boolean; warning: boolean; message: string | null };

export type AssistantStatus = {
  enabled: boolean;
  platformSupported: boolean;
  hostAvailable: boolean;
  hostRunning: boolean;
  hostError: string | null;
  keyConfigured: boolean;
  braveConfigured: boolean;
  listeningReady: boolean;
  voiceReady: boolean;
  /** Estado real do modelo de reconhecimento de voz em memória. */
  voiceModelState?: VoiceModelStateName;
  voiceModelError?: string | null;
  hotkeyLabel: string;
  /** Limitação do atalho global nesta sessão (ex.: Wayland). */
  hotkeyNote?: string | null;
  /** Erro ao registrar o atalho global de ditado, se houver. */
  dictationHotkeyError?: string | null;
  /** Erro ao registrar o atalho global de reunião, se houver. */
  meetingHotkeyError?: string | null;
  config: AssistantConfig;
  models: LocalModelStatus[];
  downloads: DownloadProgress[];
  vault: VaultStatus;
  budget: BudgetState | null;
};

export type RemoteModel = {
  id: string;
  name: string;
  promptPerM: number | null;
  completionPerM: number | null;
  context: number | null;
  tools: boolean;
  vision: boolean;
  created: number;
  typicalCost: number | null;
};

export type ModelCatalog = { models: RemoteModel[]; suggestions: RemoteModel[] };

export type UsageBucket = { key: string; costUsd: number; requests: number };

export type UsageRecord = {
  tsMs: number;
  model: string;
  provider: string | null;
  kind: string;
  promptTokens: number | null;
  completionTokens: number | null;
  images: number;
  webResults: number;
  costUsd: number | null;
  latencyMs: number;
  tools: string;
  ok: boolean;
  questionId: number;
};

export type UsageSummary = {
  todayUsd: number;
  monthUsd: number;
  last7Usd: number;
  last30Usd: number;
  questions30: number;
  requests30: number;
  unknownCost30: number;
  avgPerQuestionUsd: number | null;
  byDay: UsageBucket[];
  byModel: UsageBucket[];
  byKind: UsageBucket[];
  recent: UsageRecord[];
};

export type DetectedVault = { path: string; name: string; open: boolean; exists: boolean };

export type OverlayPhase = "idle" | "listening" | "transcribing" | "thinking" | "answer" | "error";

export type OverlayState = {
  phase: OverlayPhase;
  level: number;
  transcript: string;
  chips: string[];
  display: string;
  spoken: string;
  error: string | null;
  note: string | null;
  screenshot: boolean;
  speaking: boolean;
  voiceOnly: boolean;
  truncated: boolean;
  hotkey: string;
  costUsd: number | null;
  /** Começo da última fala ouvida que não chamou o assistente (só em memória). */
  heard: string;
  /** Resposta inteira da última troca ("Ver completa"). */
  fullDisplay: string;
  /** Trocas anteriores da conversa em andamento. */
  thread: ThreadTurn[];
  /** Microfone reaberto sozinho para continuar a conversa. */
  followUp: boolean;
  /** Contexto ocupado pela conversa (tokens) e teto (32 mil). */
  contextTokens: number;
  contextLimit: number;
  /** Sem medição do provedor: valor estimado. */
  contextEstimated: boolean;
  /** Trocas antigas já resumidas. */
  compacted: boolean;
};

/** Teto de contexto padrão (o backend manda o valor real). */
export const CONTEXT_LIMIT = 32_000;

/** Evento do treino do nome: "listening" quando o microfone abriu de verdade. */
export const ASSISTANT_CALIBRATION_EVENT = "pulse://assistant-calibration";

/** "12,3 mil / 100 mil tokens" (pt-BR). */
export function formatContext(tokens: number, limit: number, estimated: boolean): string {
  const fmt = (n: number) =>
    n >= 1000 ? `${(n / 1000).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} mil` : String(n);
  return `${estimated ? "~" : ""}${fmt(tokens)} / ${fmt(limit)} tokens`;
}

export type ThreadTurn = { question: string; answer: string };

/** Gravação guardada do treino do nome (nunca o áudio). */
export type WakeSample = { text: string; alias: string | null; id?: string | null };

/** Gravação do treino do nome: o que o modelo entendeu e o apelido aprendido. */
export type WakeTake = {
  text: string;
  alias: string | null;
  recognized: boolean;
  sampleId: string | null;
};

/** Uma troca do histórico desta execução (texto completo, só em memória). */
export type HistoryEntry = { atMs: number; question: string; answer: string };

/** Histórico vindo do Rust: descarta entradas sem pergunta ou resposta. */
export function sanitizeHistory(raw: unknown): HistoryEntry[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map(e => (e ?? {}) as Record<string, unknown>)
    .filter(e => typeof e.question === "string" && typeof e.answer === "string")
    .map(e => ({
      atMs: finiteOrNull(e.atMs) ?? 0,
      question: e.question as string,
      answer: e.answer as string,
    }));
}

// ---------------------------------------------------------------------------
// Sanitização: o IPC pode trazer `null`, `undefined` ou `NaN` (AGENTS.md 4.3).
// ---------------------------------------------------------------------------

/** Número finito ou `null` — nunca um zero inventado. */
export function finiteOrNull(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** Contagem não negativa; ausência vira `null`. */
export function countOrNull(value: unknown): number | null {
  const n = finiteOrNull(value);
  return n != null && n >= 0 ? Math.round(n) : null;
}

const PHASES: OverlayPhase[] = ["idle", "listening", "transcribing", "thinking", "answer", "error"];
const VOICE_MODEL_STATES: VoiceModelStateName[] = ["unloaded", "loading", "ready", "error"];

export function sanitizeVoiceModelState(raw: unknown): VoiceModelState {
  const r = (raw ?? {}) as Record<string, unknown>;
  const state = VOICE_MODEL_STATES.includes(r.state as VoiceModelStateName)
    ? (r.state as VoiceModelStateName)
    : "unloaded";
  return { state, error: strOrNull(r.error) };
}

function str(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

function strOrNull(value: unknown): string | null {
  return typeof value === "string" && value.trim() ? value : null;
}

function strList(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
}

export function sanitizeOverlayState(raw: unknown): OverlayState {
  const r = (raw ?? {}) as Record<string, unknown>;
  const phase = PHASES.includes(r.phase as OverlayPhase) ? (r.phase as OverlayPhase) : "idle";
  const level = finiteOrNull(r.level);
  return {
    phase,
    level: level == null ? 0 : Math.min(1, Math.max(0, level)),
    transcript: str(r.transcript),
    chips: strList(r.chips),
    display: str(r.display),
    spoken: str(r.spoken),
    error: strOrNull(r.error),
    note: strOrNull(r.note),
    screenshot: r.screenshot === true,
    speaking: r.speaking === true,
    voiceOnly: r.voiceOnly === true,
    truncated: r.truncated === true,
    hotkey: str(r.hotkey),
    costUsd: finiteOrNull(r.costUsd),
    heard: str(r.heard),
    fullDisplay: str(r.fullDisplay),
    thread: Array.isArray(r.thread)
      ? r.thread
          .map(t => (t ?? {}) as Record<string, unknown>)
          .filter(t => typeof t.question === "string" && typeof t.answer === "string")
          .map(t => ({ question: t.question as string, answer: t.answer as string }))
      : [],
    followUp: r.followUp === true,
    contextTokens: countOrNull(r.contextTokens) ?? 0,
    contextLimit: countOrNull(r.contextLimit) || CONTEXT_LIMIT,
    contextEstimated: r.contextEstimated === true,
    compacted: r.compacted === true,
  };
}

function bucket(raw: unknown): UsageBucket | null {
  const r = (raw ?? {}) as Record<string, unknown>;
  const cost = finiteOrNull(r.costUsd);
  if (typeof r.key !== "string" || cost == null) return null;
  return { key: r.key, costUsd: cost, requests: countOrNull(r.requests) ?? 0 };
}

function buckets(value: unknown): UsageBucket[] {
  return Array.isArray(value) ? value.map(bucket).filter((b): b is UsageBucket => b != null) : [];
}

export function sanitizeUsageSummary(raw: unknown): UsageSummary {
  const r = (raw ?? {}) as Record<string, unknown>;
  const recent = Array.isArray(r.recent)
    ? r.recent
        .map(item => {
          const x = (item ?? {}) as Record<string, unknown>;
          const ts = finiteOrNull(x.tsMs);
          if (ts == null) return null;
          return {
            tsMs: ts,
            model: str(x.model, "Indisponível"),
            provider: strOrNull(x.provider),
            kind: str(x.kind, "chat"),
            promptTokens: countOrNull(x.promptTokens),
            completionTokens: countOrNull(x.completionTokens),
            images: countOrNull(x.images) ?? 0,
            webResults: countOrNull(x.webResults) ?? 0,
            costUsd: finiteOrNull(x.costUsd),
            latencyMs: countOrNull(x.latencyMs) ?? 0,
            tools: str(x.tools),
            ok: x.ok !== false,
            questionId: finiteOrNull(x.questionId) ?? 0,
          } satisfies UsageRecord;
        })
        .filter((x): x is UsageRecord => x != null)
    : [];
  return {
    todayUsd: finiteOrNull(r.todayUsd) ?? 0,
    monthUsd: finiteOrNull(r.monthUsd) ?? 0,
    last7Usd: finiteOrNull(r.last7Usd) ?? 0,
    last30Usd: finiteOrNull(r.last30Usd) ?? 0,
    questions30: countOrNull(r.questions30) ?? 0,
    requests30: countOrNull(r.requests30) ?? 0,
    unknownCost30: countOrNull(r.unknownCost30) ?? 0,
    avgPerQuestionUsd: finiteOrNull(r.avgPerQuestionUsd),
    byDay: buckets(r.byDay),
    byModel: buckets(r.byModel),
    byKind: buckets(r.byKind),
    recent,
  };
}

/** Custo em USD com casas suficientes para frações de centavo. */
export function formatCost(value: number | null | undefined): string {
  const v = finiteOrNull(value);
  if (v == null) return "Indisponível";
  const digits = v !== 0 && Math.abs(v) < 0.01 ? 4 : 2;
  return `US$ ${v.toLocaleString("pt-BR", { minimumFractionDigits: digits, maximumFractionDigits: digits })}`;
}

/** Preço por milhão de tokens. */
export function formatPerMillion(value: number | null | undefined): string {
  const v = finiteOrNull(value);
  if (v == null) return "Indisponível";
  return `US$ ${v.toLocaleString("pt-BR", { maximumFractionDigits: 2 })}/M`;
}

export function formatBytes(bytes: number | null | undefined): string {
  const v = finiteOrNull(bytes);
  if (v == null || v < 0) return "Indisponível";
  if (v >= 1024 ** 3) return `${(v / 1024 ** 3).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} GB`;
  if (v >= 1024 ** 2) return `${Math.round(v / 1024 ** 2).toLocaleString("pt-BR")} MB`;
  return `${Math.max(1, Math.round(v / 1024)).toLocaleString("pt-BR")} KB`;
}

/** Mensagem legível de um erro do `invoke` (o Rust devolve `String`). */
export function errorText(err: unknown, fallback: string): string {
  if (typeof err === "string" && err.trim()) return err;
  if (err instanceof Error && err.message) return err.message;
  return fallback;
}

/** Lista separada por vírgula/linha → itens limpos e sem repetição. */
export function parseList(text: string): string[] {
  const seen = new Set<string>();
  for (const part of text.split(/[\n,]/)) {
    const item = part.trim();
    if (item) seen.add(item);
  }
  return [...seen];
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

export const assistantApi = {
  status: () => invoke<AssistantStatus>("assistant_get_status"),
  saveConfig: (config: AssistantConfig) => invoke<AssistantStatus>("assistant_save_config", { config }),
  selectSttModel: (id: string, preload = true) =>
    invoke<AssistantStatus>("assistant_select_stt_model", { id, preload }),
  unloadMemory: () => invoke<boolean>("assistant_unload_memory"),
  downloadModel: (id: string) => invoke<AssistantStatus>("assistant_download_model", { id }),
  removeModel: (id: string) => invoke<AssistantStatus>("assistant_remove_model", { id }),
  listModels: () => invoke<ModelCatalog>("assistant_list_models"),
  usage: async () => sanitizeUsageSummary(await invoke<unknown>("assistant_usage_summary")),
  detectVaults: () => invoke<DetectedVault[]>("assistant_detect_vaults"),
  reindexVault: () => invoke<IndexReport>("assistant_vault_reindex"),
  openNote: (path: string) => invoke<void>("assistant_vault_open_note", { path }),
  setBraveKey: (key: string) => invoke<void>("assistant_set_brave_key", { key }),
  clearBraveKey: () => invoke<void>("assistant_clear_brave_key"),
  setOpenRouterKey: (apiKey: string) => invoke<unknown>("set_openrouter_api_key", { apiKey }),
  overlayResize: (width: number, height: number, pill = false, center = false) =>
    invoke<void>("assistant_overlay_resize", { width, height, pill, center }),
  overlayDismiss: () => invoke<void>("assistant_overlay_dismiss"),
  overlaySetKeyboard: (enabled: boolean) => invoke<void>("assistant_overlay_set_keyboard", { enabled }),
  toggleListening: () => invoke<void>("assistant_toggle_listening"),
  newConversation: () => invoke<void>("assistant_new_conversation"),
  calibrateWake: () => invoke<WakeTake>("assistant_calibrate_wake"),
  cancelCalibrate: () => invoke<void>("assistant_calibrate_cancel"),
  history: async () => sanitizeHistory(await invoke<unknown>("assistant_history")),
  clearHistory: () => invoke<void>("assistant_clear_history"),
  memory: async () => sanitizeMemoryView(await invoke<unknown>("assistant_memory_get")),
  memoryAdd: async (kind: MemoryKind, text: string) =>
    sanitizeMemoryView(await invoke<unknown>("assistant_memory_add", { kind, text })),
  memoryUpdate: async (id: string, text: string) =>
    sanitizeMemoryView(await invoke<unknown>("assistant_memory_update", { id, text })),
  memoryDelete: async (id: string) => sanitizeMemoryView(await invoke<unknown>("assistant_memory_delete", { id })),
  memoryClear: async (kind?: MemoryKind) =>
    sanitizeMemoryView(await invoke<unknown>("assistant_memory_clear", { kind: kind ?? null })),
  memoryCurate: () => invoke<CurationReport>("assistant_memory_curate"),
  overlayState: async () => sanitizeOverlayState(await invoke<unknown>("assistant_overlay_state")),
  askText: (text: string) => invoke<void>("assistant_ask_text", { text }),
  testVoice: () => invoke<void>("assistant_test_voice"),
  // Ditado (Speech-to-Text)
  dictationState: () => invoke<DictationState>("dictation_get_state"),
  dictationPasteSupport: () => invoke<DictationPasteSupport>("dictation_paste_support"),
  dictationToggle: () => invoke<DictationState>("dictation_toggle"),
  dictationCancel: () => invoke<void>("dictation_cancel"),
  dictationHistory: (limit = 50) => invoke<DictationEntry[]>("dictation_list_history", { limit }),
  dictationDeleteEntry: (id: number) => invoke<void>("dictation_delete_entry", { id }),
  dictationClearHistory: () => invoke<void>("dictation_clear_history"),
  dictationReprocessEntry: (id: number) => invoke<DictationEntry>("dictation_reprocess_entry", { id }),
  dictationOpenAudio: (id: number) => invoke<void>("dictation_open_audio", { id }),
  dictationOpenFolder: (id?: number) => invoke<void>("dictation_open_folder", { id: id ?? null }),
  // Palavras aprendidas do ditado
  vocabularyLearn: () => invoke<LearnReport>("vocabulary_learn"),
  vocabularyStatus: () => invoke<LearnStatus>("vocabulary_status"),
  vocabularyCancel: () => invoke<void>("vocabulary_cancel"),
  vocabularyGet: () => invoke<LearnedVocabulary>("vocabulary_get"),
  vocabularyRemoveWord: (modelId: string, word: string) =>
    invoke<LearnedVocabulary>("vocabulary_remove_word", { modelId, word }),
  vocabularyRenameWord: (modelId: string, word: string, newWord: string) =>
    invoke<LearnedVocabulary>("vocabulary_rename_word", { modelId, word, newWord }),
  vocabularyResolveSuspect: (modelId: string, heardAs: string, word: string) =>
    invoke<LearnedVocabulary>("vocabulary_resolve_suspect", { modelId, heardAs, word }),
  vocabularyDismissSuspect: (modelId: string, heardAs: string) =>
    invoke<LearnedVocabulary>("vocabulary_dismiss_suspect", { modelId, heardAs }),
  vocabularyClear: (modelId: string) => invoke<LearnedVocabulary>("vocabulary_clear", { modelId }),
  vocabularySetReference: (modelId: string | null) =>
    invoke<LearnedVocabulary>("vocabulary_set_reference", { modelId }),
  // Reuniões
  meetingStatus: () => invoke<MeetingStatus>("meeting_get_status"),
  meetingStart: () => invoke<MeetingStatus>("meeting_start"),
  meetingConvertFromDictation: () => invoke<MeetingStatus>("meeting_convert_from_dictation"),
  meetingShowStopMenu: (open: boolean) => invoke<void>("meeting_show_stop_menu", { open }),
  meetingDismissOverlay: () => invoke<void>("meeting_dismiss_overlay"),
  meetingGetParticipants: (name: string) => invoke<string[]>("meeting_get_participants", { name }),
  meetingReadSummary: (name: string) => invoke<string>("meeting_read_summary", { name }),
  meetingStop: (action: MeetingStopAction, participants?: string | null) =>
    invoke<MeetingStatus>("meeting_stop", { action, participants: participants ?? null }),
  meetingDismissInvite: () => invoke<void>("meeting_dismiss_invite"),
  meetingList: () => invoke<MeetingInfo[]>("meeting_list"),
  meetingFinalize: (name: string) => invoke<void>("meeting_finalize", { name }),
  meetingSummarize: (name: string, participants?: string | null) =>
    invoke<void>("meeting_summarize", { name, participants: participants ?? null }),
  meetingTranscript: (name: string) => invoke<string>("meeting_get_transcript", { name }),
  meetingReadFile: (name: string, file: string) => invoke<string>("meeting_read_file", { name, file }),
  meetingOpenFile: (name: string, file: string) => invoke<void>("meeting_open_file", { name, file }),
  meetingOpenFolder: (name: string) => invoke<void>("meeting_open_folder", { name }),
  meetingOpenRootFolder: () => invoke<void>("meeting_open_root_folder"),
  meetingDeleteAiFiles: (name: string) => invoke<void>("meeting_delete_ai_files", { name }),
  meetingDelete: (name: string) => invoke<void>("meeting_delete", { name }),
};
