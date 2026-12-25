import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import type { ChatMode } from '@/features/claudeChat/chatModel';
import { namesConversations, saidProvider } from '@/features/claudeChat/provider';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { nameProblem } from '@/features/claudeChat/worktree/worktreeName';
import type { ApiError, ChatHostEndedBy, ClaudeEngine, Provider, SessionKind } from '@/ipc/types';
import { baseName, isWithin } from '@/lib/paths';
import { descendantsOf, isAncestor } from './conversationTree';

/** Where a tab's session is in its life. */
export type TabPhase = 'connecting' | 'starting' | 'ready' | 'exited' | 'failed';

/** Why a chat tab the background service held has no program for this window any more. */
export type HeldEnd = ChatHostEndedBy | 'otherVersion';

/**
 * A chat tab the background service holds, as this window finds it again: `attaching` while its
 * terminal attaches and replays what it missed, `ended` when its programs ended while the app was
 * away (or another version of the app started them), `takenOver` once another window watches it,
 * `relaunching` while its conversation goes on in a new `claude` (full access on or off, a
 * rebuild) and the terminal waits to show that one.
 */
export type HeldState =
  | { kind: 'attaching' }
  | { kind: 'ended'; reason: HeldEnd }
  | { kind: 'takenOver' }
  | { kind: 'relaunching' };

/** A conversation that goes on in a terminal too, in its agent's own program, beside its chat. */
export interface ContinuedConversation {
  provider: Provider;
  session: string;
  /** Where it works, as this computer names it: the folder its chat was opened in, or a worktree. */
  folder: string;
}

export interface TerminalTab {
  id: string;
  /** The account's slot; tabs belong to one account. */
  slot: number;
  kind: SessionKind;
  /** Absolute Mac path; the session runs at the same path in Linux. */
  cwd: string;
  /** A Claude tab that offers the chat view over its terminal. */
  chat: boolean;
  /** Whose agent its conversation is with; none is Claude (`claudeChat/provider.ts`). */
  provider?: Provider;
  /**
   * The saved session this tab takes up again, in place of starting a new one: the one it was
   * opened with, then its own once something was said in it, so starting it again goes on there.
   */
  resume?: string;
  /** Starts a new conversation from `resume`'s past instead of writing on in it. */
  fork?: boolean;
  /** The person chose to go on in `resume` though it is open elsewhere: its first start says so. */
  takesOver?: true;
  /**
   * The session id a new conversation in this tab is started under (`--session-id`), so the tab
   * knows its conversation before the CLI has written a word of it, and takes it up by that id.
   */
  newSession?: string;
  /**
   * What the daemon calls its conversation until its agent names it (`claudeChat/provider.ts`):
   * never one to take up, and gone once it goes by a name of its own.
   */
  standIn?: string;
  /** The permission mode its `claude` starts in; none leaves the CLI's own. */
  mode?: ChatMode;
  /** The sign-in its conversation works with; none follows the account (docs/engines.md). */
  engine?: ClaudeEngine;
  /** Its `claude` starts in a git worktree of the folder's repository. */
  worktree?: WorktreeLaunch;
  /** The conversation this one was started from, as a sub-session; the list nests it there. */
  parent?: string;
  /** A shell's tab that runs an agent's own program instead (`besideChat.ts`). */
  continues?: ContinuedConversation;
  /** Opened without being shown: its session starts out of sight until the person opens it. */
  isBackground?: true;
  /** Folder name shown on the tab. */
  title: string;
  phase: TabPhase;
  /** Exit code, or 128 plus the signal number when a signal ended the program. */
  exitCode: number | null;
  /** The session ended because its account stopped, not because the program exited. */
  endedByStop: boolean;
  error: ApiError | null;
  held?: HeldState;
  /** Opened to read what was said in `resume`: it is over without anything having run here. */
  isPast?: true;
}

