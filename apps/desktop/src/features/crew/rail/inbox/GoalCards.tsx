// What waits for the person beyond one member's wait: 駕駛員's questions and reports, a merge to
// agree to, a lineup to look at, a folder or sign-in to give, settings that do not load, and a
// card or menu 駕駛員 waits at.
import {
  FolderLock,
  GitMerge,
  type LucideIcon,
  MessageSquareText,
  MessagesSquare,
  SquareTerminal,
  UsersRound,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamMemberName } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { useStartAnyway } from '../../lineup/useStartAnyway';
import { fullName } from '../../model/words';
import { isAccount, workerKey } from '../../model/workers';
import { MemberAvatar } from '../../people/MemberAvatar';
import { WorkerFace } from '../../people/WorkerFace';
import { GiveFolder } from '../../project/GiveFolder';
import { EngineFixButton } from '../../ui/EngineFixButton';
import { TalkButton } from '../../ui/TalkButton';
import { useEngineOf } from '../../useWorkers';
import { AskBody } from './AskBody';
import { CardHead, CardText, Mark } from './CardParts';
import type { CardProps } from './cardSetting';
import styles from './InboxCard.module.css';
import { useAnswers } from './useAnswers';

/** From 駕駛員, about a goal: pressed it shows the conversation. */
export function LeadHead({
  item,
  setting,
  icon,
}: Pick<CardProps, 'item' | 'setting'> & { icon: LucideIcon }) {
  const { t } = useTranslation();
  const goal = setting.goalOf(item.goal);
  return (
    <CardHead
      face={<Mark icon={icon} />}
      who={t('crew.lead.name')}
      about={goal?.title || item.title}
      at={item.at}
      onOpen={() => item.goal && setting.onGoal(item.goal)}
    />
  );
}

export function LeadAskCard({ item, task, setting }: CardProps) {
  const isReport = item.kind === 'report';
  const member = setting.context.memberOf(task?.member);
  const ask = {
    id: item.id ?? '',
    kind: isReport ? ('report' as const) : ('question' as const),
    text: item.text ?? '',
    ...(item.options ? { options: item.options } : {}),
    ...(item.recommended ? { recommended: item.recommended } : {}),
    ...(item.urgency ? { urgency: item.urgency } : {}),
    ...(item.due ? { due: item.due } : {}),
    at: item.at,
  };
  return (
    <>
      {isReport && task ? (
        <CardHead
          face={
            member ? (
              <MemberAvatar project={setting.project.id} member={member} size={18} />
            ) : (
              <WorkerFace worker={task.worker} name={task.workerName} size={18} />
            )
          }
          who={task.memberName}
          about={task.title}
          at={item.at}
          onOpen={(at) => setting.onOpen(task.id, at)}
        />
      ) : (
        <LeadHead item={item} setting={setting} icon={MessageSquareText} />
      )}
      {item.goal && <AskBody project={setting.project.id} goal={item.goal} ask={ask} />}
    </>
  );
}

/** A card whose way on is a button or two. */
function Notice({ head, text, children }: { head: ReactNode; text: string; children: ReactNode }) {
  return (
    <>
      {head}
      <CardText text={text} />
      <div className={styles.actions}>{children}</div>
    </>
  );
}

export function MergeCard({ item, setting }: CardProps) {
  const { t } = useTranslation();
  const answers = useAnswers(setting.project.id, item.key);
  const goal = setting.goalOf(item.goal);
  const into = goal?.landing?.into;
  const title = goal?.title || item.title || t('crew.goals.untitled');
  const id = item.goal;
  return (
    <Notice
      head={
        <CardHead
          face={<Mark icon={GitMerge} />}
          who={title}
          at={item.at}
          onOpen={() => id && setting.onGoal(id)}
        />
      }
      text={into ? t('crewRail.tray.mergeText', { into }) : t('crewRail.tray.mergeTextBare')}
    >
      <TalkButton
        size="small"
        variant="primary"
        isPending={answers.running === 'land'}
        onPress={() => id && void answers.land(id)}
      >
        {into ? t('crewRail.tray.merge', { into }) : t('crewRail.tray.mergeBare')}
      </TalkButton>
      <TalkButton size="small" onPress={() => id && setting.onGoal(id)}>
        {t('crewRail.tray.look')}
      </TalkButton>
    </Notice>
  );
}

