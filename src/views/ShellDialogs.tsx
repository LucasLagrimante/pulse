/** Dialogos do shell: confirmacao de saida e encerramento de processo. Extraido do shell (P0-1); recebe estado e handlers por props. */
import { ToastNotification } from "../appComponents";
import { isWslHostProcess } from "../appShared";
import { AssistantFab } from "../lazyModules";
import { Suspense, useRef } from "react";
import { useDialogA11y } from "../ui/dialogA11y";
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

/** Confirmação de saída do app: o foco entra no botão não destrutivo (tray). */
function CloseAppDialog({ onCancel, onExit, onMinimize }: { onCancel: () => void; onExit: () => void; onMinimize: () => void }) {
  const ref = useRef<HTMLDivElement | null>(null);
  // Esc cancela o fechamento; o foco inicial é o primeiro focável, "IR PARA O TRAY ICON".
  useDialogA11y(ref, { onClose: onCancel });
  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="dialog-title" ref={ref}>
      <div className="modal-card">
        <p className="eyebrow">FINALIZAR OU MINIMIZAR</p>
        <h3 id="dialog-title">Você quer fechar mesmo ou quer ir para o tray icon?</h3>
        <p className="modal-desc">
          Ao ir para o tray icon, o Pulse continuará em execução na bandeja do sistema
          (no canto direito da barra de tarefas, junto aos ícones de internet e volume).
        </p>
        <div className="modal-actions">
          <button className="button-primary" onClick={onMinimize}>
            IR PARA O TRAY ICON
          </button>
          <button className="button-danger" onClick={onExit}>
            FECHAR MESMO
          </button>
          <button className="button-secondary" onClick={onCancel}>
            CANCELAR
          </button>
        </div>
      </div>
    </div>
  );
}

/** Encerramento de processo: foco inicial em CANCELAR, nunca na ação destrutiva. */
function TerminateProcessDialog({ pc, process, terminatingId, onTerminate, onCancel }: {
  pc: PlatformCopy;
  process: TopProcess;
  terminatingId: number | null;
  onTerminate: () => void;
  onCancel: () => void;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  // Enquanto o encerramento corre, Esc e Tab ficam travados junto com os botões.
  useDialogA11y(ref, { onClose: onCancel, busy: terminatingId != null, initialFocus: cancelRef });
  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="process-dialog-title" ref={ref}>
      <div className="modal-card process-modal-card">
        <p className="eyebrow">ENCERRAR APLICATIVO</p>
        <h3 id="process-dialog-title">Fechar {process.displayName || process.name}?</h3>
        <p className="modal-desc">
          {isWslHostProcess(process)
            ? "O Pulse desligará o WSL, encerrando todas as distribuições e processos Linux em execução. Trabalho não salvo pode ser perdido."
            : `${pc.osSubject} encerrará todos os ${process.processCount ?? 1} processos deste grupo${(process.processCount ?? 1) === 1 ? ` (PID ${process.id})` : " ao mesmo tempo"}. Se necessário, o Pulse usará o encerramento forçado; trabalho não salvo pode ser perdido.`}
        </p>
        <div className="modal-actions">
          <button className="button-danger" onClick={onTerminate} disabled={terminatingId != null}>
            {terminatingId != null ? "FECHANDO…" : isWslHostProcess(process) ? "DESLIGAR WSL" : "FECHAR APLICATIVO"}
          </button>
          <button className="button-secondary" onClick={onCancel} disabled={terminatingId != null} ref={cancelRef}>
            CANCELAR
          </button>
        </div>
      </div>
    </div>
  );
}

export function ShellDialogs({ betaFeatures, handleCancelClose, handleExitApp, handleMinimizeToTray, handleTerminateProcess, pc, processToClose, setProcessToClose, setToast, showCloseDialog, terminatingProcessId, toast }: ShellDialogsProps) {
  return (
    <>

        {showCloseDialog && (
          <CloseAppDialog
            onCancel={handleCancelClose}
            onExit={() => void handleExitApp()}
            onMinimize={() => void handleMinimizeToTray(true)}
          />
        )}

        {processToClose && (
          <TerminateProcessDialog
            pc={pc}
            process={processToClose}
            terminatingId={terminatingProcessId}
            onTerminate={() => void handleTerminateProcess()}
            onCancel={() => setProcessToClose(null)}
          />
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
