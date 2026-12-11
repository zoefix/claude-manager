// The `crew_terminal_waits` notice as a toast in the window: what only the person answers where
// Claude Code shows it (a menu of its own, a permission, a plan) has held a task's conversation
// for ten minutes, then for an hour. The shell notifies the system too.
import type { TFunction } from 'i18next';
import type { Notice } from '@/ipc/types';
import { nestQuotes, spacedName, tightenPunctuation, wrapperIn } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';

export interface HeldTask {
  project: string;
  goal: string;
  task: string;
}

const WAITS = ['permission', 'plan'] as const;

export function terminalNoticeToast(
  notice: Notice,
  t: TFunction,
  open: (held: HeldTask) => void,
): ToastMessage | null {
  if (notice.code !== 'crew_terminal_waits') return null;
  const { minutes, project, goal, task, title, member, kind, menu } = notice.params ?? {};
  const key = minutes === '60' ? 'hour' : 'minutes';
  const wrapper = wrapperIn(t(`crewPanels.notice.terminal.${key}`, { name: '', title: '' }));
  const headline = tightenPunctuation(
    t(`crewPanels.notice.terminal.${key}`, {
      name: spacedName(member ?? ''),
      title: nestQuotes(title || t('crew.goals.untitled'), wrapper),
      minutes: Number(minutes ?? 10),
    }),
  );
  const waits = WAITS.find((each) => each === kind) ?? 'terminal';
  return {
    title: headline,
    description: menu
      ? t('crewPanels.notice.terminal.menu', { menu: nestQuotes(menu, wrapper) })
      : t(`crewPanels.notice.terminal.${waits}`),
    tone: 'warn',
    ...(project && goal && task
      ? { action: { label: t('crew.notice.view'), onAction: () => open({ project, goal, task }) } }
      : {}),
  };
}
