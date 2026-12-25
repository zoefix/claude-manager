// 「在桌面版繼續」 for the account on screen: whether it can be offered, and having one of its
// conversations go.
import { useCallback, useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { desktopStatusesOf } from '@/features/accounts/desktop/desktopStatuses';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import { endedTabHolding } from '@/features/claudeChat/history/historyActions';
import { offersDesktopApp } from '@/features/claudeChat/provider';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { currentLanguage, i18n } from '@/i18n';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { noteTabWent, saysItWent } from './goneToDesktop';
import { startMove } from './moveFlow';
import { isStripShown, type MoveSubject } from './moves';
import { forgetPhone } from './phoneSince';
import { problemText } from './problems';

export interface ContinueInDesktop {
  /** Whether this computer can show Claude Desktop, and the account has one, at all. */
  isSupported: boolean;
  /** Why the account can't open it now; undefined when it can. */
  blocked: string | undefined;
  start(session: string, title: string): void;
}

/** The tab it was in says so itself, where that one is on screen. */
async function sayItWent({ instance, slot, session, title }: MoveSubject): Promise<void> {
  forgetPhone(session);
  const tab = endedTabHolding(slot, session);
  if (tab !== null && !(await saysItWent(tab))) noteTabWent(tab);
  const isOnScreen =
    tab !== null && isStripShown(instance) && useTerminalStore.getState().active[slot] === tab;
  const words = i18n.t('continueInDesktop.went');
  if (isOnScreen) announce(words);
  else showToast({ title: words, description: title, tone: 'success' });
}

export function useContinueInDesktop(view: InstanceView): ContinueInDesktop {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const dialogs = useDialogs();
  const cantStart = useCantStart(view);
  const bridge = desktopAppFor(host);
  const statuses = desktopStatusesOf(bridge);
  // Heard from before the first press on.
  useEffect(() => statuses.subscribe(() => {}), [statuses]);
  const { kind } = view.status.state;
  const isLeaving = kind === 'stopping' || kind === 'deleting';
  const isUp = kind === 'running' || kind === 'starting';
  const start = useCallback(
    (session: string, title: string) => {
      const { id: instance, slot } = view.instance;
      void startMove(
        {
          client,
          bridge,
          statuses,
          ask: (work) =>
            new Promise((answer) => dialogs.open({ kind: 'continueInDesktop', work, answer })),
          went: sayItWent,
          report: (problem) => {
            const { title, hint } = problemText(problem, i18n.t, (error) =>
              describeAccountError(error, view, currentLanguage()),
            );
            showToast({ title, description: hint, tone: 'error' });
          },
        },
        { instance, slot, session, title },
      );
    },
    [client, bridge, statuses, dialogs, view],
  );
  return {
    isSupported: bridge.isSupported && offersDesktopApp(view.instance),
    blocked: isLeaving ? t('startChoice.unavailable.busy') : isUp ? undefined : cantStart,
    start,
  };
}
