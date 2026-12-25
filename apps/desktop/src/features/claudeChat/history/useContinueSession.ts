import { useEffect, useRef, useState } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { OpenConversation, Provider } from '@/ipc/types';
import { folderOf } from '../chatTabs';
import { sharesConversations } from '../provider';
import { tabProvider } from '../tabProvider';
import { runningHostOf } from '../viewer/daemonJoin';
import { continueSession, type TakeUpChoice, tabHolding } from './historyActions';
import type { SessionSummary } from './historyProtocol';
import type { OpenPlace } from './InUseDialog';

/** How long a slow answer may hold continuing up. */
const CHECK_TIMEOUT_MS = 4000;

/** Wherever it may be open, when nothing could say. */
const UNSURE: readonly OpenPlace[] = [{ busy: false, isUnsure: true }];

/** The place, with the way to it when it is another account than `here`, the one that asks. */
function withWayThere(place: OpenConversation, session: string, here?: string): OpenPlace {
  const { instance, desktop } = place;
  if (instance === undefined || desktop || here === undefined || instance === here) return place;
  return { ...place, chat: { instance, session } };
}

/**
 * Where the session is open; null when that can't be said in time. One the background service's
 * runner runs is open nowhere to ask about: the tab joins that runner, and no second `claude`
 * starts (`viewer/daemonJoin.ts`).
 */
export async function findOpenPlaces(
  client: Pick<DaemonClient, 'call'>,
  session: string,
  instance?: string,
): Promise<readonly OpenPlace[] | null> {
  let timer: number | undefined;
  const timeout = new Promise<null>((resolve) => {
    timer = window.setTimeout(() => resolve(null), CHECK_TIMEOUT_MS);
  });
  const asked = async () => {
    if (await runningHostOf(client, session, instance)) return [];
    const places = await client.call('conversations.inUse', { session });
    return places.map((place) => withWayThere(place, session, instance));
  };
  try {
    return await Promise.race([asked(), timeout]);
  } catch {
    return null;
  } finally {
    window.clearTimeout(timer);
  }
}

/**
 * Takes a saved session up from a tab, asking first when it is open somewhere this app's tabs are
 * not (in another account's Linux, in a Claude Desktop, or in this computer's own Claude Code), or
 * when that can't be said: two that write to one session mix their messages in it. One with an
 * agent that more than one program can have open is taken up at once. It is with the tab's own
 * unless `provider` says whom.
 */
export function useAskedTakeUp(
  tabId: string,
  session: string | null,
  takeUp: (choice: TakeUpChoice) => void,
  provider?: Provider,
) {
  const client = useDaemon();
  const [places, setPlaces] = useState<readonly OpenPlace[] | null>(null);
  const [isChecking, setChecking] = useState(false);
  // An answer for a session no longer shown, or after what asked has gone, starts nothing.
  const shown = useRef(session);
  useEffect(() => {
    shown.current = session;
    return () => {
      shown.current = null;
    };
  }, [session]);

  const request = async () => {
    if (isChecking) return;
    const isShared = sharesConversations(provider ?? tabProvider(tabId));
    if (session === null || isShared || tabHolding(tabId, session)) {
      takeUp({});
      return;
    }
    setChecking(true);
    const open = await findOpenPlaces(client, session, folderOf(tabId)?.instance);
    setChecking(false);
    if (shown.current !== session) return;
    if (open?.length === 0) takeUp({});
    else setPlaces(open ?? UNSURE);
  };
  const decide = (choice: TakeUpChoice) => () => {
    setPlaces(null);
    takeUp(choice);
  };

  return {
    request: () => void request(),
    isChecking,
    /** Where it is open, or may be, while the person decides; null otherwise. */
    places,
    fork: decide({ fork: true }),
    takeOver: decide({ takesOver: true }),
    dismiss: () => setPlaces(null),
  };
}

/** Continues the previewed session, asking first when it is, or may be, open somewhere else. */
export function useContinueSession(tabId: string, session: SessionSummary) {
  return useAskedTakeUp(tabId, session.id, (choice) => continueSession(tabId, session, choice));
}
