/** Dialogos do shell: confirmacao de saida e encerramento de processo. Extraido do shell (P0-1); recebe estado e handlers por props. */
import { ToastNotification } from "../appComponents";
import { isWslHostProcess } from "../appShared";
import { AssistantFab } from "../lazyModules";
import { Suspense } from "react";
import type { BetaFeaturesConfig } from "../betaFeatures";
import type { PlatformCopy } from "../platform";
import type { TopProcess } from "../appShared";
import type { ToastStatus } from "../appComponents";

export type ShellDialogsProps = {
  betaFeatures: BetaFeaturesConfig;
  handleCancelClose: () => void;
  handleExitApp: () => void;
  handleMinimizeToTray: (remember?: boolean) => void;
  handleTerminateProcess: (process?: TopProcess) => void;
  pc: PlatformCopy;
  processToClose: TopProcess | null;
  setProcessToClose: (value: TopProcess | null) => void;
  setToast: (value: ToastStatus | null) => void;
  showCloseDialog: boolean;
  terminatingProcessId: number | null;
  toast: ToastStatus | null;
};

export function ShellDialogs({ betaFeatures, handleCancelClose, handleExitApp, handleMinimizeToTray, handleTerminateProcess, pc, processToClose, setProcessToClose, setToast, showCloseDialog, terminatingProcessId, toast }: ShellDialogsProps) {
  return (
    <>

        {showCloseDialog && (
          <div
            className="modal-backdrop"
            role="dialog"
            aria-modal="true"
            aria-labelledby="dialog-title"
          >
            <div className="modal-card">
              <p className="eyebrow">FINALIZAR OU MINIMIZAR</p>
              <h3 id="dialog-title">Você quer fechar mesmo ou quer ir para o tray icon?</h3>
              <p className="modal-desc">
                Ao ir para o tray icon, o Pulse continuará em execução na bandeja do sistema
                (no canto direito da barra de tarefas, junto aos ícones de internet e volume).
              </p>
              <div className="modal-actions">
                <button
                  className="button-primary"
                  onClick={() => void handleMinimizeToTray(true)}
                  autoFocus
                >
                  IR PARA O TRAY ICON
                </button>
                <button
                  className="button-danger"
                  onClick={() => void handleExitApp()}
                >
                  FECHAR MESMO
                </button>
                <button
                  className="button-secondary"
                  onClick={handleCancelClose}
                >
                  CANCELAR
                </button>
              </div>
            </div>
          </div>
        )}

        {processToClose && (
          <div className="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="process-dialog-title">
            <div className="modal-card process-modal-card">
              <p className="eyebrow">ENCERRAR APLICATIVO</p>
              <h3 id="process-dialog-title">Fechar {processToClose.displayName || processToClose.name}?</h3>
              <p className="modal-desc">
                {isWslHostProcess(processToClose)
                  ? "O Pulse desligará o WSL, encerrando todas as distribuições e processos Linux em execução. Trabalho não salvo pode ser perdido."
                  : `${pc.osSubject} encerrará todos os ${processToClose.processCount ?? 1} processos deste grupo${(processToClose.processCount ?? 1) === 1 ? ` (PID ${processToClose.id})` : " ao mesmo tempo"}. Se necessário, o Pulse usará o encerramento forçado; trabalho não salvo pode ser perdido.`}
              </p>
              <div className="modal-actions">
                <button className="button-danger" onClick={() => void handleTerminateProcess()} disabled={terminatingProcessId != null} autoFocus>
                  {terminatingProcessId != null ? "FECHANDO…" : isWslHostProcess(processToClose) ? "DESLIGAR WSL" : "FECHAR APLICATIVO"}
                </button>
                <button className="button-secondary" onClick={() => setProcessToClose(null)} disabled={terminatingProcessId != null}>
                  CANCELAR
                </button>
              </div>
            </div>
          </div>
        )}

        {betaFeatures.pulseAssistant && (
          <Suspense fallback={null}>
            <AssistantFab />
          </Suspense>
        )}

        <ToastNotification toast={toast} onDismiss={() => setToast(null)} />
    </>
  );
}
