// Switching a tab's permission mode. The daemon walks the CLI's Shift+Tab cycle itself and reads
// the footer back; full access is the CLI's own bypass, which only a launch turns on, so going
// into or out of it starts the conversation's `claude` again (`stage2.md`, 換 `claude`).
import { type ChatMode, type ChatState, isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import { folderOf } from './chatTabs';
import { type RememberedMode, rememberFolderPrefs } from './prefs/folderPrefs';
import { followTabModes } from './tabMode';
import { tabProvider } from './tabProvider';
import * as daemon from './viewer/daemonChat';
import { nextModeOf } from './viewer/daemonControls';

/** `switching`: a relaunch is on its way. `asking`: Claude waits for an answer. */
export type SwitchResult = 'done' | 'failed' | 'busy' | 'switching' | 'asking';

const REMEMBERED: readonly ChatMode[] = ['default', 'acceptEdits', 'auto'];

// For every tab, on screen or not, wherever its mode changes.
followTabModes();

/** The folder's new conversations start in this mode, unless it is plan mode or full access. */
function rememberMode(tabId: string, mode: ChatMode): void {
  const folder = folderOf(tabId);
  if (folder && REMEMBERED.includes(mode)) {
    const patch = { mode: mode as RememberedMode };
    rememberFolderPrefs(folder.instance, folder.cwd, patch, tabProvider(tabId));
  }
}

/**
 * Switches this tab's permission mode. Into or out of full access the conversation goes on in a
 * new `claude`, which waits for a running turn to end; what is in the box stays there.
 */
export function switchMode(tabId: string, target: ChatMode): Promise<SwitchResult> {
  return daemon.switchMode(tabId, target);
}

/** Switches to a mode the person picked by its name: once the tab is in it, the folder keeps it. */
export async function pickMode(tabId: string, target: ChatMode): Promise<SwitchResult> {
  const result = await switchMode(tabId, target);
  // One that a later switch took over is `done` too, wherever the tab went.
  const isIn = nextModeOf(tabId) === target;
  if (result === 'done' && isIn) rememberMode(tabId, target);
  return result;
}

/** The person's latest message in the conversation; what sub-sessions report is not theirs. */
function latestMessage(chat: ChatState | undefined): string | null {
  return chat?.items.findLast((item) => item.kind === 'user' && !item.isReport)?.id ?? null;
}

/** What stops waiting for a message in the mode Shift+Tab last reached, by tab. */
const waits = new Map<string, () => void>();

/**
 * Shift+Tab reached `mode`, maybe only on its way to another. The folder keeps it once a message
 * went out in it; left before that, for plan mode or any other, it was never a choice.
 */
export function keepOnceUsed(tabId: string, mode: ChatMode): void {
  waits.get(tabId)?.();
  const before = latestMessage(useChatStore.getState().chats[tabId]);
  const unsubscribe = useChatStore.subscribe(({ chats }) => {
    const chat = chats[tabId];
    const isIn = nextModeOf(tabId) === mode;
    // The past of a conversation taken up brings messages too, but no turn with them.
    if (isIn && !(isBusy(chat) && latestMessage(chat) !== before)) return;
    stop();
    if (isIn) rememberMode(tabId, mode);
  });
  const stop = () => {
    unsubscribe();
    waits.delete(tabId);
  };
  waits.set(tabId, stop);
}
