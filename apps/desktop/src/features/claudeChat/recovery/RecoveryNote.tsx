import { useTranslation } from 'react-i18next';
import { useHostRecovery } from '@/features/terminal/hostRecovery';
import type { ChatRecoveryCause } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { useProgramName } from '../tabProvider';
import styles from './RecoveryNote.module.css';

const REBUILDING = {
  runnerFailed: 'chat.recovery.rebuilding.runnerFailed',
  bridgeEnded: 'chat.recovery.rebuilding.bridgeEnded',
  claudeEnded: 'chat.recovery.rebuilding.claudeEnded',
  startFailed: 'chat.recovery.rebuilding.startFailed',
  unknown: 'chat.recovery.rebuilding.unknown',
} as const satisfies Record<ChatRecoveryCause, string>;

/**
 * Above the box while the daemon rebuilds the conversation under the tab: what broke and that
 * it is coming back, in one quiet line that takes nothing from the box. What is typed meanwhile
 * waits for the new `claude`. A stopped one is the tab's to tell, with 「繼續」.
 */
export function RecoveryNote({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const program = useProgramName(tabId);
  const recovery = useHostRecovery(tabId);
  if (recovery?.state !== 'rebuilding') return null;
  return (
    <p className={styles.note} role="status">
      <Spinner size="small" className={styles.spinner} />
      <span className={styles.what}>
        {t(REBUILDING[recovery.cause] ?? REBUILDING.unknown, { program })}
      </span>
      <span className={styles.hint}>
        {recovery.attempt > 1 && (
          <>
            <span className={styles.attempt}>
              {t('chat.recovery.attempt', { attempt: recovery.attempt })}
            </span>
            <span aria-hidden="true"> · </span>
          </>
        )}
        {t('chat.recovery.rebuildingHint')}
      </span>
    </p>
  );
}
