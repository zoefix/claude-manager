import { closeTab } from '@/features/terminal/tabActions';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Provider } from '@/ipc/types';
import { showChatPane } from '../chatActions';
import { ask } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { type TakeUpChoice, tabHolding } from '../history/historyActions';
import { parseSessionId } from '../history/historyProtocol';
import { canDo, saidProvider } from '../provider';
import { tabProvider } from '../tabProvider';
import { isUnusedTab } from '../unusedTab';
import type {
  RemoveResult,
  RepoInfo,
  WorktreeBase,
  WorktreeLaunch,
  WorktreeRow,
} from './worktreeModel';
import { nameProblem } from './worktreeName';
import { useWorktreePrefs } from './worktreePrefs';
import { REMOVAL_TIMEOUT_MS } from './worktreeRequests';
import {
  type EmptySegment,
  markBasePicked,
  type TabWorktrees,
  useWorktreeStore,
  worktreeUsers,
} from './worktreeStore';

const MAX_FIELD_CHARS = 256;
const NOT_REMOVED: RemoveResult = { ok: false, reason: 'failed', isBranchDeleted: false };
/**
 * A repository git could not read in time, as on a slow shared folder, is read again after these,
 * some five minutes in all, before it counts as unreadable.
 */
export const REPO_RETRY_MS: readonly number[] = [
  2000, 4000, 8000, 15_000, 30_000, 30_000, 30_000, 30_000, 30_000, 30_000, 30_000, 30_000,
];

/** The latest read of each tab's repository: an earlier one stops when a new one starts. */
const repoReads = new Map<string, number>();
let nextRead = 1;

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

function update(tabId: string, change: (worktrees: TabWorktrees) => TabWorktrees): void {
  useWorktreeStore.getState().update(tabId, change);
}

/** After an answer: the tab may have closed while the bridge was asked. */
function settle(tabId: string, change: (worktrees: TabWorktrees) => TabWorktrees): void {
  if (useWorktreeStore.getState().tabs[tabId]) update(tabId, change);
}

/** Newest activity first; those with none after them, by name. */
function inListOrder(rows: readonly WorktreeRow[]): WorktreeRow[] {
  return [...rows].sort(
    (a, b) =>
      (b.lastActiveAt ?? Number.NEGATIVE_INFINITY) - (a.lastActiveAt ?? Number.NEGATIVE_INFINITY) ||
      a.name.localeCompare(b.name),
  );
}

async function readRepo(tabId: string): Promise<void> {
  const read = nextRead++;
  repoReads.set(tabId, read);
  update(tabId, (worktrees) =>
    worktrees.repo ? worktrees : { ...worktrees, repoState: 'loading' },
  );
  try {
    await readRepoUntilKnown(tabId, read);
  } finally {
    if (repoReads.get(tabId) === read) repoReads.delete(tabId);
  }
}

async function readRepoUntilKnown(tabId: string, read: number): Promise<void> {
  const isCurrent = () =>
    repoReads.get(tabId) === read && useWorktreeStore.getState().tabs[tabId] !== undefined;
  for (const delay of [0, ...REPO_RETRY_MS]) {
    if (delay > 0) await sleep(delay);
    if (!isCurrent()) return;
    const answer = await ask(tabId, { type: 'repo_info' });
    if (!isCurrent()) return;
    // What was already known is still good to show; while nothing is, it stays loading.
    const known = useWorktreeStore.getState().tabs[tabId]?.repo ?? null;
    if (answer || known) {
      settle(tabId, (worktrees) => {
        if (!answer) return { ...worktrees, repoState: 'ready' };
        const { type: _type, requestId: _requestId, ...repo } = answer;
        return { ...worktrees, repo: repo satisfies RepoInfo, repoState: 'ready' };
      });
      return;
    }
  }
  settle(tabId, (worktrees) => ({ ...worktrees, repoState: 'failed' }));
}

/** Reads the folder's repository again, and its worktrees without counting what each holds. */
export function refreshRepo(tabId: string): void {
  void readRepo(tabId);
  refreshWorktrees(tabId);
}