/** A lineup, or what 駕駛員 waits for in its conversation: one press goes there. */
export function GoToChatCard({ item, setting }: CardProps) {
  const { t } = useTranslation();
  const id = item.goal;
  const kind = item.kind;
  const [icon, text, action] =
    kind === 'lineup'
      ? [UsersRound, item.text || t('crewRail.tray.lineupText'), t('crewRail.tray.viewLineup')]
      : kind === 'lead_menu'
        ? [SquareTerminal, t('crewRail.tray.menuText'), t('crewRail.tray.openChat')]
        : [MessagesSquare, t('crewRail.tray.cardText'), t('crewRail.tray.openChat')];
  return (
    <Notice head={<LeadHead item={item} setting={setting} icon={icon} />} text={text}>
      <TalkButton size="small" onPress={() => id && setting.onGoal(id)}>
        {action}
      </TalkButton>
    </Notice>
  );
}

export function FolderCard({ item, task, setting }: CardProps) {
  const folder = item.folder;
  if (!folder) return null;
  const id = item.task;
  return (
    <>
      <CardHead
        face={<Mark icon={FolderLock} />}
        who={folder.name}
        about={task?.title ?? item.title}
        at={item.at}
        task={id}
        isMarked={!setting.selection.isOn && id !== undefined}
        onOpen={(at) => {
          if (id) setting.onOpen(id, at);
          else if (item.goal) setting.onGoal(item.goal);
        }}
      />
      <GiveFolder project={setting.project.id} wider={folder} />
    </>
  );
}

/** About an account or agent: pressed it shows the lineup. */
function WorkerHead({
  item,
  setting,
  worker,
}: Pick<CardProps, 'item' | 'setting'> & { worker: TeamMemberName }) {
  return (
    <CardHead
      face={<WorkerFace worker={worker.worker} name={worker.name} size={18} />}
      who={worker.name}
      at={item.at}
      onOpen={setting.onLineup}
    />
  );
}

/** An account or agent that needs the person once before it can work. */
export function SignInCard({ item, setting }: CardProps) {
  const { t } = useTranslation();
  const engineOf = useEngineOf();
  const worker = item.worker;
  if (!worker) return null;
  const key = workerKey(worker.worker);
  const member = setting.project.members.find((each) => workerKey(each.worker) === key);
  const isAuthorize = item.kind === 'authorize';
  const lineup = (
    <TalkButton size="small" onPress={setting.onLineup}>
      {t('crewRail.tray.toLineup')}
    </TalkButton>
  );
  const name = spacedName(fullName(t, worker));
  return (
    <Notice
      head={<WorkerHead item={item} setting={setting} worker={worker} />}
      text={tightenPunctuation(
        t(isAuthorize ? 'crewRail.tray.authorizeText' : 'crewRail.tray.signedOutText', { name }),
      )}
    >
      {isAccount(worker.worker) ? (
        <EngineFixButton
          worker={worker.worker}
          engine={isAuthorize ? 'desktop' : engineOf(worker.worker, member?.engine)}
          look="primary"
          fallback={lineup}
        />
      ) : (
        lineup
      )}
    </Notice>
  );
}

/**
 * An account or agent whose organization's required settings do not load. It is tried again by
 * itself, and at once when asked.
 */
export function OrgSettingsCard({ item, setting }: CardProps) {
  const { t } = useTranslation();
  const anyway = useStartAnyway();
  const worker = item.worker;
  if (!worker) return null;
  const name = spacedName(fullName(t, worker));
  return (
    <Notice
      head={<WorkerHead item={item} setting={setting} worker={worker} />}
      text={tightenPunctuation(t('crewRail.tray.orgSettingsText', { name }))}
    >
      <TalkButton
        size="small"
        variant="primary"
        isPending={anyway.isStarting(worker.worker)}
        onPress={() => anyway.start(worker.worker)}
      >
        {t('crewLineup.editor.tryNow')}
      </TalkButton>
      <TalkButton size="small" onPress={setting.onLineup}>
        {t('crewRail.tray.toLineup')}
      </TalkButton>
    </Notice>
  );
}
