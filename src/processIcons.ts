import { invoke } from "@tauri-apps/api/core";
import { useEffect, useSyncExternalStore } from "react";
import type { TopProcess } from "./appShared";

type ProcessIconEntry = {
  path: string;
  icon: string | null;
};

/** Cache por caminho: o mesmo executável volta em todo ciclo de polling. */
const cache = new Map<string, string | null>();
/** Caminhos já pedidos (inclusive os que vieram sem ícone) para não repetir. */
const solicitados = new Set<string>();
let pendentes: string[] = [];
let agendado = false;
let versao = 0;
const ouvintes = new Set<() => void>();

function notificar() {
  versao += 1;
  for (const ouvinte of ouvintes) ouvinte();
}

function subscribe(ouvinte: () => void) {
  ouvintes.add(ouvinte);
  return () => {
    ouvintes.delete(ouvinte);
  };
}

/** Chave do cache: caminho do executável, sem caixa (Windows) . */
export function chaveDoIcone(process: TopProcess): string | null {
  const caminho = process.path;
  return caminho ? caminho.toLowerCase() : null;
}

/** Devolve a lista com os ícones do cache; não muta a lista recebida. */
export function applyIconCache(processes: TopProcess[]): TopProcess[] {
  if (cache.size === 0) return processes;
  let mudou = false;
  const comIcone = processes.map(process => {
    if (process.icon) return process;
    const chave = chaveDoIcone(process);
    if (!chave) return process;
    const icone = cache.get(chave);
    if (!icone) return process;
    mudou = true;
    return { ...process, icon: icone };
  });
  return mudou ? comIcone : processes;
}

function coletarFaltantes(processes: TopProcess[]): string[] {
  const faltantes: string[] = [];
  for (const process of processes) {
    const chave = chaveDoIcone(process);
    if (!chave || process.icon || cache.has(chave) || solicitados.has(chave)) continue;
    solicitados.add(chave);
    faltantes.push(process.path as string);
  }
  return faltantes;
}

async function descarregar() {
  agendado = false;
  const lote = pendentes;
  pendentes = [];
  if (lote.length === 0) return;
  try {
    const icones = await invoke<ProcessIconEntry[]>("get_process_icons", { paths: lote });
    for (const entrada of icones ?? []) {
      if (!entrada || typeof entrada.path !== "string") continue;
      cache.set(entrada.path.toLowerCase(), entrada.icon ?? null);
    }
  } catch {
    // Sem ícone o frontend mantém o glifo e a próxima coleta tenta de novo.
    for (const caminho of lote) solicitados.delete(caminho.toLowerCase());
    return;
  }
  notificar();
}

/** Pede ao backend os ícones que faltam, em um lote por rodada de coleta. */
export function requestProcessIcons(processes: TopProcess[]) {
  const faltantes = coletarFaltantes(processes);
  if (faltantes.length === 0) return;
  pendentes.push(...faltantes);
  if (agendado) return;
  agendado = true;
  queueMicrotask(() => void descarregar());
}

/** Só para testes: o cache é de módulo e sobreviveria entre casos. */
export function resetProcessIconCache() {
  cache.clear();
  solicitados.clear();
  pendentes = [];
  agendado = false;
  versao = 0;
}

/**
 * Lista com os ícones reidratados a partir do cache por caminho.
 *
 * O `get_system_overview` de polling não leva PNG (`includeIcons: false`), então
 * cada executável novo entra no ranking sem ícone e é resolvido uma única vez
 * por `get_process_icons`; a partir daí o PNG vem do cache do WebView.
 */
export function useProcessIcons(processes: TopProcess[]): TopProcess[] {
  // O snapshot só serve de gatilho: quando um lote de ícones chega, o store
  // notifica e o componente re-renderiza com o cache atualizado.
  useSyncExternalStore(
    subscribe,
    () => versao,
    () => 0,
  );
  useEffect(() => {
    requestProcessIcons(processes);
  }, [processes]);
  // Sem memo: `applyIconCache` devolve a própria lista quando nada mudou, e o
  // ranking tem no máximo 25 itens.
  return applyIconCache(processes);
}