async function readWorktrees(tabId: string, detail: boolean): Promise<void> {
  update(tabId, (worktrees) =>
    worktrees.listState === 'ready' ? worktrees : { ...worktrees, listState: 'loading' },
  );
  const answer = await ask(tabId, { type: 'list_worktrees', detail });
  settle(tabId, (worktrees) => {
    if (!answer) {
      return { ...worktrees, listState: worktrees.listState === 'ready' ? 'ready' : 'failed' };
    }
    // A list read without detail says nothing about what each worktree holds: the last count stays.
    const counted = new Map(worktrees.rows.map((row) => [row.path, row]));
    const rows = answer.worktrees.map((row) => {
      const known = detail ? undefined : counted.get(row.path);
      return known ? { ...row, changes: known.changes, ahead: known.ahead } : row;
    });
    return {
      ...worktrees,
      rows: inListOrder(rows),
      listState: 'ready',
      isListPartial: answer.isPartial,
      hasDetail: worktrees.hasDetail || detail,
    };
  });
}

/** Reads the repository's worktrees; with `detail`, also what each one holds. */
export function refreshWorktrees(tabId: string, detail = false): void {
  void readWorktrees(tabId, detail);
}

/** Turns the switch for this tab, and remembers it for the tab's folder. */
export function setWorktreeSwitch(tabId: string, isOn: boolean): void {
  update(tabId, (worktrees) => ({ ...worktrees, isOn, launchError: null }));
  const folder = useTerminalStore.getState().tabs[tabId]?.cwd;
  if (folder !== undefined) useWorktreePrefs.getState().rememberSwitch(folder, isOn);
}

export function setWorktreeName(tabId: string, name: string): void {
  update(tabId, (worktrees) => ({ ...worktrees, name: name.slice(0, MAX_FIELD_CHARS) }));
}

export function setWorktreeBase(tabId: string, base: WorktreeBase): void {
  markBasePicked(tabId);
  update(tabId, (worktrees) => ({ ...worktrees, base }));
}

export function setEmptySegment(tabId: string, segment: EmptySegment): void {
  update(tabId, (worktrees) => ({ ...worktrees, segment }));
}

/** The name field should take focus and show what is wrong with the name. */
export function focusWorktreeName(tabId: string): void {
  update(tabId, (worktrees) => ({ ...worktrees, nameFocus: worktrees.nameFocus + 1 }));
}

export function dismissLaunchError(tabId: string): void {
  update(tabId, (worktrees) => ({ ...worktrees, launchError: null }));
}

/** Either answer to the ignore reminder settles it for the repository, in every tab. */
function rememberAsked(tabId: string): void {
  const root = useWorktreeStore.getState().tabs[tabId]?.repo?.root;
  if (!root) return;
  useWorktreePrefs.getState().rememberAsked(root);
  useWorktreeStore.getState().refreshIgnore();
}

/** Has the bridge add `.claude/worktrees/` to the repository's own exclude file. */
export async function addToIgnore(tabId: string): Promise<boolean> {
  rememberAsked(tabId);
  const answer = await ask(tabId, { type: 'worktree_ignore' });
  if (useWorktreeStore.getState().tabs[tabId]) void readRepo(tabId);
  return answer?.ok === true;
}

export function skipIgnore(tabId: string): void {
  rememberAsked(tabId);
}

/**
 * Takes up the worktree's latest conversation, with whomever it was: in the tab that has it, else
 * in a new tab of this folder, where taking it up returns the session to its worktree by itself. A
 * fork starts a new conversation from its past instead.
 */
export function resumeWorktree(
  tabId: string,
  row: WorktreeRow,
  { fork = false, takesOver = false }: TakeUpChoice = {},
): void {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  const session = parseSessionId(row.session);
  if (!tab || session === null) return;
  const holder = fork ? null : tabHolding(tabId, session);
  if (holder) {
    terminal.activateTab(tab.slot, holder);
    return;
  }
  const replaces = isUnusedTab(tabId);
  terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    resume: session,
    ...saidProvider(row.provider),
    ...(fork ? { fork: true } : {}),
    ...(takesOver ? { takesOver: true } : {}),
  });
  if (replaces) closeTab(tabId);
}

