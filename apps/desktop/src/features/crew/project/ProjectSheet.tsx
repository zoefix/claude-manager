import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { CrewProject } from '@/ipc/types';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Switch } from '@/ui/Switch';
import { projectName } from '../header/projectName';
import { useShownProject } from '../lineup/edits/overlays';
import { useCrewEdits } from '../lineup/edits/useCrewEdits';
import { OldWorktreesLine } from '../old/OldWorktreesLine';
import { NextAccountSetting } from '../settings/NextAccountSetting';
import { InfoTip } from '../ui/InfoTip';
import { AgentsSection } from './AgentsSection';
import { BoardSetting } from './BoardSetting';
import { CapacitiesSection } from './CapacitiesSection';
import { DeleteProject } from './DeleteProject';
import { FoldersSection } from './FoldersSection';
import { HandbookSection } from './HandbookSection';
import { LeadGoalsSetting } from './LeadGoalsSetting';
import { NameSection } from './NameSection';
import { NewsPaceSetting } from './NewsPaceSetting';
import styles from './ProjectSheet.module.css';
import { WorkflowSection } from './workflow/WorkflowSection';

/** 專案設定: everything of a project but its members, kept as it is changed. */
export function ProjectSheet({
  project: given,
  ...props
}: ModalProps & {
  project: CrewProject;
}) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const name = projectName(project, instances, t);
  return (
    <Sheet {...props} size="medium" title={t('crewLineup.project.title')}>
      <div className={styles.page}>
        <NameSection project={project} edits={edits} />
        <FoldersSection project={project} edits={edits} />
        <CapacitiesSection project={project} edits={edits} />
        <div className={styles.switchRow}>
          <Switch
            isSelected={project.askBeforeLanding}
            onChange={(askBeforeLanding) => void edits.update({ askBeforeLanding })}
            className={styles.switch}
          >
            {t('crewLineup.project.ask')}
          </Switch>
          <InfoTip label={t('crewLineup.project.ask')}>{t('crewLineup.project.askAbout')}</InfoTip>
        </div>
        <LeadGoalsSetting project={project} edits={edits} />
        <NewsPaceSetting project={project} edits={edits} />
        <BoardSetting project={project} edits={edits} />
        <NextAccountSetting project={project} edits={edits} />
        <WorkflowSection project={project} />
        <HandbookSection project={project.id} />
        <AgentsSection />
        <OldWorktreesLine project={project.id} className={styles.old} />
        <DeleteProject project={project} name={name} onDeleted={() => props.onOpenChange(false)} />
      </div>
    </Sheet>
  );
}
