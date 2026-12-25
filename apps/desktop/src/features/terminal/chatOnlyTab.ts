// A chat tab whose conversation has no terminal (`claudeChat/provider.ts`): it is ready once the
// daemon's link with its agent runs, and over once its host is. A link that fails while the host
// lives is being made again (`ChatHost.recovery`), so the tab stays ready through that.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { hasTerminal } from '@/features/claudeChat/provider';
import { logChatTab } from '@/features/claudeChat/sessionLog';
import { hasConversation } from '@/features/claudeChat/stopped/endedChat';
import { endAsPast } from '@/features/claudeChat/stopped/refusedPast';
import { forgetCloseAsk } from '@/features/claudeChat/worktree/worktreeClose';
import { worktreeLaunchEnded } from '@/features/claudeChat/worktree/worktreeLaunch';
import type { ChatHost, ChatHostEndedBy } from '@/ipc/types';
import { chatHostOf, onHeldHostChange, watchChatHost } from './chatHosts';
import { failureOf } from './hostFailure';
import { type HeldState, useTerminalStore } from './terminalStore';

const followed = new Map<string, () => void>();

const isLiveWithoutTerminal = (host: ChatHost) =>
  host.state.kind === 'live' && !hasTerminal(host.provider);

/** Whether a tab in `host` can be used already: no terminal is to come. */
export function isUpWithoutTerminal(host: ChatHost): boolean {
  return isLiveWithoutTerminal(host) && host.bridge?.state.kind === 'running';
}

/** Whether a tab in `host` is over: no terminal's end is to say so. */
export function isOverWithoutTerminal(host: ChatHost): boolean {
  return host.state.kind === 'ended' && !hasTerminal(host.provider);
}

/** Whether `hostId` is still on its way, however long that takes: its agent is installed first. */
export function isComingWithoutTerminal(tabId: string, hostId: string): boolean {
  const host = chatHostOf(tabId);
  return host?.id === hostId && isLiveWithoutTerminal(host);
}

/** What the tab says of an end that no program's exit tells it. */
function heldEndOf(endedBy: ChatHostEndedBy | null): HeldState | undefined {
  return endedBy === 'idle' || endedBy === 'daemon_restarted'
    ? { kind: 'ended', reason: endedBy }
    : undefined;
}

/**
 * The tab is over with its host, which is gone altogether when that says nothing (`null`). Of a
 * conversation that was refused it says why: in place of the chat, unless that had opened
 * (`hasOpened`) and something was said in it. One that its agent put away, or has no more, is left
 * to read, however late the agent says so: its link runs before it is asked for the conversation.
 */
export function endWithoutTerminal(tabId: string, host: ChatHost | null, hasOpened = true): void {
  const endedBy = host?.state.kind === 'ended' ? host.state.endedBy : null;
  const failure = failureOf(host);
  // Once open, a link that fails says nothing new where its account stopped, or where it broke too
  // often, which is told by itself (`hostRecovery.ts`).
  const isRefused = !hasOpened || (endedBy === 'exited' && !host?.recovery);
  const error = isRefused ? failure : null;
  const isRead = hasOpened && hasConversation(useChatStore.getState().chats[tabId]);
  logChatTab(tabId, 'a chat tab without a terminal ended', {
    endedBy: endedBy ?? 'removed',
    ...(error ? { code: error.code } : {}),
  });
  if (!host || !failure || !endAsPast(tabId, host.instance, failure)) {
    useTerminalStore.getState().updateTab(tabId, {
      phase: error && !isRead ? 'failed' : 'exited',
      error,
      endedByStop: endedBy === 'instance_stopping',
      held: heldEndOf(endedBy),
    });
  }
  // A question about closing the tab was about the conversation that just ended.
  forgetCloseAsk(tabId);
  worktreeLaunchEnded(tabId);
}

/** The tab is ready, with its chat alone to show, until its host ends. */
export function openWithoutTerminal(tabId: string, hostId: string): void {
  followed.get(tabId)?.();
  useTerminalStore.getState().updateTab(tabId, {
    phase: 'ready',
    held: undefined,
    error: null,
    exitCode: null,
    endedByStop: false,
  });
  const stops: (() => void)[] = [];
  const stop = () => {
    for (const undo of stops) undo();
    if (followed.get(tabId) === stop) followed.delete(tabId);
  };
  const hear = (host: ChatHost | null) => {
    if (host?.state.kind === 'live') return;
    stop();
    endWithoutTerminal(tabId, host);
  };
  followed.set(tabId, stop);
  stops.push(
    watchChatHost(hostId, hear),
    // Read in a list, as after the connection dropped, a host is only handed to its tab.
    onHeldHostChange((id, host) => {
      if (id !== tabId) return;
      if (host.id === hostId) hear(host);
      else stop();
    }),
    useTerminalStore.subscribe((state) => {
      if (!state.tabs[tabId]) stop();
    }),
  );
}
