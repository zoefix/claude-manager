// A start its agent refused because it put the conversation away, or has it no more. What was said
// in it is there to read all the same (`useReadPast.ts`): the tab shows that, with what can be
// done about it, in place of a page that says only what went wrong. Nothing new begins in it.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError, ErrorCode, InstanceId } from '@/ipc/types';
import { isReadAnytime } from '../provider';
import { logChatTab } from '../sessionLog';
import { tabProvider } from '../tabProvider';
import { endLink } from '../viewer/daemonLink';
import { withView } from '../viewer/daemonState';
import { changeDaemonChat, daemonChatOf, feedViewer, withViewer } from '../viewer/daemonStore';
import { beginPast } from '../viewer/pastReader';
import { endViewer } from '../viewer/viewerOver';
import { endView } from '../viewer/viewState';

const REFUSALS: readonly ErrorCode[] = [
  'codex_conversation_archived',
  'codex_conversation_missing',
];

/** Has the tab show its conversation as one to read; false where that is not what `error` says. */
export function endAsPast(tabId: string, instance: InstanceId, { code }: ApiError): boolean {
  const { tabs, updateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  // A copy that could not be made has nothing of its own to show.
  if (!tab?.resume || tab.fork || !REFUSALS.includes(code)) return false;
  if (!isReadAnytime(tabProvider(tabId))) return false;
  logChatTab(tabId, "a chat tab's conversation is only there to read", { code });
  endLink(tabId);
  if (!daemonChatOf(tabId)) beginPast(tabId, { instance, session: tab.resume });
  feedViewer(tabId, { kind: 'refused', code });
  changeDaemonChat(tabId, (state) =>
    withView(withViewer(state, endViewer(state.viewer, Date.now(), true)), (view) =>
      endView(view, 'bridge_ended'),
    ),
  );
  updateTab(tabId, { phase: 'exited', isPast: true, error: null, held: undefined });
  return true;
}
