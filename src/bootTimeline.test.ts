import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  bootCall,
  bootMark,
  bootSnapshot,
  idleScheduler,
  resetBootTimeline,
  scheduleBootTasks,
} from "./bootTimeline";

/** Agendador manual: cada `runNext` executa a próxima janela ociosa pedida. */
function manualScheduler() {
  const queue: Array<() => void> = [];
  const scheduler = (callback: () => void) => {
    queue.push(callback);
    return () => {
      const index = queue.indexOf(callback);
      if (index >= 0) queue.splice(index, 1);
    };
  };
  return {
    scheduler,
    runNext: () => queue.shift()?.(),
    pending: () => queue.length,
  };
}

const flush = () => new Promise<void>(resolve => setTimeout(resolve, 0));

describe("bootTimeline", () => {
  beforeEach(() => {
    resetBootTimeline();
  });

  afterEach(() => {
    resetBootTimeline();
  });

  it("roda as tarefas em série, uma por janela ociosa, na ordem declarada", async () => {
    const manual = manualScheduler();
    const order: string[] = [];
    scheduleBootTasks(
      [
        { name: "a", run: () => order.push("a") },
        { name: "b", run: () => order.push("b") },
        { name: "c", run: () => order.push("c") },
      ],
      { scheduler: manual.scheduler },
    );

    expect(manual.pending()).toBe(1);
    expect(order).toEqual([]);

    manual.runNext();
    await flush();
    expect(order).toEqual(["a"]);
    expect(manual.pending()).toBe(1);

    manual.runNext();
    await flush();
    expect(order).toEqual(["a", "b"]);

    manual.runNext();
    await flush();
    expect(order).toEqual(["a", "b", "c"]);
    expect(manual.pending()).toBe(0);
  });

  it("não inicia a próxima tarefa antes de a anterior assentar", async () => {
    let releaseFirst: (() => void) | undefined;
    const manual = manualScheduler();
    const order: string[] = [];
    scheduleBootTasks(
      [
        {
          name: "a",
          run: () =>
            new Promise<void>(resolve => {
              order.push("a:start");
              releaseFirst = () => {
                order.push("a:end");
                resolve();
              };
            }),
        },
        { name: "b", run: () => order.push("b") },
      ],
      { scheduler: manual.scheduler },
    );

    manual.runNext();
    await flush();
    expect(order).toEqual(["a:start"]);
    expect(manual.pending()).toBe(0);

    releaseFirst?.();
    await flush();
    expect(order).toEqual(["a:start", "a:end"]);
    expect(manual.pending()).toBe(1);

    manual.runNext();
    await flush();
    expect(order).toEqual(["a:start", "a:end", "b"]);
  });

  it("erro numa tarefa não interrompe a fila e é reportado pelo nome", async () => {
    const manual = manualScheduler();
    const errors: string[] = [];
    const order: string[] = [];
    scheduleBootTasks(
      [
        { name: "quebra", run: () => { throw new Error("falhou"); } },
        { name: "segue", run: () => order.push("segue") },
      ],
      { scheduler: manual.scheduler, onError: name => errors.push(name) },
    );

    manual.runNext();
    await flush();
    expect(errors).toEqual(["quebra"]);
    expect(manual.pending()).toBe(1);

    manual.runNext();
    await flush();
    expect(order).toEqual(["segue"]);
  });

  it("cancelar interrompe a tarefa pendente e não agenda as seguintes", async () => {
    const manual = manualScheduler();
    const order: string[] = [];
    const cancel = scheduleBootTasks(
      [
        { name: "a", run: () => order.push("a") },
        { name: "b", run: () => order.push("b") },
      ],
      { scheduler: manual.scheduler },
    );

    cancel();
    expect(manual.pending()).toBe(0);
    await flush();
    expect(order).toEqual([]);
  });

  it("registra marcos e chamadas sem guardar o array vivo", () => {
    bootMark("boot:start");
    const pending = bootCall("get_system_overview", () => Promise.resolve("ok"));
    const snapshot = bootSnapshot();

    expect(snapshot.marks.map(mark => mark.name)).toEqual(["boot:start"]);
    expect(snapshot.calls.map(call => call.cmd)).toEqual(["get_system_overview"]);
    snapshot.marks.push({ name: "intruso", at: 0 });
    expect(bootSnapshot().marks).toHaveLength(1);
    return pending;
  });

  it("cai no setTimeout quando o WebView não tem requestIdleCallback", async () => {
    const original = Object.getOwnPropertyDescriptor(window, "requestIdleCallback");
    Object.defineProperty(window, "requestIdleCallback", { configurable: true, value: undefined });
    try {
      const called = new Promise<void>(resolve => {
        const cancel = idleScheduler()(() => resolve());
        expect(typeof cancel).toBe("function");
      });
      await expect(called).resolves.toBeUndefined();
    } finally {
      if (original) Object.defineProperty(window, "requestIdleCallback", original);
      else delete (window as { requestIdleCallback?: unknown }).requestIdleCallback;
    }
  });
});
