import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import type { CrewProject } from '@/ipc/types';
import { MemberAvatar } from '../people/MemberAvatar';
import { TalkButton } from '../ui/TalkButton';
import { useCrewNav } from '../useCrewNav';
import { useRefusal } from '../useRefusal';
import conversation from './Conversation.module.css';
import { NEW_GOAL_BOX, requestLeadFocus } from './focusLead';
import { BasePicker } from './GoalBase';
import { LeadComposer } from './LeadComposer';
import styles from './NewGoal.module.css';
import { leadCard } from './TalkRows';
import { useStartGoal } from './useSendGoal';

/** A goal to start: what the person tells 駕駛員 first becomes its conversation. */
export function NewGoal({
  project,
  takesFocus = false,
  onSettings,
}: {
  project: CrewProject;
  /** The person asked for a new goal: the box takes the keyboard as it shows. */
  takesFocus?: boolean;
  onSettings: () => void;
}) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const refuse = useRefusal();
  const draftKey = `crew-new-goal-${project.id}`;
  const start = useStartGoal(project.id, draftKey);
  const [base, setBase] = useState<string | null>(null);
  const lead = leadCard(project, null);
  const hasFolder = project.folders.length > 0;
  const isAlone = project.members.every((member) => member.isLead === true);
  useEffect(() => {
    if (takesFocus) requestLeadFocus(NEW_GOAL_BOX);
  }, [takesFocus]);
  const missing = !lead ? 'noLead' : !hasFolder ? 'noFolder' : null;
  return (
    <section className={conversation.panel} aria-label={t('crew.newGoal.title')}>
      <div className={styles.intro}>
        {lead && (
          <MemberAvatar project={project.id} member={lead} size={48} className={styles.tile} />
        )}
        <h2 className={styles.title}>{t('crew.newGoal.title')}</h2>
        <p className={styles.body}>
          {t(`crew.newGoal.${missing ?? (isAlone ? 'leadOnly' : 'body')}`)}
        </p>
        {/* The one way forward for a project that cannot start a goal yet. */}
        {missing === 'noLead' && (
          <TalkButton variant="primary" onPress={() => go({ tab: 'lineup' })}>
            {t('crew.newGoal.addLead')}
          </TalkButton>
        )}
        {missing === 'noFolder' && (
          <TalkButton variant="primary" onPress={onSettings}>
            {t('crew.newGoal.addFolder')}
          </TalkButton>
        )}
        {missing === null && isAlone && (
          <TalkButton onPress={() => go({ tab: 'lineup' })}>
            {t('crew.newGoal.addMembers')}
          </TalkButton>
        )}
        {missing === null && <BasePicker project={project.id} value={base} onChange={setBase} />}
      </div>
      <div className={conversation.composerSlot}>
        <LeadComposer
          project={project}
          target={{
            kind: 'start',
            draftKey,
            isPending: start.isPending,
            blocked: missing ? t(`crew.newGoal.${missing}Short`) : undefined,
            onStart: () =>
              start.mutate(base, {
                onSuccess: (goal) => {
                  forgetDraft(draftKey);
                  go({ goal: goal.id });
                },
                onError: refuse,
              }),
          }}
        />
      </div>
    </section>
  );
}
