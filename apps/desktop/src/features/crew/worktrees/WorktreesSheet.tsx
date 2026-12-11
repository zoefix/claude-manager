import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewClearedWorktrees, CrewProject } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Switch } from '@/ui/Switch';
import { useShownProject } from '../lineup/edits/overlays';
import { useCrewEdits } from '../lineup/edits/useCrewEdits';
import { MAX_SPARE_WORKTREES } from '../lineup/model/limits';
import { SeatsStepper } from '../lineup/SeatsStepper';
import { ClearClosedWorktrees, ClearedSummary } from './ClearClosedWorktrees';
import { WorktreeList } from './WorktreeList';
import styles from './Worktrees.module.css';

/** How the project keeps its worktrees, and every one there is. */
export function WorktreesSheet({
  project: given,
  ...props
}: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const cleanLabel = useId();
  const cleanAbout = useId();
  const [cleared, setCleared] = useState<CrewClearedWorktrees | null>(null);
  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crewPanels.worktrees.title')}
      description={t('crewPanels.worktrees.about')}
      footer={(close) => <Button onPress={close}>{t('crewPanels.common.done')}</Button>}
    >
      <div className={styles.page}>
        <SettingsGroup>
          <SettingsRow
            label={t('crewPanels.worktrees.spares')}
            description={t('crewPanels.worktrees.sparesAbout')}
          >
            <SeatsStepper
              label={t('crewPanels.worktrees.spares')}
              value={project.spareWorktrees ?? 0}
              min={0}
              max={MAX_SPARE_WORKTREES}
              onChange={(spareWorktrees) => void edits.update({ spareWorktrees })}
            />
          </SettingsRow>
          <SettingsRow
            label={t('crewPanels.worktrees.clean')}
            labelId={cleanLabel}
            description={t('crewPanels.worktrees.cleanAbout')}
            descriptionId={cleanAbout}
          >
            <Switch
              aria-labelledby={cleanLabel}
              aria-describedby={cleanAbout}
              isSelected={!project.keepMergedWorktrees}
              onChange={(isClean) => void edits.update({ keepMergedWorktrees: !isClean })}
            />
          </SettingsRow>
          <ClearClosedWorktrees project={project.id} onCleared={setCleared} />
        </SettingsGroup>
        {cleared && <ClearedSummary result={cleared} />}
        <WorktreeList project={project.id} />
      </div>
    </Sheet>
  );
}
