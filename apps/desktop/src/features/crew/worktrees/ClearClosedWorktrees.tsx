import { FolderX } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { mergeNote } from '@/features/claudeChat/crew/mergeNote';
import { useClearClosedCrewWorktrees } from '@/ipc/crewOpsMutations';
import type { CrewClearedWorktrees } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { WithOriginal } from '../ui/WithOriginal';
import { useRefusal } from '../useRefusal';
import { stayGroups } from './clearModel';
import styles from './Worktrees.module.css';

/**
 * Clears every closed task's work folder that may go, asked first (2147D2GJ). What was kept on
 * purpose, or holds work that is not committed or merged, stays.
 */
export function ClearClosedWorktrees({
  project,
  onCleared,
}: {
  project: string;
  onCleared: (result: CrewClearedWorktrees) => void;
}) {
  const { t } = useTranslation();
  const clear = useClearClosedCrewWorktrees();
  const refuse = useRefusal();
  const [isAsking, setIsAsking] = useState(false);
  // It may take minutes with many worktrees: the row shows it going, the sheet stays usable.
  const confirm = (close: () => void) => {
    clear.mutate({ project }, { onSuccess: onCleared, onError: refuse });
    close();
  };
  return (
    <SettingsRow
      label={t('crewPanels.worktrees.clear')}
      description={t('crewPanels.worktrees.clearAbout')}
    >
      <Button size="small" isPending={clear.isPending} onPress={() => setIsAsking(true)}>
        {t('crewPanels.worktrees.clearAction')}
      </Button>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={setIsAsking}
        tone="danger"
        icon={<FolderX />}
        title={t('crewPanels.worktrees.clearAsk')}
        actions={(close) => (
          <>
            <Button autoFocus onPress={close}>
              {t('common.cancel')}
            </Button>
            <Button variant="destructive" onPress={() => confirm(close)}>
              {t('crewPanels.worktrees.clearConfirm')}
            </Button>
          </>
        )}
      >
        <p>{t('crewPanels.worktrees.clearBody')}</p>
      </AlertDialog>
    </SettingsRow>
  );
}

/** What the last clearing removed, and why the rest stayed. */
export function ClearedSummary({ result }: { result: CrewClearedWorktrees }) {
  const { t } = useTranslation();
  const groups = stayGroups(result);
  return (
    <div className={styles.cleared} role="status">
      <p className={styles.clearedHead}>
        {t('crewPanels.worktrees.cleared', { count: result.removed })}
        {groups.length > 0 &&
          ` ${t('crewPanels.worktrees.keptCount', { count: result.keptTotal })}`}
      </p>
      {groups.length > 0 && (
        <ul className={styles.stays}>
          {groups.map((group) => (
            <li key={group.why} className={styles.stay}>
              <span className={styles.stayCount}>{group.count}</span>
              <div className={styles.stayText}>
                {t(`crewPanels.worktrees.why.${group.why}`)}
                {group.items.map((item) => (
                  <p key={item.path} className={styles.stayDetail}>
                    <strong>{item.title}</strong>
                    {item.detail && (
                      <>
                        {' · '}
                        <WithOriginal words={mergeNote(item.detail, t)} original={item.detail} />
                      </>
                    )}
                  </p>
                ))}
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
