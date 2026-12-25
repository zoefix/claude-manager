// What closing a tab would cut off or lose, as this window knows it: a turn, a question to the
// person, tasks in the background, messages that wait, a draft that has nowhere to stay, a shell's
// program. And which conversations are in the list without a tab.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { readDraft } from '@/features/claudeChat/draft/draftStore';
import { isDraftKept } from '@/features/claudeChat/draft/keptDrafts';
import { isTakenOver } from '@/features/claudeChat/pluginChat';
import { tabActivityOf } from '@/features/claudeChat/tabActivity';
import { runningCount } from '@/features/claudeChat/tasks/panelTasks';
import { chatHostOf } from '@/features/terminal/chatHosts';
import { hostRecordOf } from '@/features/terminal/hostRecord';
import { isConversationRunning } from '@/features/terminal/hostRuns';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceId } from '@/ipc/types';
import { type ConversationNode, isLiveTab, type ShellNode } from '../sidebarTree';
import { chatKey, useRunningTasksStore } from '../useDaemonRunningTasks';

export interface Unfinished {
  /** Claude answers, or waits for the person's answer; `unknown`: only its terminal could say. */
  activity: 'working' | 'waiting' | 'unknown' | null;
  /** Subagents and background tasks that run. */
  tasks: number;
  /** Messages that wait for the turn to end. */
  queued: number;
  /** Words, pictures or files not sent, in a conversation that is gone with its tab. */
  losesDraft: boolean;
  /** A shell that does not wait at its prompt. */
  mayRun: boolean;
}

/** The end of a shell's prompt. A figure in percent, as a download shows, is none. */
const PROMPT = /(?:[$#❯➜]|[^\d\s]%)\s*$/u;

export const endsAtPrompt = (line: string): boolean => PROMPT.test(line);

/**
 * Closing the tab hands the conversation back, still running, to the phone that started it or
 * the plugin that opened it (`hostEnd.ts`): nothing it does is cut off.
 */
function goesOnWithoutTab(tabId: string): boolean {
  const host = chatHostOf(tabId);
  if (host?.engine !== 'daemon' || !isConversationRunning(host)) return false;
  const record = hostRecordOf(tabId);
  if (record?.origin === 'phone') return true;
  if (!record?.plugin) return false;
  return !isTakenOver(useChatStore.getState().chats[tabId]?.items ?? []);
}

export type Stays = 'all' | 'some' | 'none';

/** Of the conversations among the rows, those still in the list with their tabs closed. */
export function staysOf(rows: readonly (ConversationNode | ShellNode)[]): Stays {
  const conversations = rows.filter((row) => row.kind === 'conversation');
  const gone = conversations.filter(
    ({ tab, indexed }) => tab !== null && indexed === null && !isDraftKept(tab.id),
  ).length;
  if (gone === conversations.length) return 'none';
  return gone === 0 ? 'all' : 'some';
}

/** Null when closing it loses nothing, and for a conversation no tab holds. */
export function unfinishedIn(instance: InstanceId, node: ConversationNode): Unfinished | null {
  const tab = node.tab ? useTerminalStore.getState().tabs[node.tab.id] : undefined;
  if (!tab) return null;
  const { text, images, files } = readDraft(tab.id);
  const hasDraft = text.trim() !== '' || images.length > 0 || files.length > 0;
  const losesDraft = hasDraft && !isDraftKept(tab.id);
  const chat = useChatStore.getState().chats[tab.id];
  const goesOn = goesOnWithoutTab(tab.id);
  const isCutOff = isLiveTab(tab) && !goesOn;
  // Down to its terminal, the conversation says nothing here of what Claude does.
  const isUnknown = isCutOff && chat?.phase === 'unavailable';
  const mark = isUnknown ? 'unknown' : isCutOff ? tabActivityOf(chat) : null;
  const key = node.session ? chatKey(instance, node.session) : '';
  const known = useRunningTasksStore.getState().chats[key]?.length ?? 0;
  const found: Unfinished = {
    activity: mark === 'unseen' || mark === 'tasks' ? null : mark,
    tasks: isCutOff ? Math.max(chat ? runningCount(chat.tasks) : 0, known) : 0,
    queued: goesOn ? 0 : (chat?.waiting.length ?? 0),
    losesDraft,
    mayRun: false,
  };
  const isIdle = !found.activity && found.tasks === 0 && found.queued === 0 && !losesDraft;
  return isIdle ? null : found;
}

/**
 * Linux does not say what runs in a shell, so its screen has to: null when it waits at its prompt.
 * One whose screen this window never had may run something. A conversation that goes on in a
 * terminal goes on without it too.
 */
export async function unfinishedInShell(node: ShellNode): Promise<Unfinished | null> {
  const tab = useTerminalStore.getState().tabs[node.tab.id];
  if (!tab || !isLiveTab(tab) || tab.continues) return null;
  // Loaded already wherever a terminal is (`tabActions.ts`).
  const { readTerminalTail } = await import('@/features/terminal/terminalRegistry');
  if (endsAtPrompt(readTerminalTail(tab.id, 1))) return null;
  return { activity: null, tasks: 0, queued: 0, losesDraft: false, mayRun: true };
}
