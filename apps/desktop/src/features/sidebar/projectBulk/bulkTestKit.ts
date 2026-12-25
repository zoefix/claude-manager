// Test helpers: rows of a project folder, as the list has them. Only tests import this.
import type { TabPhase, TerminalTab } from '@/features/terminal/terminalStore';
import type { IndexedConversation } from '@/ipc/types';
import type { ConversationNode, ShellNode } from '../sidebarTree';

const FOLDER = '/Users/me/Developer/app';

export const tabOf = (
  id: string,
  phase: TabPhase = 'ready',
  patch: Partial<TerminalTab> = {},
): TerminalTab => ({
  id,
  slot: 1,
  kind: 'claude',
  cwd: FOLDER,
  chat: true,
  title: 'app',
  phase,
  exitCode: null,
  endedByStop: false,
  error: null,
  ...patch,
});

export const conversation = (
  key: string,
  patch: Partial<ConversationNode> = {},
): ConversationNode => ({
  kind: 'conversation',
  key,
  session: key,
  tab: null,
  indexed: null,
  project: FOLDER,
  projectPath: FOLDER,
  isLinuxOnly: false,
  children: [],
  ...patch,
});

/** With whom it is, as the account's list says it of one with no tab. */
export const withCodex = { provider: 'codex' } as IndexedConversation;

/** What the background service says of one that runs with no tab here. */
export const RUNS = { isOpen: true } as IndexedConversation;

export const shell = (id: string): ShellNode => ({
  kind: 'shell',
  key: `tab:${id}`,
  tab: tabOf(id, 'ready', { kind: 'shell', chat: false }),
  project: FOLDER,
  projectPath: FOLDER,
  children: [],
});
