import type { TFunction } from 'i18next';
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
import { ThreadCard } from './ThreadCard';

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
    case 'thread':
      return <ThreadCard {...props} />;
  }
}

/** What kind of thing waits, in a word. */
export function kindWord(item: Pick<CardProps['item'], 'kind'>, t: TFunction): string {
  return item.kind === 'thread'
    ? t('crew.board.inbox.kind')
    : t(`crewRail.tray.kinds.${item.kind}`);
}

/** One thing from the inbox, with what to do about it. */
export function InboxCard(props: CardProps) {
  const { t } = useTranslation();
  const { item, task, setting } = props;
  const about = task?.title ?? setting.goalOf(item.goal)?.title ?? item.worker?.name ?? item.title;
  const kind = kindWord(item, t);
  return (
    <article
      className={styles.card}
      data-kind={item.kind}
      aria-label={about ? t('crewRail.tray.card', { kind, about }) : kind}
    >
      <Body {...props} />
    </article>
  );
}
