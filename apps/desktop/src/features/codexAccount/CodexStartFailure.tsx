import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useErrorActions } from '@/features/errors/useErrorActions';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { codexSetupErrorText } from './codexText';
import type { CodexSignInFlow } from './useCodexSignIn';

/**
 * Why a Codex that is installed did not start, and another try. Restarting the account is not
 * offered: that would end whatever else runs in it.
 */
export function CodexStartFailure({
  view,
  error,
  signIn,
}: {
  view: InstanceView;
  error: ApiError;
  signIn: CodexSignInFlow;
}) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const showError = useErrorToast();
  const { id } = view.instance;
  const tryAgain = useDaemonMutation('codex.refresh', {
    onError: (reason) => showError(reason, { instanceId: id }),
  });
  // Offered for the settings file, which only the person mends.
  const shell = useErrorActions(error, { instanceId: id }).find((each) => each.id === 'openShell');
  const isRunning = view.status.state.kind === 'running';
  const canAct = isRunning || shell !== undefined;
  // What helps is said beside the buttons for it; with none, only when it goes on.
  const reason = canAct ? codexSetupErrorText(error, view) : undefined;
  // What a try came to is forgotten once the next one begins: each that comes to nothing changes
  // the title again, for the eye and for a screen reader. Its going back is not read out.
  const isStillDown = tryAgain.data?.setup.kind === 'failed';
  return (
    <div role="alert" aria-live={tryAgain.isPending ? 'off' : 'assertive'}>
      <InlineError
        title={t(`codex.account.setup.${isStillDown ? 'stillNotStarted' : 'notStarted'}`)}
        hint={
          <>
            {reason}
            {!isRunning && (
              <>
                {reason && <br />}
                {t('codex.account.setup.triesOnStart')}
              </>
            )}
          </>
        }
        details={{ code: error.code, message: error.message, detail: error.params?.detail }}
        actions={
          canAct && (
            <>
              {shell && (
                <Button
                  size="small"
                  onPress={() => {
                    // The terminal is on the account's page, behind its settings.
                    dialogs.close();
                    shell.onPress();
                  }}
                >
                  {t('codex.account.setup.openTerminal')}
                </Button>
              )}
              {isRunning && (
                <Button
                  size="small"
                  variant="primary"
                  isPending={tryAgain.isPending}
                  onPress={() => {
                    // A sign-in that came to nothing for this would show again once it starts.
                    if (signIn.error) signIn.cancel();
                    tryAgain.mutate({ instance: id });
                  }}
                >
                  {t('errorAction.tryAgain')}
                </Button>
              )}
            </>
          )
        }
      />
    </div>
  );
}
