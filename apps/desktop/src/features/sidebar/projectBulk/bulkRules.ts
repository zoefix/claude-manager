// Which conversations 「開啟全部對話」, 「關閉全部對話」 and 「關閉其他分頁」 are about, and when opening
// them asks first. Pure: what the stores and the background service know comes with the call.
import type { OpenPlace } from '@/features/claudeChat/history/InUseDialog';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { Provider } from '@/ipc/types';
import { rowProvider } from '../rowProvider';
import {
  type ConversationNode,
  descendants,
  isLiveTab,
  isTaskRow,
  type ProjectGroup,
  type ShellNode,
  type SidebarNode,
  type SidebarTree,
} from '../sidebarTree';

/** Opening more than this many is asked about first. */
export const ASK_ABOVE = 5;

/**
 * The folder's conversations in the list's order, folded away or not; a shell is none. With
 * `agent`, those with it alone.
 */
export function conversationsIn(
  project: Pick<ProjectGroup, 'roots'>,
  agent?: Provider,
): ConversationNode[] {
  return project.roots
    .flatMap((node) => [node, ...descendants(node)])
    .filter((node): node is ConversationNode => node.kind === 'conversation')
    .filter((node) => agent === undefined || rowProvider(node) === agent);
}

/** Those of them that a tab holds. */
export const openIn = (project: Pick<ProjectGroup, 'roots'>, agent?: Provider): OpenRow[] =>
  conversationsIn(project, agent).flatMap((node) => (isOpenRow(node) ? [node] : []));

export interface OpenFacts {
  /** The session that taking the row up goes on in; null when it never held one. */
  sessionOf(node: ConversationNode): string | null;
  /** A tab of the account runs the session, whichever row shows it. */
  isHeld(session: string): boolean;
  /** Nothing can take it up now: it is on its way to Claude Desktop, or its record is gone. */
  isOutOfReach(node: ConversationNode, session: string): boolean;
}

export interface Candidate {
  node: ConversationNode;
  session: string;
}

/** The ones a tab can take up: none that runs in one already, and none twice. */
export function candidatesIn(
  conversations: readonly ConversationNode[],
  facts: OpenFacts,
): Candidate[] {
  const seen = new Set<string>();
  return conversations.flatMap((node) => {
    if (node.isLinuxOnly || (node.tab && isLiveTab(node.tab))) return [];
    const session = facts.sessionOf(node);
    if (!session || seen.has(session)) return [];
    if (facts.isHeld(session) || facts.isOutOfReach(node, session)) return [];
    seen.add(session);
    return [{ node, session }];
  });
}

/** The list shows it as running, though no tab holds it: a phone's, or one open elsewhere. */
export const runsWithoutTab = (node: ConversationNode): boolean =>
  node.tab === null && node.indexed?.isOpen === true;

export interface BulkCounts {
  /** What 「開啟全部對話」 opens. */
  openable: number;
  /** What 「關閉全部對話」 closes: those with a tab, ended ones too. */
  closable: number;
  /** Those the list shows as running. */
  running: number;
}

export function countBulk(
  project: Pick<ProjectGroup, 'roots'>,
  facts: OpenFacts,
  agent?: Provider,
): BulkCounts {
  const conversations = conversationsIn(project, agent);
  return {
    openable: candidatesIn(conversations, facts).filter(({ node }) => !runsWithoutTab(node)).length,
    closable: conversations.filter(isOpenRow).length,
    running: conversations.filter(
      (node) => runsWithoutTab(node) || (node.tab !== null && isLiveTab(node.tab)),
    ).length,
  };
}

export interface OpenPlan {
  /** Nothing is in the way of these. */
  free: readonly Candidate[];
  /** Open somewhere else too: left alone unless the person has them taken over. */
  elsewhere: readonly (Candidate & { places: readonly OpenPlace[] })[];
}

export interface AskFacts {
  /** The account's Linux has to start first. */
  needsStart: boolean;
  /** Its Claude Desktop is open, and nobody was asked about using both sides yet. */
  isBesideDesktop: boolean;
}

/** Everything there is to ask before opening is asked at once. */
export function needsAsking(plan: OpenPlan, facts: AskFacts): boolean {
  return (
    plan.free.length > ASK_ABOVE ||
    plan.elsewhere.length > 0 ||
    facts.needsStart ||
    facts.isBesideDesktop
  );
}

/** What is opened once the person answered, in the list's order. */
export function chosenFrom(
  candidates: readonly Candidate[],
  plan: OpenPlan,
  takesOver: boolean,
): (Candidate & { takesOver: boolean })[] {
  const free = new Set(plan.free.map(({ session }) => session));
  const elsewhere = new Set(plan.elsewhere.map(({ session }) => session));
  return candidates
    .filter(({ session }) => free.has(session) || (takesOver && elsewhere.has(session)))
    .map((candidate) => ({ ...candidate, takesOver: elsewhere.has(candidate.session) }));
}

/** A row that a tab holds. */
export type OpenRow = (ConversationNode | ShellNode) & { tab: TerminalTab };

const isOpenRow = (node: SidebarNode): node is OpenRow => !isTaskRow(node) && node.tab !== null;

/**
 * The account's rows with a tab in the list's order, but `keep`'s and those under it. None when
 * `keep` is not among them: another tab may have taken its place while the question was up.
 */
export function othersOpen(
  tree: Pick<SidebarTree, 'pinned' | 'projects'>,
  keep: string,
): OpenRow[] {
  const roots: SidebarNode[] = [...tree.pinned, ...tree.projects.flatMap(({ roots }) => roots)];
  const rows = roots.flatMap((node) => [node, ...descendants(node)]).filter(isOpenRow);
  const kept = rows.find((row) => row.tab.id === keep);
  if (!kept) return [];
  const staying = new Set<SidebarNode>([kept, ...descendants(kept)]);
  return rows.filter((row) => !staying.has(row));
}

/**
 * Of the rows as they are now, those a question counted: one that came up while it waited is none
 * of them. A new conversation is known by its tab once it has a session, one taken up again in
 * another tab by its session.
 */
export function stillAmong(rows: readonly OpenRow[], counted: readonly OpenRow[]): OpenRow[] {
  const known = new Set(counted.flatMap((row) => [row.key, row.tab.id]));
  return rows.filter((row) => known.has(row.key) || known.has(row.tab.id));
}

/**
 * The tabs in the order they close, and in which those with work in a worktree ask: the list's,
 * but each after those under it, so none is moved up a level only to be closed.
 */
export function closingOrder(rows: readonly OpenRow[]): string[] {
  const left = new Set<SidebarNode>(rows);
  return rows.flatMap((row) =>
    [row, ...descendants(row)]
      .reverse()
      .filter((node): node is OpenRow => left.delete(node))
      .map(({ tab }) => tab.id),
  );
}
