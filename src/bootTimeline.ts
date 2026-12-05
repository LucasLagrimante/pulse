/**
 * Cronômetro local do arranque.
 *
 * Sem telemetria: os marcos vivem só em memória (`performance.mark` + o getter
 * `window.__pulseBoot`) para o QA medir o boot no browser. Nada é enviado para
 * fora, nada é gravado em disco e nada depende do backend.
 *
 * O mesmo módulo traz a fila das tarefas de boot: em vez de uma cauda fixa de
 * timeouts (150/300/550/800/950 ms), cada tarefa roda numa janela ociosa e a
 * próxima só começa depois que a anterior assenta — assim a largada não concorre
 * com a primeira pintura e o caminho crítico não tem espera artificial.
 */

export type BootMark = { name: string; at: number };
export type BootCall = { cmd: string; at: number };
export type BootTimelineSnapshot = { marks: BootMark[]; calls: BootCall[] };

export type BootTask = { name: string; run: () => unknown };

/** Executa `callback` numa janela ociosa e devolve o cancelamento. */
export type IdleScheduler = (callback: () => void) => () => void;

type IdleWindow = Window & {
  requestIdleCallback?: (callback: () => void, options?: { timeout: number }) => number;
  cancelIdleCallback?: (handle: number) => void;
};

const MAX_MARKS = 64;
const MAX_CALLS = 128;
const IDLE_TIMEOUT_MS = 120;

const marks: BootMark[] = [];
const calls: BootCall[] = [];

let exposed = false;

function now(): number {
  return typeof performance !== "undefined" && typeof performance.now === "function"
    ? performance.now()
    : Date.now();
}

function pushMark(name: string, at: number): void {
  marks.push({ name, at });
  if (marks.length > MAX_MARKS) marks.shift();
  if (typeof performance !== "undefined" && typeof performance.mark === "function") {
    performance.mark(`pulse:${name}`);
  }
}

/** Registra um marco do arranque (milissegundos desde a navegação). */
export function bootMark(name: string): void {
  pushMark(name, now());
}

/** Registra que um comando de boot saiu e devolve o resultado do chamador. */
export function bootCall<T>(cmd: string, run: () => Promise<T>): Promise<T> {
  calls.push({ cmd, at: now() });
  if (calls.length > MAX_CALLS) calls.shift();
  return run();
}

/** Cópia do que foi medido até agora — o getter público não expõe o array vivo. */
export function bootSnapshot(): BootTimelineSnapshot {
  return { marks: marks.map(mark => ({ ...mark })), calls: calls.map(call => ({ ...call })) };
}

/** Limpa o histórico (usado pelos testes; o arranque real começa vazio). */
export function resetBootTimeline(): void {
  marks.length = 0;
  calls.length = 0;
}

/** Publica `window.__pulseBoot` para o QA ler o cronômetro do arranque. */
export function exposeBootTimeline(): void {
  if (exposed || typeof window === "undefined") return;
  exposed = true;
  Object.defineProperty(window, "__pulseBoot", {
    configurable: true,
    get: () => bootSnapshot(),
  });
}

/**
 * Agenda tarefas em série: a próxima só é pedida depois que a anterior resolve,
 * e cada pedido espera uma janela ociosa (máx. `IDLE_TIMEOUT_MS`). Erro numa
 * tarefa não interrompe as seguintes — o arranque não pode depender de uma
 * leitura opcional.
 */
export function scheduleBootTasks(
  tasks: readonly BootTask[],
  options: { scheduler?: IdleScheduler; onError?: (name: string, error: unknown) => void } = {},
): () => void {
  const scheduler = options.scheduler ?? idleScheduler();
  const onError = options.onError;
  let cancelled = false;
  let cancelPending: (() => void) | undefined;
  let index = 0;

  const scheduleNext = () => {
    if (cancelled || index >= tasks.length) return;
    cancelPending = scheduler(() => {
      cancelPending = undefined;
      if (cancelled) return;
      const task = tasks[index];
      index += 1;
      if (!task) return;
      pushMark(`task:${task.name}`, now());
      let result: unknown;
      try {
        result = task.run();
      } catch (error) {
        onError?.(task.name, error);
        result = undefined;
      }
      void Promise.resolve(result)
        .catch(error => onError?.(task.name, error))
        .then(() => {
          if (cancelled) return;
          pushMark(`task:${task.name}:done`, now());
          scheduleNext();
        });
    });
  };

  scheduleNext();

  return () => {
    cancelled = true;
    cancelPending?.();
    cancelPending = undefined;
  };
}

/** `requestIdleCallback` quando existe; `setTimeout(0)` no jsdom/WebView antigo. */
export function idleScheduler(): IdleScheduler {
  const idleWindow = typeof window === "undefined" ? undefined : (window as IdleWindow);
  if (idleWindow?.requestIdleCallback) {
    return callback => {
      const handle = idleWindow.requestIdleCallback!(callback, { timeout: IDLE_TIMEOUT_MS });
      return () => idleWindow.cancelIdleCallback?.(handle);
    };
  }
  return callback => {
    const handle = setTimeout(callback, 0);
    return () => clearTimeout(handle);
  };
}
