import { useShallow } from 'zustand/react/shallow';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { type TabActivity, tabActivityOf } from '@/features/claudeChat/tabActivity';
import { refusedEngine } from '@/features/engines/engineRefusal';
import { needsCodexSignIn, useHostRefusals } from './hostRefusal';
import { useTerminalStore } from './terminalStore';

const URGENCY: readonly TabActivity[] = ['waiting', 'working', 'unseen', 'tasks'];

/** The mark that matters most: an answer wanted, work going on, news, then background tasks. */
export function mostUrgent(activities: readonly (TabActivity | null)[]): TabActivity | null {
  return URGENCY.find((activity) => activities.includes(activity)) ?? null;
}

/**
 * Whether one of the tabs `ids` waits for a sign-in: `useEngineRefusal` and `needsCodexSignIn`,
 * asked of many at once.
 */
export function useWaitsForSignIn(ids: readonly string[]): boolean {
  const told = useHostRefusals((state) => state.tabs);
  return useTerminalStore((state) =>
    ids.some((id) => {
      const tab = state.tabs[id];
      if (tab?.kind !== 'claude') return false;
      if (needsCodexSignIn(tab)) return true;
      if (tab.phase === 'failed' && refusedEngine(tab.error)) return true;
      return (tab.phase === 'exited' || tab.phase === 'failed') && told[id] !== undefined;
    }),
  );
}

/**
 * What the most pressing of these is up to, as their own rows would show it: the tabs `ids`, of
 * which only a session that is up has a turn to tell of and the one on screen has no news, and
 * `runs`, conversations that run without a tab here. One that waits for a sign-in waits on the
 * person, too.
 */
export function useFoldedActivity(
  ids: readonly string[],
  runs: readonly (TabActivity | null)[],
): TabActivity | null {
  const live = useTerminalStore(
    useShallow((state) => ids.filter((id) => state.tabs[id]?.phase === 'ready')),
  );
  const onScreen = useTerminalStore((state) => {
    const slot = live[0] === undefined ? undefined : state.tabs[live[0]]?.slot;
    return slot === undefined ? null : (state.active[slot] ?? null);
  });
  const waitsForSignIn = useWaitsForSignIn(ids);
  return useChatStore((state) =>
    mostUrgent([
      waitsForSignIn ? 'waiting' : null,
      ...live.map((id) => tabActivityOf(state.chats[id], id === onScreen)),
      ...runs,
    ]),
  );
}
