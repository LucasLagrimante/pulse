/** Informações: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { PulseMark } from "../Identity";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { DebugAuditInfo, SelfUpdateStatus } from "../appShared";
import type { PlatformCopy } from "../platform";

export type InfoViewProps = {
  activeArea: string;
  debugAuditInfo: DebugAuditInfo | undefined;
  handleCheckSelfUpdate: () => void;
  pc: PlatformCopy;
  selfUpdateBusy: boolean;
  selfUpdateStatus: SelfUpdateStatus | null;
};

export function InfoView({ activeArea, debugAuditInfo, handleCheckSelfUpdate, pc, selfUpdateBusy, selfUpdateStatus }: InfoViewProps) {
  return (
    <>
        {activeArea === "Informações" && (
          <section className="module-dashboard info-page" aria-labelledby="about-pulse-title">
            <article className="panel info-card">
              <div className="info-identity">
                <PulseMark />
                <div>
                  <p className="eyebrow">{pc.aboutEyebrow}</p>
                  <h3 id="about-pulse-title">Clareza local sobre o seu sistema.</h3>
                </div>
              </div>
              <p className="info-summary">
                {pc.aboutTagline}
                {" "}sem enviar telemetria para a nuvem.
              </p>
              <dl className="info-details">
                <div>
                  <dt>Versão</dt>
                  <dd>
                    <span>
                      {selfUpdateStatus?.currentVersion ?? debugAuditInfo?.applicationVersion ?? "1.5.0"}
                      {selfUpdateStatus?.message ? ` · ${selfUpdateStatus.message}` : ""}
                      {selfUpdateStatus?.error ? ` · ${selfUpdateStatus.error}` : ""}
                    </span>{" "}
                    <button
                      type="button"
                      onClick={() => void handleCheckSelfUpdate()}
                      disabled={
                        selfUpdateBusy ||
                        selfUpdateStatus?.phase === "checking" ||
                        selfUpdateStatus?.phase === "downloading" ||
                        selfUpdateStatus?.phase === "verifying" ||
                        selfUpdateStatus?.phase === "installing"
                      }
                    >
                      {selfUpdateBusy || selfUpdateStatus?.phase === "checking"
                        ? "Verificando…"
                        : selfUpdateStatus?.phase === "downloading" ||
                            selfUpdateStatus?.phase === "verifying" ||
                            selfUpdateStatus?.phase === "installing"
                          ? "Atualizando…"
                          : "Verificar atualização"}
                      <span aria-hidden="true">↻</span>
                    </button>
                  </dd>
                </div>
                <div>
                  <dt>Autor</dt>
                  <dd>Lucas Lagrimante</dd>
                </div>
                <div>
                  <dt>Site</dt>
                  <dd>
                    <button type="button" onClick={() => void openUrl("https://lagrimante.com.br/")}>
                      lagrimante.com.br
                      <span aria-hidden="true">↗</span>
                    </button>
                  </dd>
                </div>
                <div>
                  <dt>Contato</dt>
                  <dd>
                    <button type="button" onClick={() => void openUrl("mailto:llagrimante@gmail.com")}>
                      llagrimante@gmail.com
                      <span aria-hidden="true">↗</span>
                    </button>
                  </dd>
                </div>
              </dl>
              <p className="info-local-note"><span aria-hidden="true">●</span> Privacidade por arquitetura · processamento local</p>
            </article>
          </section>
        )}
    </>
  );
}