interface TerminalState {
  tabs: Record<string, TerminalTab>;
  /** Tab ids per account slot, in display order. */
  order: Record<number, string[]>;
  active: Record<number, string | null>;
  /** Most recent first; kept across launches. */
  recentFolders: string[];
  openTab(
    slot: number,
    kind: SessionKind,
    cwd: string,
    options?: {
      chat?: boolean;
      provider?: Provider;
      resume?: string;
      fork?: boolean;
      takesOver?: boolean;
      /** The id a new conversation starts under; one is made up when none is given. */
      newSession?: string;
      mode?: ChatMode;
      engine?: ClaudeEngine;
      after?: string;
      worktree?: WorktreeLaunch;
      /** Nests the tab under this one, after the sub-sessions it already has. */
      parent?: string;
      continues?: ContinuedConversation;
      /** Leaves the tab on screen as it is: the new one starts out of sight. */
      isBackground?: boolean;
      /** Only shows what was said in `resume`; nothing starts until the person goes on in it. */
      isPast?: boolean;
    },
  ): string;
  /** Closes a tab. Its sub-sessions stay, a level up: under its own parent, or at the top. */
  closeTab(id: string): void;
  /**
   * Nests a tab under another conversation of its account, moving it (and what is under it)
   * after that one's sub-sessions; null takes it to the top level. A link that would make a
   * loop, or cross accounts, is refused.
   */
  setParent(id: string, parent: string | null): void;
  /** Puts the account's tabs in `ids`' order; refused unless it names exactly its tabs. */
  arrange(slot: number, ids: readonly string[]): void;
  activateTab(slot: number, id: string): void;
  /** Moves to the tab `offset` places away, wrapping around. */
  cycleTab(slot: number, offset: number): void;
  updateTab(
    id: string,
    patch: Partial<
      Pick<
        TerminalTab,
        | 'phase'
        | 'exitCode'
        | 'endedByStop'
        | 'error'
        | 'held'
        | 'engine'
        | 'mode'
        | 'provider'
        | 'standIn'
        | 'isPast'
      >
    >,
  ): void;
  /**
   * Puts back tabs the background service held, under their own ids and in their own order,
   * ahead of the account's other tabs. `active` comes on screen unless a tab already is.
   */
  restoreTabs(slot: number, tabs: readonly TerminalTab[], active: string | null): void;
  /**
   * The session the tab's conversation is saved in now: starting the tab again takes it up, and
   * goes on writing in it rather than forking it again. A fork never holds the session it was
   * made from: taking that up would write into the original.
   */
  holdSession(id: string, session: string): void;
  /**
   * Fills in the name the CLI picked for a tab's worktree, once the session says which it is,
   * so that opening the tab again opens the same worktree.
   */
  nameWorktree(id: string, name: string): void;
  rememberFolder(path: string): void;
  /** Drops every tab, as when the window closes or the account is deleted. */
  closeAll(slot?: number): void;
}

const MAX_RECENT_FOLDERS = 8;
const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
let nextId = 1;

/**
 * The id a chat tab's new conversation starts under; none for a tab that takes one up, nor where
 * the agent picks the id itself.
 */
function newSessionFor(
  kind: SessionKind,
  options:
    | { chat?: boolean; provider?: Provider; resume?: string; newSession?: string }
    | undefined,
): string | undefined {
  if (kind !== 'claude' || options?.chat !== true || options.resume) return undefined;
  if (namesConversations(options.provider)) return undefined;
  const given = options.newSession;
  return given !== undefined && SESSION_ID.test(given) ? given : crypto.randomUUID();
}

/** A new tab goes last, or right after the tab it came from. */
function placed(ids: readonly string[], id: string, after?: string): string[] {
  const at = after ? ids.indexOf(after) : -1;
  return at < 0 ? [...ids, id] : [...ids.slice(0, at + 1), id, ...ids.slice(at + 1)];
}

/** The last tab of `id`'s subtree in the list's order: `id` itself when it has none. */
function subtreeEnd(tabs: Record<string, TerminalTab>, ids: readonly string[], id: string): string {
  const list = ids.flatMap((other) => tabs[other] ?? []);
  return descendantsOf(list, id).at(-1)?.id ?? id;
}

function withoutBackground(tab: TerminalTab): TerminalTab {
  const { isBackground: _shown, ...rest } = tab;
  return rest;
}

