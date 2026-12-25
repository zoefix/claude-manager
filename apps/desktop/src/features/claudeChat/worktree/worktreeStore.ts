import { useMemo } from 'react';
import { create } from 'zustand';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import type { RepoInfo, WorktreeBase, WorktreeRow } from './worktreeModel';
import { isSwitchRemembered, wasAskedToIgnore } from './worktreePrefs';

export type EmptySegment = 'recent' | 'worktrees';

export interface TabWorktrees {
  repo: RepoInfo | null;
  repoState: 'idle' | 'loading' | 'ready' | 'failed';
  rows: readonly WorktreeRow[];
  listState: 'idle' | 'loading' | 'ready' | 'failed';
  isListPartial: boolean;
  /** A list answer with `detail` has come. */
  hasDetail: boolean;
  isOn: boolean;
  name: string;
  base: WorktreeBase;
  segment: EmptySegment;
  /** Grows when the name field should take focus and show its error. */
  nameFocus: number;
  /** Why a launch failed: the last lines of its terminal, or what the daemon said of it. */
  launchError: { reason: string } | { error: ApiError } | null;
  /** The ignore reminder applies now; the store works it out on every `update`. */
  needsIgnore: boolean;
  /** Paths being removed. */
  removing: readonly string[];
}

export const NO_WORKTREES: TabWorktrees = {
  repo: null,
  repoState: 'idle',
  rows: [],
  listState: 'idle',
  isListPartial: false,
  hasDetail: false,
  isOn: false,
  name: '',
  base: 'fresh',
  segment: 'recent',
  nameFocus: 0,
  launchError: null,
  needsIgnore: false,
  removing: [],
};

function needsIgnore(tab: TabWorktrees): boolean {
  const { repo } = tab;
  return (
    tab.isOn &&
    repo?.state === 'ready' &&
    repo.isIgnored === false &&
    repo.root !== null &&
    !wasAskedToIgnore(repo.root)
  );
}

function derived(tab: TabWorktrees): TabWorktrees {
  const needs = needsIgnore(tab);
  return tab.needsIgnore === needs ? tab : { ...tab, needsIgnore: needs };
}

/** A tab's state before anything is known: the switch as remembered for its folder. */
function initial(
  tabId: string,
  folder = useTerminalStore.getState().tabs[tabId]?.cwd,
): TabWorktrees {
  return folder !== undefined && isSwitchRemembered(folder)
    ? { ...NO_WORKTREES, isOn: true }
    : NO_WORKTREES;
}

interface WorktreeStore {
  tabs: Record<string, TabWorktrees>;
  /** Starts a tab's state, with the switch as remembered for its folder; keeps one that exists. */
  begin(tabId: string, folder: string, start?: Partial<TabWorktrees>): void;
  update(tabId: string, change: (worktrees: TabWorktrees) => TabWorktrees): void;
  /** After an answer to the ignore reminder: it is asked once for a repository, in every tab. */
  refreshIgnore(): void;
  remove(tabId: string): void;
}

/** Per-tab worktree state. Like the tabs themselves it belongs to this window and is not saved. */
export const useWorktreeStore = create<WorktreeStore>()((set) => ({
  tabs: {},
  begin(tabId, folder, start) {
    set((state) =>
      state.tabs[tabId] && !start
        ? state
        : {
            tabs: {
              ...state.tabs,
              [tabId]: derived({ ...(state.tabs[tabId] ?? initial(tabId, folder)), ...start }),
            },
          },
    );
  },
  update(tabId, change) {
    set((state) => ({
      tabs: { ...state.tabs, [tabId]: derived(change(state.tabs[tabId] ?? initial(tabId))) },
    }));
  },
  refreshIgnore() {
    set((state) => ({
      tabs: Object.fromEntries(Object.entries(state.tabs).map(([id, tab]) => [id, derived(tab)])),
    }));
  },
  remove(tabId) {
    set((state) => {
      const { [tabId]: _removed, ...tabs } = state.tabs;
      return { tabs };
    });
  },
}));

export function useTabWorktrees(tabId: string): TabWorktrees {
  return useWorktreeStore((state) => state.tabs[tabId] ?? NO_WORKTREES);
}

/** A tab that takes another's place starts with what the person had set up there. */
export function carryWorktreeStart(from: string, to: string, folder: string): void {
  const start = useWorktreeStore.getState().tabs[from];
  if (!start) return;
  const { isOn, name, base } = start;
  useWorktreeStore.getState().begin(to, folder, { isOn, name, base });
  if (pickedBases.has(from)) pickedBases.add(to);
}

/** Tabs whose base the person picked: the session's own setting no longer moves it. */
const pickedBases = new Set<string>();

export function markBasePicked(tabId: string): void {
  pickedBases.add(tabId);
}

export function hasPickedBase(tabId: string): boolean {
  return pickedBases.has(tabId);
}

export function forgetBasePick(tabId: string): void {
  pickedBases.delete(tabId);
}

export interface TabWorktree {
  name: string;
  branch: string | null;
  path: string | null;
}

/** What the tab and the chip show: the session's worktree, else the name the tab was launched with. */
export function useTabWorktree(tabId: string): TabWorktree | null {
  const worktree = useChatStore((state) => state.chats[tabId]?.worktree ?? null);
  // Once the session has said where it is, the name it was launched with has had its day.
  const launched = useTerminalStore((state) => state.tabs[tabId]?.worktree?.name ?? null);
  const isReported = useChatStore((state) => state.chats[tabId]?.hasAnnouncedWorktree === true);
  return useMemo(() => {
    if (worktree) return { name: worktree.name, branch: worktree.branch, path: worktree.path };
    return launched && !isReported ? { name: launched, branch: null, path: null } : null;
  }, [worktree, launched, isReported]);
}

/** Worktree path → a live tab (any account) whose session is in it. */
export function worktreeUsers(): Map<string, string> {
  const { tabs } = useTerminalStore.getState();
  const users = new Map<string, string>();
  for (const [tabId, chat] of Object.entries(useChatStore.getState().chats)) {
    const phase = tabs[tabId]?.phase;
    if (!chat.worktree || phase === undefined || phase === 'exited' || phase === 'failed') continue;
    if (!users.has(chat.worktree.path)) users.set(chat.worktree.path, tabId);
  }
  return users;
}

function usersKey(): string {
  return [...worktreeUsers()].map((pair) => pair.join('\n')).join('\n');
}

/** Worktree path → a live tab (any account) whose session is in it. */
export function useWorktreeUsers(): ReadonlyMap<string, string> {
  // Both stores change far more often than who is where: only a change of the pairs redraws.
  const fromChats = useChatStore(usersKey);
  const fromTabs = useTerminalStore(usersKey);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the keys say when the pairs changed.
  return useMemo(() => worktreeUsers(), [fromChats, fromTabs]);
}
