import { useTranslation } from 'react-i18next';
import type { CardProps } from './cardSetting';
import {
  FolderCard,
  GoToChatCard,
  LeadAskCard,
  MergeCard,
  OrgSettingsCard,
  SignInCard,
} from './GoalCards';
import styles from './InboxCard.module.css';
import { ApprovalAsk, HandInAsk, QuestionAsk } from './MemberCards';
import { NewGoalCard } from './NewGoalCard';
import { RuleCard } from './RuleCard';

function Body(props: CardProps) {
  switch (props.item.kind) {
    case 'question':
      return <QuestionAsk {...props} />;
    case 'approval':
      return <ApprovalAsk {...props} />;
    case 'ask':
    case 'report':
      return <LeadAskCard {...props} />;
    case 'merge':
      return <MergeCard {...props} />;
    case 'hand_in':
      return <HandInAsk {...props} />;
    case 'lineup':
    case 'lead_menu':
    case 'chat_card':
      return <GoToChatCard {...props} />;
    case 'folder':
      return <FolderCard {...props} />;
    case 'sign_in':
    case 'authorize':
      return <SignInCard {...props} />;
    case 'org_settings':
      return <OrgSettingsCard {...props} />;
    case 'new_goal':
      return <NewGoalCard {...props} />;
    case 'rule':
      return <RuleCard {...props} />;
  }
}

/** One thing from the inbox, with what to do about it. */
export function InboxCard(props: CardProps) {
  const { t } = useTranslation();
  const { item, task, setting } = props;
  const about = task?.title ?? setting.goalOf(item.goal)?.title ?? item.worker?.name ?? item.title;
  const kind = t(`crewRail.tray.kinds.${item.kind}`);
  const { selection } = setting;
  const isPicked = item.kind === 'approval' && task !== undefined && selection.ids.has(task.id);
  return (
    <article
      className={styles.card}
      data-kind={item.kind}
      data-picked={(selection.isOn && isPicked) || undefined}
      aria-label={about ? t('crewRail.tray.card', { kind, about }) : kind}
    >
      <Body {...props} />
    </article>
  );
}
