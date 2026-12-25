// The `crew_terminal_waits` notice as a toast in a linked window: what only the person answers
// where its program shows it (a menu of its own, a permission, a plan, a question) has held a
// task's conversation for ten minutes, then for an hour.
import type { TFunction } from 'i18next';
import type { Notice, TeamMemberRef } from '@/ipc/types';
import { nestQuotes, spacedName, tightenPunctuation, wrapperIn } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';
import { runsInTerminal } from '../model/workers';

export interface HeldTask {
  project: string;
  goal: string;
  task: string;
}

const WAITS = ['permission', 'plan'] as const;

/** Where it waits: as the notice says, else where such a question or its member can show it. */
function isInChat({ params }: Notice, worker: TeamMemberRef | undefined): boolean {
  if (params?.place) return params.place === 'conversation';
  if (params?.kind === 'question') return true;
  return worker !== undefined && !runsInTerminal(worker);
}

/** `worker`: who does the task, where that is known. */
export function terminalNoticeToast(
  notice: Notice,
  t: TFunction,
  open: (held: HeldTask) => void,
  worker?: TeamMemberRef,
): ToastMessage | null {
  if (notice.code !== 'crew_terminal_waits') return null;
  const { minutes, project, goal, task, title, member, kind, menu } = notice.params ?? {};
  const place = isInChat(notice, worker) ? 'conversation' : 'terminal';
  const key = minutes === '60' ? 'hour' : 'minutes';
  const wrapper = wrapperIn(t(`crewPanels.notice.${place}.${key}`, { name: '', title: '' }));
  const headline = tightenPunctuation(
    t(`crewPanels.notice.${place}.${key}`, {
      name: spacedName(member ?? ''),
      title: nestQuotes(title || t('crew.goals.untitled'), wrapper),
      minutes: Number(minutes ?? 10),
    }),
  );
  const waits = WAITS.find((each) => each === kind);
  const what =
    place === 'conversation'
      ? t(`crewPanels.notice.conversation.${waits ?? 'question'}`)
      : t(`crewPanels.notice.terminal.${waits ?? 'terminal'}`);
  return {
    title: headline,
    description: menu
      ? t('crewPanels.notice.terminal.menu', { menu: nestQuotes(menu, wrapper) })
      : what,
    tone: 'warn',
    ...(project && goal && task
      ? { action: { label: t('crew.notice.view'), onAction: () => open({ project, goal, task }) } }
      : {}),
  };
}
