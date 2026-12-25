// What a sidebar row's menu offers, from what is known about the row. A conversation offers more
// than a shell; one with no tab is continued rather than closed; deleting needs the account's
// Linux. Groups run from the conversation itself to its tab, with deleting last on its own.
import type { Provider } from '@/ipc/types';

export type ConversationAction =
  | 'rename'
  | 'pin'
  | 'unpin'
  | 'continue'
  | 'resume'
  | 'continueInDesktop'
  | 'duplicate'
  | 'reveal'
  | 'copyPath'
  | 'copySession'
  | 'close'
  | 'closeWithSubSessions'
  | 'closeOthers'
  | 'delete';

export interface ConversationFacts {
  isClaude: boolean;
  /** Nested under the conversation it was started from. */
  isSubSession: boolean;
  /** The Claude Code session, once known. */
  session: string | null;
  /** Something was said, so Claude Code keeps a record of it. */
  hasTranscript: boolean;
  isPinned: boolean;
  /** The tab holding it: its session runs, ended, or there is none. */
  tab: 'live' | 'ended' | null;
  /** Open tabs nested under it. */
  hasOpenSubSessions: boolean;
  tabCount: number;
  isAccountRunning: boolean;
  /** Kept only in Linux: nothing on this computer to show in Finder. */
  isLinuxOnly: boolean;
  /** Going on with it in the account's Claude Desktop: never, not right now, or whenever. */
  desktop: 'none' | 'blocked' | 'ready';
  /** Whether a copy of it can be gone on in, and it can be deleted: both, when left out. */
  canBranch?: boolean;
  canDelete?: boolean;
}

export interface MenuEntry<A extends string> {
  action: A;
  isDisabled: boolean;
}

const entry = <A extends string>(action: A, isDisabled = false): MenuEntry<A> => ({
  action,
  isDisabled,
});

/** The conversation menu's groups, top to bottom; empty ones are left out. */
export function conversationGroups(facts: ConversationFacts): MenuEntry<ConversationAction>[][] {
  const { isClaude, session, hasTranscript, canBranch = true, canDelete = true } = facts;
  const isKnown = session !== null;
  const hasRecord = isKnown && hasTranscript;
  const own: MenuEntry<ConversationAction>[] = [];
  const continuing: MenuEntry<ConversationAction>[] = [];
  const place: MenuEntry<ConversationAction>[] = [];
  const tabs: MenuEntry<ConversationAction>[] = [];
  const danger: MenuEntry<ConversationAction>[] = [];
  if (!facts.isLinuxOnly) place.push(entry('reveal'));
  place.push(entry('copyPath'));
  if (isClaude) {
    own.push(entry('rename', !isKnown));
    // A sub-session keeps its place under the conversation it came from.
    if (!facts.isSubSession) own.push(entry(facts.isPinned ? 'unpin' : 'pin', !isKnown));
    if (facts.tab === null && hasRecord) continuing.push(entry('continue'));
    if (facts.tab === 'ended' && hasRecord) continuing.push(entry('resume'));
    if (hasRecord && facts.desktop !== 'none') {
      continuing.push(entry('continueInDesktop', facts.desktop === 'blocked'));
    }
    if (hasRecord && canBranch) continuing.push(entry('duplicate'));
    if (isKnown) place.push(entry('copySession'));
    if (hasRecord && canDelete) danger.push(entry('delete', !facts.isAccountRunning));
  }
  if (facts.tab !== null) {
    tabs.push(entry('close'));
    if (facts.hasOpenSubSessions) tabs.push(entry('closeWithSubSessions'));
    tabs.push(entry('closeOthers', facts.tabCount < 2));
  }
  return [own, continuing, place, tabs, danger].filter((group) => group.length > 0);
}

export type ProjectAction =
  | 'newConversation'
  | 'newShell'
  | 'openAll'
  | 'stopOpening'
  | 'closeAll'
  | 'reveal'
  | 'copyPath'
  | 'moveUp'
  | 'moveDown'
  | 'resetOrder';

/** What one row does for all of a folder's conversations at once. */
export type BulkAction = Extract<ProjectAction, 'openAll' | 'stopOpening' | 'closeAll'>;

export interface ProjectEntry extends MenuEntry<ProjectAction> {
  /** Whom it starts a conversation with, where there are several to choose from. */
  provider?: Provider;
}

export interface ProjectFacts {
  isLinuxOnly: boolean;
  /** Whom a new conversation can be with. */
  providers: readonly Provider[];
  /** Its conversations that can be opened now, and those with a tab to close. */
  openable: number;
  closable: number;
  /** Where a folder's conversations are being opened one after another, if anywhere. */
  opening: 'here' | 'elsewhere' | null;
  /** Where it is among the projects, from 0, and how many there are. */
  position: number;
  total: number;
  /** The person put the projects in an order of their own. */
  isArranged: boolean;
  /** A search is narrowing the list, so neighbours on screen are not neighbours in the order. */
  isSearching: boolean;
}

export function projectGroups(facts: ProjectFacts): ProjectEntry[][] {
  const { isLinuxOnly, providers, position, total, isSearching, opening } = facts;
  const start = entry<ProjectAction>('newConversation', isLinuxOnly);
  const create: ProjectEntry[] = [
    ...(providers.length > 1 ? providers.map((provider) => ({ ...start, provider })) : [start]),
    entry('newShell', isLinuxOnly),
  ];
  const all: ProjectEntry[] = [
    opening === 'here'
      ? entry('stopOpening')
      : entry('openAll', isLinuxOnly || facts.openable === 0 || opening !== null),
    entry('closeAll', facts.closable === 0),
  ];
  const place = [...(isLinuxOnly ? [] : [entry<ProjectAction>('reveal')]), entry('copyPath')];
  const order: ProjectEntry[] = [
    entry('moveUp', position <= 0 || isSearching),
    entry('moveDown', position >= total - 1 || isSearching),
  ];
  if (facts.isArranged) order.push(entry('resetOrder'));
  return [create, all, place, total > 1 ? order : []].filter((group) => group.length > 0);
}
