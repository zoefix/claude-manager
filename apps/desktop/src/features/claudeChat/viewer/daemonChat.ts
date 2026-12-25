// A chat tab's conversation, which the daemon runs, as the rest of the chat reaches it
// (`stage2.md`, 前端): how it starts and is taken up again, its watch, and each of the person's
// actions.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatPane } from '../chatModel';
import { useChatStore } from '../chatStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { isChatOver } from '../stopped/endedChat';
import { linkOf } from './daemonLink';

export { daemonPort, detachDaemonPort, detachedPortSettled } from './daemonAsk';
export {
  answerInTerminal,
  answerQuestion,
  answerRequest,
  answerWithOption,
  approvePlan,
  canSkipQuestions,
  setEngine,
  stop,
} from './daemonCommands';
export { fetchImage, fillContent } from './daemonContent';
export {
  reconnectMcp,
  refresh,
  stopTask,
  switchEffort,
  switchFast,
  switchMode,
  switchModel,
  switchOutputStyle,
  switchTier,
  switchUltracode,
} from './daemonControls';
export { forgetDaemonChat } from './daemonLeave';
export { discard, sendNow, takeBack, takeBackAll, tellNow } from './daemonQueue';
export { sendDraft, sendMessage } from './daemonSend';
export { startDaemonTab, watchDaemonHost } from './daemonStart';
export { stopTurn } from './daemonStop';
export { isDaemonTab } from './daemonTabs';
export { showEarlier, watchChat } from './daemonWatch';

/** The person saw how the conversation stands: its "not seen" goes, for every viewer. */
export function markSeen(tabId: string): void {
  useChatStore.getState().markSeen(tabId);
  const link = linkOf(tabId);
  if (link) void link.calls.seen({ chat: link.chat }).catch(() => {});
}

/** A `claude` that goes on without its conversation has nothing but its terminal to show. */
function hasOnlyTerminal(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  const tab = useTerminalStore.getState().tabs[tabId];
  return chat?.phase === 'unavailable' && !(tab && isChatOver(tab, chat));
}

/** Chat or terminal: cards stay in the chat either way, until answered in the terminal. */
export function showPane(tabId: string, pane: ChatPane): void {
  if (pane === 'chat' && hasOnlyTerminal(tabId)) return;
  useChatStore.getState().showPane(tabId, pane);
  noteRecordChange(tabId);
}