/** Starts a new conversation in a worktree that is already there. */
export function openWorktreeChat(tabId: string, row: WorktreeRow): void {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab || row.name === '' || nameProblem(row.name) !== null) return;
  const worktree: WorktreeLaunch = {
    name: row.name,
    base: 'fresh',
    setsBase: false,
    isExisting: true,
  };
  const replaces = isUnusedTab(tabId);
  terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    worktree,
    ...saidProvider(tabProvider(tabId)),
  });
  if (replaces) closeTab(tabId);
}

/**
 * Removes a worktree nobody is in, and its `worktree-<name>` branch. Without `force` the bridge
 * refuses one that holds work. The list is read again whatever the outcome.
 */
export async function removeWorktree(
  tabId: string,
  row: WorktreeRow,
  force: boolean,
): Promise<RemoveResult> {
  if (worktreeUsers().has(row.path)) return { ...NOT_REMOVED, reason: 'busy' };
  update(tabId, (worktrees) => ({ ...worktrees, removing: [...worktrees.removing, row.path] }));
  const answer = await ask(
    tabId,
    { type: 'worktree_remove', path: row.path, force, wait: false },
    REMOVAL_TIMEOUT_MS,
  );
  settle(tabId, (worktrees) => ({
    ...worktrees,
    removing: worktrees.removing.filter((path) => path !== row.path),
  }));
  if (useWorktreeStore.getState().tabs[tabId]) refreshWorktrees(tabId, true);
  return answer
    ? { ok: answer.ok, reason: answer.reason, isBranchDeleted: answer.isBranchDeleted }
    : NOT_REMOVED;
}

/** Reads again what the session's worktree holds, for the chip's popover. */
export async function refreshSessionWorktree(tabId: string): Promise<void> {
  const path = useChatStore.getState().chats[tabId]?.worktree?.path;
  if (path === undefined) return;
  const answer = await ask(tabId, { type: 'worktree_status', path, detail: true });
  const { chats, setWorktree } = useChatStore.getState();
  const current = chats[tabId]?.worktree;
  // The session may have moved on while the bridge looked.
  if (!current || current.path !== path) return;
  setWorktree(
    tabId,
    answer?.worktree?.path === path
      ? answer.worktree
      : { ...current, changes: null, insertions: null, deletions: null, ahead: null },
  );
}

/** Opens a chat tab whose first message starts a worktree: the switch is on for it alone. */
export function openWorktreeTab(slot: number, cwd: string, provider?: Provider): string {
  const origin = document.activeElement;
  const id = useTerminalStore
    .getState()
    .openTab(slot, 'claude', cwd, { chat: true, ...saidProvider(provider) });
  useWorktreeStore.getState().begin(id, cwd, { isOn: true });
  requestTerminalFocus(id, origin);
  return id;
}

/**
 * Shows the folder's worktrees: in the account's active tab when it is unused, else in a new one,
 * with `provider`.
 */
export function showWorktreeList(slot: number, cwd: string, provider?: Provider): void {
  const terminal = useTerminalStore.getState();
  const active = terminal.tabs[terminal.active[slot] ?? ''];
  const isLive = active !== undefined && active.phase !== 'exited' && active.phase !== 'failed';
  // A tab whose session has not started yet is as unused as one can be.
  const isFree =
    isLive &&
    canDo(tabProvider(active.id), 'worktree') &&
    (useChatStore.getState().chats[active.id] === undefined || isUnusedTab(active.id));
  if (isFree && active.kind === 'claude' && active.chat && active.cwd === cwd) {
    setEmptySegment(active.id, 'worktrees');
    showChatPane(active.id, 'chat');
    return;
  }
  const origin = document.activeElement;
  const id = terminal.openTab(slot, 'claude', cwd, { chat: true, ...saidProvider(provider) });
  useWorktreeStore.getState().begin(id, cwd, { segment: 'worktrees' });
  requestTerminalFocus(id, origin);
}
