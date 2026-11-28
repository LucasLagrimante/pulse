// Chaves de seleção das cotas fixadas na Barra Superior.
// O mesmo formato é interpretado pelo backend em
// `src-tauri/src/custom_dock/telemetry_feed.rs`:
//   provedor::window::<rótulo>
//   provedor::auto
//   provedor::credits
import { safePercent, shortQuotaWindowLabel, type QuotaWindow } from "./subscriptionHelpers";

export type QuotaSelectionWindow = Pick<
  QuotaWindow,
  "id" | "label" | "windowMinutes" | "remainingPercent" | "resetsAtUnixSeconds" | "unavailableReason"
>;

function normalizedProviderId(providerId: string): string {
  return providerId.trim().toLowerCase();
}

/** Chave estável de uma janela: usa o rótulo (e não o id posicional) para
 *  sobreviver a reordenações de modelos, como as do Antigravity. */
export function quotaWindowKey(providerId: string, window: QuotaSelectionWindow): string {
  const label = window.label?.trim() || window.id?.trim() || "cota";
  return `${normalizedProviderId(providerId)}::window::${label.toLowerCase()}`;
}

/** Provedor inteiro: chip com a janela de menor cota restante. */
export function quotaProviderAutoKey(providerId: string): string {
  return `${normalizedProviderId(providerId)}::auto`;
}

/** Saldo em dólares de provedores sem janelas (OpenRouter). */
export function quotaCreditsKey(providerId: string): string {
  return `${normalizedProviderId(providerId)}::credits`;
}

/** Rótulo do seletor: "Sessão (5h)", "Semanal (7d)", "Gemini 4 Argon · Semanal (7d)". */
export function quotaWindowOptionLabel(window: QuotaSelectionWindow): string {
  const label = window.label?.trim() || window.id?.trim() || "Janela";
  const short = shortQuotaWindowLabel(window as QuotaWindow);
  if (!short || label.toLowerCase().includes(short.toLowerCase())) return label;
  return `${label} (${short})`;
}

/** Valor exibido no seletor, sem inventar zero quando não há leitura. */
export function quotaWindowOptionValue(window: QuotaSelectionWindow, nowMs = Date.now()): string {
  if (window.unavailableReason) return "Indisponível";
  const remaining = safePercent(window.remainingPercent);
  if (remaining == null) return "—";
  const expired =
    typeof window.resetsAtUnixSeconds === "number" &&
    window.resetsAtUnixSeconds > 0 &&
    window.resetsAtUnixSeconds * 1000 <= nowMs;
  return `${Math.round(expired ? 100 : remaining)}%`;
}
