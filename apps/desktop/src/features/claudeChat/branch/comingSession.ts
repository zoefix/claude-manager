// The session of a new conversation whose agent names it itself: a tab opened on one has none of
// its own until the agent runs, and may never get one, as when it cannot start.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';

/** Resolves once the tab's conversation is named; to null when the tab is gone before that. */
export function comingSession(tabId: string): Promise<string | null> {
  return new Promise((resolve) => {
    const look = () => {
      const tab = useTerminalStore.getState().tabs[tabId];
      const session = tab ? useChatStore.getState().chats[tabId]?.sessionId : null;
      // Until it is named it goes by a stand-in, also when it then fails to start.
      if (tab && (!session || session === tab.standIn)) return;
      for (const stop of stops) stop();
      resolve(session ?? null);
    };
    const stops = [useChatStore.subscribe(look), useTerminalStore.subscribe(look)];
    look();
  });
}
