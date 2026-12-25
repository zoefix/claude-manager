import { useTranslation } from 'react-i18next';
import { MessageActions } from '@/features/claudeChat/branch/MessageActions';
import { ChatImages } from '@/features/claudeChat/ChatImages';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { modelLabel } from '@/features/claudeChat/modelCatalog';
import { useAccountModels } from '@/features/claudeChat/models/useModelRows';
import type { CrewGoal, CrewMember, CrewProject, TeamMemberName } from '@/ipc/types';
import { accountOf, providerOfWorker, workerKey } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';
import { useWhen } from '../useWhen';
import { useItemTime } from './itemTimes';
import type { SayHeadRow } from './leadRows';
import styles from './TalkRows.module.css';

type UserItem = Extract<ChatItem, { kind: 'user' }>;

type LedGoal = Pick<CrewGoal, 'lead' | 'leadChanges'>;

/** Who ran the goal at `at`: the one a later change moved it from, else its lead now. */
function leadAt(goal: LedGoal, at: number | null): TeamMemberName | null {
  if (at === null) return goal.lead ?? null;
  const later = (goal.leadChanges ?? []).find((change) => Date.parse(change.at) > at);
  return later?.from ?? goal.lead ?? null;
}

/** The lead card of `lead`, else the first one the project has. */
export function leadCard(
  project: CrewProject,
  lead: TeamMemberName | null | undefined,
): CrewMember | undefined {
  const leads = project.members.filter((member) => member.isLead === true);
  const key = lead ? workerKey(lead.worker) : null;
  return leads.find((member) => workerKey(member.worker) === key) ?? leads[0];
}

/**
 * Where 駕駛員 starts to answer: its tile, 「駕駛員」, and who answers on what model the first time
 * (and after 駕駛員 changed), else when.
 */
export function SayHead({
  chatKey,
  project,
  goal,
  head,
  isNew = false,
}: {
  chatKey: string;
  project: CrewProject;
  goal: LedGoal;
  head: SayHeadRow;
  /** 駕駛員 just started to answer: the head comes in with its words. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const at = useItemTime(chatKey, head.say.item);
  const lead = leadAt(goal, at);
  const card = leadCard(project, lead);
  const { rows } = useAccountModels(card && accountOf(card.worker), card?.engine, {
    isEnabled: Boolean(card?.model),
    provider: card && providerOfWorker(card.worker),
  });
  let meta: string | null = null;
  if (head.say.namesWho) {
    const parts = [lead?.name, modelLabel(card?.model, rows)];
    meta = parts.filter(Boolean).join(' · ') || null;
  } else if (at !== null) {
    meta = when.clock(at);
  }
  return (
    <div className={styles.head} data-say-head data-arrived={isNew || undefined}>
      {card ? (
        <MemberAvatar project={project.id} member={card} size={30} className={styles.tile} />
      ) : (
        <span className={styles.tile} aria-hidden="true" />
      )}
      <span className={styles.name}>{card?.name ?? t('crew.lead.name')}</span>
      {meta && <span className={styles.meta}>{meta}</span>}
    </div>
  );
}

/** What the person said, on the right, with when under it. */
export function OwnerBubble({
  tabId,
  item,
  onCopy,
  isNew = false,
}: {
  tabId: string;
  item: UserItem;
  onCopy: (text: string) => void;
  /** Just read: it settles in where it waited, and says so a moment. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const at = useItemTime(tabId, item.id);
  return (
    <div className={styles.owner} data-item-id={item.id} data-settled={isNew || undefined}>
      <ChatImages tabId={tabId} images={item.images} saved={item.savedImages} />
      {item.text && <div className={styles.bubble}>{item.text}</div>}
      <div className={styles.ownerMeta}>
        <div className={styles.beside}>
          {isNew && item.fromQueue && <span className={styles.read}>{t('crew.stage.read')}</span>}
          <MessageActions
            tabId={tabId}
            text={item.text}
            target={{ kind: 'prompt', id: item.id, ref: item.ref }}
            className={styles.actions}
            onCopy={onCopy}
          />
        </div>
        {at !== null && <span className={styles.time}>{when.clock(at)}</span>}
      </div>
    </div>
  );
}
