import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { CrewProject } from '@/ipc/types';
import { Switch } from '@/ui/Switch';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { InfoTip } from '../ui/InfoTip';
import { NextAccountDialog } from './NextAccountDialog';
import styles from './NextAccountSetting.module.css';
import { hasNextAccount, hasNextAccountSetting } from './nextAccounts';

/**
 * Whether work goes on with the next Codex account by itself once one is used up (`docs/crew.md`
 * 〈額度用完自動換帳號〉): off unless the person turned it on for this project, having read what comes
 * of it. While no account has Codex there is nothing to choose.
 */
export function NextAccountSetting({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const { data: accounts } = useInstances();
  const [isAsking, setIsAsking] = useState(false);
  const noteId = useId();
  const isOn = project.switchCodexAccounts ?? false;
  const isOffered = accounts?.some(({ instance }) => hasNextAccountSetting(instance)) ?? false;
  if (!isOn && !isOffered) return null;
  const hasNobody = isOn && !hasNextAccount(project.members);
  const name = t('crewLineup.project.nextAccount.name');
  return (
    <div className={styles.group}>
      <div className={styles.row}>
        <Switch
          isSelected={isOn}
          onChange={(isWanted) => {
            if (isWanted) setIsAsking(true);
            else void edits.update({ switchCodexAccounts: false });
          }}
          aria-describedby={hasNobody ? noteId : undefined}
          className={styles.switch}
        >
          {name}
        </Switch>
        <InfoTip label={name}>
          <p>{t('crewLineup.project.nextAccount.whileOff')}</p>
          <p>{t('crewLineup.project.nextAccount.whileOn')}</p>
        </InfoTip>
      </div>
      {hasNobody && (
        <p id={noteId} className={styles.note}>
          {t('crewLineup.project.nextAccount.nobody')}
        </p>
      )}
      <NextAccountDialog
        isOpen={isAsking}
        onOpenChange={setIsAsking}
        onConfirm={() => void edits.update({ switchCodexAccounts: true })}
      />
    </div>
  );
}
