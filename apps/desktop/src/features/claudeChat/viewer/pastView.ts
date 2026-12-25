// What a tab shows of a conversation that runs nowhere, with an agent whose past can be read at
// any time (`provider.ts`): its viewer, and the link that what was said is read through. One that
// ended in this window has both already; one opened only to be read, or put back after the app was
// away, is given them as its tab comes on screen.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { chatCalls } from '@/ipc/chat';
import type { DaemonClient } from '@/ipc/client';
import type { ChatRef } from '@/ipc/types';
import { folderOf, noteFolder } from '../chatTabs';
import { hasSaid } from './chatViewer';
import { linkOf, putLink, readerOf } from './daemonLink';
import { daemonChatOf } from './daemonStore';
import { openPast } from './daemonWatch';
import { beginPast } from './pastReader';

/**
 * Shows what was said in `chat`, unless the tab runs it, holds it, or says what keeps it away. One
 * opened for that says at once that it is on its way; any other tells how it ended until it comes.
 */
export function showPast(tabId: string, client: DaemonClient, chat: ChatRef, cwd: string): void {
  if (linkOf(tabId)) return;
  if (!folderOf(tabId)) noteFolder(tabId, chat.instance, cwd);
  const isOpenedToRead = useTerminalStore.getState().tabs[tabId]?.isPast === true;
  if (isOpenedToRead && !daemonChatOf(tabId)) beginPast(tabId, chat);
  const viewer = daemonChatOf(tabId)?.viewer;
  if (!readerOf(tabId)) {
    putLink({
      tabId,
      calls: chatCalls(client),
      client,
      instance: chat.instance,
      host: '',
      capabilities: [],
      chat: viewer?.chat ?? chat,
      isReader: true,
    });
  }
  if (!viewer || (viewer.pastProblem === null && !hasSaid(viewer.entries))) openPast(tabId);
}