/**
 * Terminal tabs in this window. The window saves none of them: a chat tab is kept by the
 * background service, which holds its programs and its host's record (`hostRecord.ts`), and is
 * put back from there when the app comes back (`hostRestore.ts`); other tabs end with the window.
 * Only recent folders persist here.
 */
export const useTerminalStore = create<TerminalState>()(
  persist(
    (set, get) => ({
      tabs: {},
      order: {},
      active: {},
      recentFolders: [],
      openTab(slot, kind, cwd, options) {
        const id = `tab-${Date.now().toString(36)}-${nextId++}`;
        const newSession = newSessionFor(kind, options);
        const isPast = Boolean(options?.resume && options.isPast);
        const tab: TerminalTab = {
          id,
          slot,
          kind,
          cwd,
          chat: options?.chat === true,
          ...saidProvider(options?.provider),
          ...(options?.resume ? { resume: options.resume } : {}),
          ...(options?.resume && options.fork ? { fork: true } : {}),
          ...(options?.resume && options.takesOver ? { takesOver: true as const } : {}),
          ...(newSession ? { newSession } : {}),
          ...(options?.mode ? { mode: options.mode } : {}),
          ...(options?.engine ? { engine: options.engine } : {}),
          ...(options?.worktree ? { worktree: options.worktree } : {}),
          ...(options?.continues ? { continues: options.continues } : {}),
          title: baseName(cwd),
          phase: isPast ? 'exited' : 'connecting',
          exitCode: null,
          endedByStop: false,
          error: null,
          ...(isPast ? { isPast: true as const } : {}),
        };
        set((state) => {
          const ids = state.order[slot] ?? [];
          const parent = options?.parent;
          const isNested = parent !== undefined && state.tabs[parent]?.slot === slot;
          const after = isNested ? subtreeEnd(state.tabs, ids, parent) : options?.after;
          // With nothing on screen there is nothing to stay on: it shows.
          const isHidden = options?.isBackground === true && Boolean(state.active[slot]);
          const opened: TerminalTab = {
            ...tab,
            ...(isNested ? { parent } : {}),
            ...(isHidden ? { isBackground: true as const } : {}),
          };
          return {
            tabs: { ...state.tabs, [id]: opened },
            order: { ...state.order, [slot]: placed(ids, id, after) },
            active: isHidden ? state.active : { ...state.active, [slot]: id },
          };
        });
        get().rememberFolder(cwd);
        return id;
      },
      closeTab(id) {
        set((state) => {
          const tab = state.tabs[id];
          if (!tab) return state;
          const ids = state.order[tab.slot] ?? [];
          const index = ids.indexOf(id);
          const remaining = ids.filter((other) => other !== id);
          const { [id]: _closed, ...others } = state.tabs;
          // What was started from it stays, one level up.
          const tabs = Object.fromEntries(
            Object.entries(others).map(([key, other]) => {
              if (other.parent !== id) return [key, other];
              const { parent: _gone, ...rest } = other;
              return [key, tab.parent ? { ...rest, parent: tab.parent } : rest];
            }),
          );
          const wasActive = state.active[tab.slot] === id;
          const nextActive = wasActive
            ? (remaining[Math.min(index, remaining.length - 1)] ?? null)
            : (state.active[tab.slot] ?? null);
          return {
            tabs,
            order: { ...state.order, [tab.slot]: remaining },
            active: { ...state.active, [tab.slot]: nextActive },
          };
        });
      },
      setParent(id, parent) {
        set((state) => {
          const tab = state.tabs[id];
          if (!tab || (tab.parent ?? null) === parent) return state;
          const ids = state.order[tab.slot] ?? [];
          if (parent === null) {
            const { parent: _gone, ...rest } = tab;
            return { tabs: { ...state.tabs, [id]: rest } };
          }
          const target = state.tabs[parent];
          const byId = new Map(
            ids.flatMap((other) => state.tabs[other] ?? []).map((t) => [t.id, t]),
          );
          if (target?.slot !== tab.slot || isAncestor(id, parent, byId)) return state;
          // The tab and its subtree move together, after the new parent's own.
          const moving = [id, ...descendantsOf([...byId.values()], id).map((other) => other.id)];
          const staying = ids.filter((other) => !moving.includes(other));
          const end = subtreeEnd(state.tabs, staying, parent);
          const at = staying.indexOf(end) + 1;
          return {
            tabs: { ...state.tabs, [id]: { ...tab, parent } },
            order: {
              ...state.order,
              [tab.slot]: [...staying.slice(0, at), ...moving, ...staying.slice(at)],
            },
          };
        });
      },
      arrange(slot, ids) {
        set((state) => {
          const current = state.order[slot] ?? [];
          const isSameSet =
            ids.length === current.length &&
            new Set(ids).size === ids.length &&
            ids.every((id) => current.includes(id));
          const isSame = isSameSet && ids.every((id, index) => current[index] === id);
          return isSameSet && !isSame ? { order: { ...state.order, [slot]: [...ids] } } : state;
        });
      },
      activateTab(slot, id) {
        set((state) => {
          const tab = state.tabs[id];
          const shown = tab?.isBackground ? { ...state.tabs, [id]: withoutBackground(tab) } : null;
          return {
            active: { ...state.active, [slot]: id },
            ...(shown ? { tabs: shown } : {}),
          };
        });
      },
      cycleTab(slot, offset) {
        const { order, active } = get();
        const ids = order[slot] ?? [];
        if (ids.length === 0) return;
        const current = Math.max(0, ids.indexOf(active[slot] ?? ''));
        const next = ids[(current + offset + ids.length) % ids.length];
        if (next) get().activateTab(slot, next);
      },
      updateTab(id, patch) {
        set((state) => {
          const tab = state.tabs[id];
          return tab ? { tabs: { ...state.tabs, [id]: { ...tab, ...patch } } } : state;
        });
      },
      restoreTabs(slot, restored, active) {
        set((state) => {
          const fresh = restored.filter((tab) => tab.slot === slot && !state.tabs[tab.id]);
          if (fresh.length === 0) return state;
          const ids = fresh.map((tab) => tab.id);
          const isShown = active !== null && ids.includes(active) && !state.active[slot];
          return {
            tabs: { ...state.tabs, ...Object.fromEntries(fresh.map((tab) => [tab.id, tab])) },
            order: { ...state.order, [slot]: [...ids, ...(state.order[slot] ?? [])] },
            active: isShown ? { ...state.active, [slot]: active } : state.active,
          };
        });
      },
      holdSession(id, session) {
        set((state) => {
          const tab = state.tabs[id];
          if (!tab || session === '' || tab.resume === session) return state;
          const { fork: _forked, ...rest } = tab;
          return { tabs: { ...state.tabs, [id]: { ...rest, resume: session } } };
        });
      },
      nameWorktree(id, name) {
        set((state) => {
          const tab = state.tabs[id];
          if (!tab?.worktree || tab.worktree.name !== null) return state;
          if (name === '' || nameProblem(name) !== null) return state;
          return { tabs: { ...state.tabs, [id]: { ...tab, worktree: { ...tab.worktree, name } } } };
        });
      },
      rememberFolder(path) {
        set((state) => ({
          recentFolders: [path, ...state.recentFolders.filter((other) => other !== path)].slice(
            0,
            MAX_RECENT_FOLDERS,
          ),
        }));
      },
      closeAll(slot) {
        set((state) => {
          if (slot === undefined) return { tabs: {}, order: {}, active: {} };
          const ids = new Set(state.order[slot] ?? []);
          const tabs = Object.fromEntries(
            Object.entries(state.tabs).filter(([id]) => !ids.has(id)),
          );
          return {
            tabs,
            order: { ...state.order, [slot]: [] },
            active: { ...state.active, [slot]: null },
          };
        });
      },
    }),
    {
      name: 'cm:terminal',
      storage: createJSONStorage(() => localStorage),
      partialize: (state) => ({ recentFolders: state.recentFolders }),
    },
  ),
);

/**
 * The folder a new tab should open in: the most recent folder this account can see,
 * else its first shared folder. Null means the person has to choose one.
 */
export function defaultFolderFor(
  sharedPaths: readonly string[],
  recentFolders: readonly string[],
): string | null {
  return (
    recentFolders.find((path) => sharedPaths.some((shared) => isWithin(path, shared))) ??
    sharedPaths[0] ??
    null
  );
}
