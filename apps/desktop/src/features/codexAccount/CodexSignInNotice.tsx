import { LogIn } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './CodexSignInNotice.module.css';
import { codexSignInEnded } from './codexModel';
import { codexEndedText } from './codexText';

/** On an account's card, once OpenAI would not renew its Codex's sign-in. Any other goes on. */
export function CodexSignInNotice({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  if (!codexSignInEnded(view)) return null;
  return (
    <div className={styles.notice} role="status">
      <LogIn aria-hidden="true" className={styles.icon} />
      <span className={styles.text}>{codexEndedText(t, view)}</span>
      <Button
        size="small"
        onPress={() => dialogs.open({ kind: 'codexSignIn', instanceId: view.instance.id })}
      >
        {t('codex.account.signIn.button')}
      </Button>
    </div>
  );
}
