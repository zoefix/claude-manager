// What a goal says of itself in one line: why it waits, what needs the person, else how its tasks
// stand.
import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { programName } from '@/features/claudeChat/provider';
import { useCrewPause } from '@/ipc/crewQueries';
import type {
  CrewGoal,
  CrewGoalWaiting,
  PluginActor,
  TeamHandoverCause,
  TeamMemberName,
} from '@/ipc/types';
import { triedAgainAt } from '../model/goalWait';
import { isSetAside } from '../model/landing';
import { pluginName } from '../model/plugins';
import {
  type Clock,
  fullName,
  heldWords,
  problemWords,
  restWords,
  type StateWords,
  shortWords,
} from '../model/words';
import { plainName, providerOfWorker, workerKey } from '../model/workers';
import { useWhen } from '../useWhen';

/** What runs a goal's conversation where `lead` leads it: Claude Code unless it is known not to. */
export function leadProgram(lead: TeamMemberName | undefined): string {
  return programName(lead && providerOfWorker(lead.worker));
}

/** Why no lead runs a goal now; `pausedBy` is the plugin that paused all work, if one did. */
export function goalWaitWords(
  waiting: CrewGoalWaiting | undefined,
  clock: Clock,
  t: TFunction,
  pausedBy?: PluginActor,
): string {
  const name = waiting?.worker?.name ?? t('crew.lead.name');
  const agent = waiting?.worker ? fullName(t, waiting.worker) : name;
  switch (waiting?.reason) {
    case 'no_lead':
      return t('crew.goalWait.no_lead');
    case 'seats_full':
      return t('crew.goalWait.seats_full');
    case 'resting':
      return restWords(t, waiting.until, clock, name);
    case 'signed_out':
      return problemWords(t, 'signed_out', agent);
    case 'needs_authorization':
      return problemWords(t, 'needs_authorization', agent);
    case 'held':
      return heldWords(t, name);
    case 'unavailable':
      return problemWords(t, undefined, agent);
    case 'folder_not_shared':
      return t('crew.goalWait.folder_not_shared', { name });
    case 'claude_not_ready':
      return triedAgainAt(waiting) === undefined
        ? t('crew.goalWait.claude_not_ready', {
            name: waiting.worker ? plainName(waiting.worker) : name,
            program: leadProgram(waiting.worker),
          })
        : t('crew.goalWait.sandboxBusy', { name });
    case 'paused':
      return pausedBy
        ? t('crew.goalWait.pausedByPlugin', { name: pluginName(t, pausedBy) })
        : t('crew.goalWait.paused');
    case 'memory':
      return shortWords(t, waiting.short, name);
    case 'chats':
      return t('crewRail.goalWait.chats');
    case undefined:
      return t('crew.goalWait.plain');
  }
}

/** What the wait comes to beside that: in the person's words, or as the programs said it. */
export function goalWaitDetail(
  waiting: CrewGoalWaiting | undefined,
  clock: Clock,
  t: TFunction,
): string | undefined {
  const again = triedAgainAt(waiting);
  const program = leadProgram(waiting?.worker);
  if (again !== undefined) return t('crew.goalWait.triedAgainAt', { time: clock(again), program });
  if (!waiting?.why) return waiting?.detail;
  const name = waiting.worker?.name ?? t('crew.lead.name');
  return t(`crew.goalWait.why.${waiting.why}`, { name, program });
}

/** The same lead goes on, in a new conversation. */
export function isAnewCause(
  cause: TeamHandoverCause | undefined,
): cause is 'record_too_large' | 'started_anew' | 'record_missing' {
  return cause === 'record_too_large' || cause === 'started_anew' || cause === 'record_missing';
}

/** What an answer of the goal's lead waits for just now, while it starts or runs. */
export function delayWords(
  { delay, lead }: Pick<CrewGoal, 'delay' | 'lead'>,
  t: TFunction,
): string | null {
  if (!delay) return null;
  const left = delay.worker;
  switch (delay.reason) {
    case 'linux':
      return t('crew.delay.linux', { name: left?.name ?? lead?.name ?? t('crew.lead.name') });
    case 'claude':
      return t('crew.delay.claude', { program: leadProgram(left ?? lead) });
    case 'compacting':
      return t('crew.delay.compacting');
    case 'handover': {
      const next = lead && left && workerKey(lead.worker) !== workerKey(left.worker) ? lead : null;
      if (isAnewCause(delay.cause) && !next) return t('crew.delay.anew');
      if (!left) return t('crew.delay.handover.plain');
      const cause = t(`crew.cause.${delay.cause ?? 'other'}`);
      return next
        ? t('crew.delay.handover.to', { from: left.name, cause, to: next.name })
        : t('crew.delay.handover.from', { from: left.name, cause });
    }
  }
}

/** Its lead's last turn failed on something that passes: when it goes on by itself. */
export function goesOnWords(
  { goesOnAt }: Pick<CrewGoal, 'goesOnAt'>,
  clock: Clock,
  t: TFunction,
): string | null {
  return goesOnAt === undefined ? null : t('crew.delay.goesOnAt', { time: clock(goesOnAt) });
}

export function useGoalWords(): (goal: CrewGoal) => StateWords {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const { data: pause } = useCrewPause();
  return (goal) => {
    if (goal.state === 'waiting') {
      return { text: goalWaitWords(goal.waiting, clock, t, pause?.plugin), tone: 'rest' };
    }
    if (goal.menuSince !== undefined) return { text: t('crew.goals.menu'), tone: 'you' };
    const { needsYou, working, forLead, waiting, unlanded } = goal.counts;
    if (needsYou > 0) {
      return { text: t('crew.goals.parts.needsYou', { count: needsYou }), tone: 'you' };
    }
    if (goal.landing?.state === 'blocked' && !isSetAside(goal.landing)) {
      return { text: t(`crew.goals.landing.${goal.landing.problem ?? 'git'}`), tone: 'you' };
    }
    if (goal.newsWaits) return { text: t('crew.goals.newsWaits'), tone: 'you' };
    const quiet = (text: string): StateWords => ({ text, tone: 'quiet' });
    const delay = delayWords(goal, t) ?? goesOnWords(goal, clock, t);
    if (delay) return quiet(delay);
    if (goal.state === 'starting') return quiet(t('crew.goals.starting'));
    if (working > 0) return quiet(t('crew.goals.parts.working', { count: working }));
    if (forLead > 0) return quiet(t('crew.goals.parts.forLead', { count: forLead }));
    if (waiting > 0) return quiet(t('crew.goals.parts.waiting', { count: waiting }));
    // Nothing open is left: what was merged and is not in the work branch yet, else closed tasks
    // tell a goal that did them from one with none yet.
    if (unlanded > 0) return quiet(t('crew.goals.parts.merged', { count: unlanded }));
    return quiet(goal.counts.closed > 0 ? t('crew.goals.allDone') : t('crew.goals.empty'));
  };
}
