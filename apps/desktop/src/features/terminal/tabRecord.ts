import type { ChatMode, ChatPane } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { type SaidProvider, saidProvider } from '@/features/claudeChat/provider';
import type { WorktreeBase, WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import type { Provider } from '@/ipc/types';
import { type TerminalTab, useTerminalStore } from './terminalStore';

/** What a chat tab's host keeps of the tab itself, to put it back as it was. */
export interface TabRecord {
  /** The tab's own id, which the chat's own records go by. */
  id: string;
  /** Its place among its account's tabs, from 0. */
  order: number;
  parent?: string;
  /** The account's tab on screen. */
  isActive?: true;
  title: string;
  /** Whose agent its conversation is with; none is Claude. */
  provider?: Provider;
  resume?: string;
  fork?: true;
  newSession?: string;
  /** What its conversation went by when this was written, until its agent names it. */
  standIn?: string;
  mode?: ChatMode;
  worktree?: WorktreeLaunch;
  /** Which of its views was on screen. */
  pane?: ChatPane;
  /** Closed: its host ends once its bridge lets go, and the tab never comes back. */
  isClosing?: true;
}

const MAX_TEXT = 1024;
const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const MODES: Record<ChatMode, true> = {
  default: true,
  acceptEdits: true,
  plan: true,
  auto: true,
  bypass: true,
  dontAsk: true,
};
const BASES: Record<WorktreeBase, true> = { fresh: true, head: true };
const PANES: Record<ChatPane, true> = { chat: true, terminal: true };

/** Where the tab stands among its account's tabs, and which view it shows. */
export interface TabPlace {
  order: number;
  isActive: boolean;
  pane: ChatPane | undefined;
}

export function tabRecordOf(tab: TerminalTab, place: TabPlace): TabRecord {
  return {
    id: tab.id,
    order: place.order,
    ...(tab.parent ? { parent: tab.parent } : {}),
    ...(place.isActive ? { isActive: true as const } : {}),
    title: tab.title,
    ...saidProvider(tab.provider),
    ...(tab.resume ? { resume: tab.resume } : {}),
    ...(tab.fork ? { fork: true as const } : {}),
    ...(tab.newSession ? { newSession: tab.newSession } : {}),
    ...(tab.standIn ? { standIn: tab.standIn } : {}),
    ...(tab.mode ? { mode: tab.mode } : {}),
    ...(tab.worktree ? { worktree: launchOf(tab.worktree) } : {}),
    ...(place.pane ? { pane: place.pane } : {}),
  };
}

/** In one order of keys always, so a record compares equal to the one read back. */
function launchOf({ name, base, setsBase, isExisting }: WorktreeLaunch): WorktreeLaunch {
  return { name, base, setsBase, isExisting };
}

/** The record of a tab as the window has it now; null for a tab that is gone. */
export function currentTabRecord(tabId: string): TabRecord | null {
  const state = useTerminalStore.getState();
  const tab = state.tabs[tabId];
  if (!tab) return null;
  return tabRecordOf(tab, {
    order: Math.max(0, (state.order[tab.slot] ?? []).indexOf(tabId)),
    isActive: state.active[tab.slot] === tabId,
    pane: useChatStore.getState().chats[tabId]?.pane,
  });
}

function text(value: unknown, max = MAX_TEXT): string | null {
  if (typeof value !== 'string' || value.length === 0 || value.length > max) return null;
  // biome-ignore lint/suspicious/noControlCharactersInRegex: a name with control characters is refused
  return /[\u0000-\u001f\u007f]/.test(value) ? null : value;
}

function session(value: unknown): string | null {
  return typeof value === 'string' && SESSION_ID.test(value) ? value : null;
}

function worktree(value: unknown): WorktreeLaunch | null {
  if (typeof value !== 'object' || value === null) return null;
  const raw = value as Record<string, unknown>;
  const name = raw.name === null ? null : text(raw.name, 200);
  if (name === null && raw.name !== null) return null;
  if (typeof raw.base !== 'string' || !Object.hasOwn(BASES, raw.base)) return null;
  if (typeof raw.setsBase !== 'boolean' || typeof raw.isExisting !== 'boolean') return null;
  return {
    name,
    base: raw.base as WorktreeBase,
    setsBase: raw.setsBase,
    isExisting: raw.isExisting,
  };
}

/**
 * Reads a tab back from its host's record, which went to disk and came back: anything that is
 * not what this app wrote is left out, and a record without an id or a place is refused.
 */
export function readTabRecord(value: unknown): TabRecord | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return null;
  const raw = value as Record<string, unknown>;
  const id = text(raw.id, 200);
  const order = raw.order;
  if (id === null || typeof order !== 'number' || !Number.isSafeInteger(order) || order < 0) {
    return null;
  }
  const parent = text(raw.parent, 200);
  const resume = session(raw.resume);
  const newSession = session(raw.newSession);
  const standIn = session(raw.standIn);
  const launch = worktree(raw.worktree);
  const mode = typeof raw.mode === 'string' && Object.hasOwn(MODES, raw.mode) ? raw.mode : null;
  const pane = typeof raw.pane === 'string' && Object.hasOwn(PANES, raw.pane) ? raw.pane : null;
  return {
    id,
    order,
    ...(parent && parent !== id ? { parent } : {}),
    ...(raw.isActive === true ? { isActive: true as const } : {}),
    title: text(raw.title) ?? '',
    ...saidProvider(raw.provider as SaidProvider),
    ...(resume ? { resume } : {}),
    ...(resume && raw.fork === true ? { fork: true as const } : {}),
    ...(newSession ? { newSession } : {}),
    ...(standIn ? { standIn } : {}),
    ...(mode ? { mode: mode as ChatMode } : {}),
    ...(launch ? { worktree: launch } : {}),
    ...(pane ? { pane: pane as ChatPane } : {}),
    ...(raw.isClosing === true ? { isClosing: true as const } : {}),
  };
}
