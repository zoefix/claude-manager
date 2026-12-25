// A conversation the daemon could no longer run, or that ended: what was said stays to be read, or
// the tab goes on as its terminal (`stopped/`). Where the engine itself failed, the terminal
// offers to start the conversation again, taking it up where it was.
import { create } from 'zustand';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatEndReason } from '@/gen/proto';
import { useChatStore } from '../chatStore';
import { isReadAnytime } from '../provider';
import { logChatTab } from '../sessionLog';
import { endConversation } from '../stopped/endConversation';
import { tabProvider } from '../tabProvider';
import { forgetCloseAsk } from '../worktree/worktreeClose';
import { dropLink, endLink } from './daemonLink';
import { withView } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { fallBackView, unavailableReason } from './viewState';

export const useEngineFailures = create<{ tabs: Readonly<Record<string, true>> }>()(() => ({
  tabs: {},
}));

export function hasEngineFailed(tabId: string): boolean {
  return useEngineFailures.getState().tabs[tabId] === true;
}

export function forgetEngineFailure(tabId: string): void {
  useEngineFailures.setState((state) => {
    if (!state.tabs[tabId]) return state;
    const { [tabId]: _gone, ...tabs } = state.tabs;
    return { tabs };
  });
}

/** The conversation is over for this tab: what the daemon said is why. */
export function endedByEngine(tabId: string, reason: ChatEndReason): void {
  if (!useChatStore.getState().viewers[tabId]) return;
  logChatTab(tabId, 'the conversation of a chat tab on the daemon engine ended', { reason });
  // A question about closing the tab was about the session that just ended.
  forgetCloseAsk(tabId);
  const isInTab = useTerminalStore.getState().tabs[tabId] !== undefined;
  if (isInTab && isReadAnytime(tabProvider(tabId))) endLink(tabId);
  else dropLink(tabId);
  // Said first: the bar over the terminal tells it, in place of the tab's usual notice.
  if (reason === 'failed' || reason === 'unsupported' || reason === 'unknown') {
    useEngineFailures.setState((state) => ({ tabs: { ...state.tabs, [tabId]: true } }));
  }
  const why = unavailableReason(reason);
  if (daemonChatOf(tabId)?.view.phase === 'unavailable') return;
  if (isInTab) endConversation(tabId, why);
  // One watched outside the tabs may be watched again: it stays as it was left.
  else changeDaemonChat(tabId, (state) => withView(state, (view) => fallBackView(view, why)));
}
