import { useTranslation } from 'react-i18next';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { codexErrorText } from './codexText';
import type { CodexSignInFlow } from './useCodexSignIn';

/** Why signing Codex in came to nothing, with the same way again and the other one. */
export function CodexSignInFailure({
  view,
  signIn,
  onCancel,
}: {
  view: InstanceView;
  signIn: CodexSignInFlow;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const { way, error } = signIn;
  if (!error) return null;
  const isCode = way === 'deviceCode';
  // The catalog's words for this one send the person to the code they just used.
  const reason =
    isCode && error.code === 'login_callback_failed' ? null : codexErrorText(error, view);
  return (
    <div role="alert">
      <InlineError
        title={t('codex.account.signIn.failed')}
        hint={
          <>
            {reason}
            {/* What stands in the way of a code most often, unless that is what was just said. */}
            {isCode && error.code !== 'codex_device_code_off' && (
              <>
                {reason && <br />}
                {t('codex.account.signIn.codeFirst')}
              </>
            )}
          </>
        }
        details={{ code: error.code, message: error.message }}
        actions={
          <>
            <Button size="small" variant="plain" onPress={onCancel}>
              {t('common.cancel')}
            </Button>
            <Button size="small" onPress={() => signIn.start(isCode ? 'browser' : 'deviceCode')}>
              {t(isCode ? 'codex.account.signIn.useChrome' : 'codex.account.signIn.useCode')}
            </Button>
            <Button size="small" variant="primary" onPress={() => signIn.start(way)}>
              {t('common.retry')}
            </Button>
          </>
        }
      />
    </div>
  );
}
