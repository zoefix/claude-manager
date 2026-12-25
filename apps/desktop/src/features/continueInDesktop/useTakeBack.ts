import { useEffect, useRef, useState } from 'react';
import { desktopStatusesOf } from '@/features/accounts/desktop/desktopStatuses';
import type { OpenPlace } from '@/features/claudeChat/history/InUseDialog';
import { endedSession } from '@/features/claudeChat/ownSession';
import { sharesConversations } from '@/features/claudeChat/provider';
import { duplicateConversation } from '@/features/terminal/conversationActions';
import { useEngineRefusal } from '@/features/terminal/hostRefusal';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { ClaudeEngine, InstanceView } from '@/ipc/types';
import { hasGoneToDesktop, keptByDesktop, openPlacesFor } from './goneToDesktop';

/**
 * Takes the conversation of a tab that ended, or could not start, up again. While the account's
 * Claude Desktop is open, it may have the conversation open too: the person decides first, as
 * from the list. One that went there, or that never started here, is asked about whatever this
 * window knows, as another Claude Manager may show that Claude Desktop. Nobody is asked where more
 * than one program can have it open. `reopen` starts it again: `takesOver` once the person chose
 * to, though it is open there.
 */
export function useTakeBack(
  view: InstanceView,
  tab: TerminalTab,
  reopen: (takesOver?: boolean) => Promise<void>,
) {
  const client = useDaemon();
  const statuses = desktopStatusesOf(desktopAppFor(useHost()));
  // Heard from before the first press on.
  useEffect(() => statuses.subscribe(() => {}), [statuses]);
  const [places, setPlaces] = useState<readonly OpenPlace[] | null>(null);
  const [isBusy, setBusy] = useState(false);
  const isRefused = useEngineRefusal(tab) !== null;
  // An answer after the tab went off the screen starts nothing.
  const isShown = useRef(true);
  useEffect(() => {
    isShown.current = true;
    return () => {
      isShown.current = false;
    };
  }, []);

  // The background service looks as well when it starts one: the person who just asked for it
  // decides at once. Shown again later, the tab says so, and its Retry asks.
  const { error } = tab;
  const known = useRef(error);
  useEffect(() => {
    if (known.current === error) return;
    known.current = error;
    const kept = keptByDesktop(tab);
    if (kept) setPlaces([kept]);
  }, [error, tab]);

  // Busy until the background service answered: pressed on meanwhile, it would start twice.
  const start = async (takesOver?: boolean) => {
    setBusy(true);
    try {
      await reopen(takesOver);
    } finally {
      setBusy(false);
    }
  };

  const request = async () => {
    if (isBusy) return;
    const { id } = view.instance;
    const session = endedSession(tab);
    const mayBeThere =
      !sharesConversations(tab.provider) &&
      view.status.state.kind === 'running' &&
      (tab.phase === 'failed' ||
        isRefused ||
        hasGoneToDesktop(tab) ||
        statuses.get(id)?.phase === 'running');
    if (session && mayBeThere) {
      setBusy(true);
      const open = await openPlacesFor(client, id, session, tab, { isWaiting: isRefused });
      if (!isShown.current) return;
      if (open.length > 0) {
        setBusy(false);
        setPlaces(open);
        return;
      }
    }
    await start();
  };

  return {
    request: () => void request(),
    /** Looks where it is open, or starts it. */
    isBusy,
    /** Where it is open, while the person decides; null otherwise. */
    places,
    /** `engine`: the sign-in the copy works with, when that is not this conversation's. */
    fork: (engine?: ClaudeEngine) => {
      const session = endedSession(tab);
      setPlaces(null);
      if (session) duplicateConversation(tab.id, session, engine);
    },
    takeOver: () => {
      setPlaces(null);
      void start(true);
    },
    dismiss: () => setPlaces(null),
  };
}
