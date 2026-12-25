// The account's conversations as the sidebar shows them: every conversation the daemon indexed,
// joined with the tabs open now, nested under the conversation each was started from, with the
// subagents and background tasks each runs, pinned ones taken to the top and the rest grouped by
// project folder. Pure: the hook around it reads the stores.
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { IndexedConversation, IndexedProject, Provider } from '@/ipc/types';
import {
  type ChatTaskRef,
  type ChatTaskSource,
  placeTasks,
  sessionTasksKey,
  tabTasksKey,
} from './chatTaskRows';
import { projectKey } from './projectPaths';

export interface ConversationNode {
  kind: 'conversation';
  /** The session id, or `tab:<id>` while a new conversation has none. */
  key: string;
  session: string | null;
  /** The open tab holding it, if any. */
  tab: TerminalTab | null;
  indexed: IndexedConversation | null;
  /** Whose agent it is with, of one neither a tab nor the list has (`rowProvider.ts`). */
  provider?: Provider;
  /** `projectKey` of its folder. */
  project: string;
  /** The folder a tab continues it in: the project, never a worktree in it. */
  projectPath: string;
  /** Kept only in the account's Linux, outside every shared folder: no tab can take it up. */
  isLinuxOnly: boolean;
  children: SidebarNode[];
}

export interface ShellNode {
  kind: 'shell';
  key: string;
  tab: TerminalTab;
  project: string;
  projectPath: string;
  children: SidebarNode[];
}

/**
 * A subagent or background task the conversation above runs, while it runs; one a subagent
 * started hangs under that subagent. Choosing it shows it in the conversation's tasks panel.
 */
export interface ChatTaskNode {
  kind: 'chatTask';
  key: string;
  /** The conversation that runs it. */
  holder: ConversationNode;
  source: ChatTaskSource;
  task: ChatTaskRef;
  /** The task it hangs under, when a subagent started it. */
  parentTitle: string | null;
  children: SidebarNode[];
}

/** The rest of a conversation's running tasks, counted; choosing it opens its tasks panel. */
export interface ChatTasksMoreNode {
  kind: 'chatTasksMore';
  key: string;
  holder: ConversationNode;
  source: ChatTaskSource;
  count: number;
  children: SidebarNode[];
}

export type SidebarNode = ConversationNode | ShellNode | ChatTaskNode | ChatTasksMoreNode;

export type TaskRowNode = ChatTaskNode | ChatTasksMoreNode;

/** A row for tasks rather than for a tab or a conversation. */
export const isTaskRow = (node: SidebarNode): node is TaskRowNode =>
  node.kind === 'chatTask' || node.kind === 'chatTasksMore';

export interface ProjectGroup {
  key: string;
  path: string;
  isLinuxOnly: boolean;
  /** Its latest activity; 0 for a folder only open tabs know of. */
  updatedAt: number;
  /** Its top-level rows: new tabs first, then by latest activity. */
  roots: SidebarNode[];
}

export interface SidebarTree {
  pinned: ConversationNode[];
  projects: ProjectGroup[];
  byKey: ReadonlyMap<string, SidebarNode>;
  /** Each nested row's parent. */
  parentOf: ReadonlyMap<string, string>;
}

export interface OpenTab {
  tab: TerminalTab;
  /** The Claude Code session it holds, once known. */
  session: string | null;
}

export interface TreeInputs {
  /** The account's tabs in their order. */
  tabs: readonly OpenTab[];
  conversations: readonly IndexedConversation[];
  /** In the daemon's order. */
  projects: readonly IndexedProject[];
  /** Sub-session links the app knows of, child session to parent session; they win. */
  links: ReadonlyMap<string, string>;
  /** Pinned sessions and their place among the pinned. */
  pins: ReadonlyMap<string, number>;
  /** `projectKey`s in an order to use instead of the daemon's, while a new one is saved. */
  order?: readonly string[] | null;
  /**
   * The subagents and background tasks running now, by where they live: a tab's chat
   * (`tabTasksKey`) or a conversation the daemon runs (`sessionTasksKey`).
   */
  chatTasks?: ReadonlyMap<string, readonly ChatTaskRef[]>;
}

export const tabKey = (tab: string) => `tab:${tab}`;
export const projectRowKey = (project: string) => `project:${project}`;
export const chatTaskKey = (holder: string, task: string) => `chatTask:${holder}:${task}`;
export const chatTasksMoreKey = (holder: string) => `chatTasksMore:${holder}`;

const time = (iso: string | undefined) => (iso ? Date.parse(iso) || 0 : 0);

/** The tab's own `claude` is starting or running. */
export function isLiveTab(tab: Pick<TerminalTab, 'phase'>): boolean {
  return tab.phase === 'connecting' || tab.phase === 'starting' || tab.phase === 'ready';
}

/**
 * Whether `tab` rather than `other` gets the row of the conversation both hold: the one that
 * runs, else the one with the smaller id. Never their order, which the list writes back to them.
 */
function holdsBefore(tab: TerminalTab, other: TerminalTab): boolean {
  const isLive = isLiveTab(tab);
  if (isLive !== isLiveTab(other)) return isLive;
  return tab.id < other.id;
}

function wouldLoop(child: string, parent: string, parentOf: ReadonlyMap<string, string>): boolean {
  const seen = new Set<string>();
  for (let at: string | undefined = parent; at !== undefined; at = parentOf.get(at)) {
    if (at === child || seen.has(at)) return true;
    seen.add(at);
  }
  return false;
}

/** Whether the conversation came, at any remove, from the one whose row is `key`. */
function isFrom(
  conversation: ConversationNode,
  key: string | undefined,
  cameFrom: (session: string) => ConversationNode | undefined,
): boolean {
  const seen = new Set<string>();
  let at: ConversationNode | undefined = conversation;
  while (at?.session && !seen.has(at.session)) {
    seen.add(at.session);
    at = cameFrom(at.session);
    if (at?.key === key && key !== undefined) return true;
  }
  return false;
}

/**
 * Sub-sessions in the order they were started, then the work under way, oldest first, then the
 * row that counts the rest.
 */
function childOrder(node: SidebarNode, tabOrder: ReadonlyMap<string, number>): [number, number] {
  if (node.kind === 'chatTask') return [2, node.task.startedAt ?? Number.MAX_SAFE_INTEGER];
  if (node.kind === 'chatTasksMore') return [8, 0];
  const created = node.kind === 'conversation' ? time(node.indexed?.createdAt) : 0;
  return [0, created || Number.MAX_SAFE_INTEGER / 2 + (tabOrder.get(node.tab?.id ?? '') ?? 0)];
}

/** Rows open tabs brought that the index has not seen go first, in tab order. */
function rootOrder(node: SidebarNode, tabOrder: ReadonlyMap<string, number>): number {
  if (isTaskRow(node)) return 0;
  if (node.kind === 'conversation' && node.indexed) return -time(node.indexed.updatedAt);
  return Number.MIN_SAFE_INTEGER + (tabOrder.get(node.tab?.id ?? '') ?? 0);
}

export function buildSidebarTree(input: TreeInputs): SidebarTree {
  const byKey = new Map<string, SidebarNode>();
  const bySession = new Map<string, ConversationNode>();
  const tabNode = new Map<string, string>();
  const tabOrder = new Map(input.tabs.map(({ tab }, index) => [tab.id, index]));
  const linuxOnly = new Set(
    input.projects
      .filter((project) => project.isLinuxOnly)
      .map((project) => projectKey(project.path)),
  );

  for (const indexed of input.conversations) {
    if (byKey.has(indexed.session)) continue;
    const node: ConversationNode = {
      kind: 'conversation',
      key: indexed.session,
      session: indexed.session,
      tab: null,
      indexed,
      project: projectKey(indexed.project),
      projectPath: indexed.project,
      isLinuxOnly: linuxOnly.has(projectKey(indexed.project)),
      children: [],
    };
    byKey.set(node.key, node);
    bySession.set(indexed.session, node);
  }

  // One conversation open in two tabs is the row of one of them; the other gets its own.
  const holders = new Map<string, TerminalTab>();
  for (const { tab, session } of input.tabs) {
    if (tab.kind !== 'claude' || !session) continue;
    const known = holders.get(session);
    if (!known || holdsBefore(tab, known)) holders.set(session, tab);
  }

  for (const { tab, session } of input.tabs) {
    const isHolder = session !== null && holders.get(session) === tab;
    const known = isHolder && session ? bySession.get(session) : undefined;
    if (known && !known.tab) {
      known.tab = tab;
      tabNode.set(tab.id, known.key);
      continue;
    }
    const key = isHolder && session ? session : tabKey(tab.id);
    const base = { key, tab, project: projectKey(tab.cwd), projectPath: tab.cwd, children: [] };
    const node: SidebarNode =
      tab.kind === 'claude'
        ? { ...base, kind: 'conversation', session, indexed: null, isLinuxOnly: false }
        : { ...base, kind: 'shell' };
    byKey.set(key, node);
    tabNode.set(tab.id, key);
    if (isHolder && session && node.kind === 'conversation') bySession.set(session, node);
  }

  /** The conversation a session came from, where it is listed. */
  const cameFrom = (session: string): ConversationNode | undefined =>
    bySession.get(input.links.get(session) ?? bySession.get(session)?.indexed?.parent ?? '');
  const parentOf = new Map<string, string>();
  for (const node of byKey.values()) {
    if (isTaskRow(node)) continue;
    const fromTab = node.tab?.parent ? tabNode.get(node.tab.parent) : undefined;
    // A terminal stands under the conversation that goes on in it, whichever tab has that.
    const source =
      node.kind === 'shell'
        ? bySession.get(node.tab.continues?.session ?? '')
        : node.kind === 'conversation' && node.session
          ? cameFrom(node.session)
          : undefined;
    // A tab moves up a level as the one it is under closes, whose own row is still there.
    const isMovedUp = source !== undefined && isFrom(source, fromTab, cameFrom);
    const parent = isMovedUp ? source.key : (fromTab ?? source?.key);
    if (parent && !wouldLoop(node.key, parent, parentOf)) parentOf.set(node.key, parent);
  }

  const conversations = [...byKey.values()].filter(
    (node): node is ConversationNode => node.kind === 'conversation',
  );
  for (const holder of conversations) addChatTasks(holder, input.chatTasks, byKey, parentOf);

  const roots: SidebarNode[] = [];
  for (const node of byKey.values()) {
    const parent = parentOf.get(node.key);
    const holder = parent ? byKey.get(parent) : undefined;
    if (holder) holder.children.push(node);
    else roots.push(node);
  }
  for (const node of byKey.values()) {
    if (node.children.length < 2) continue;
    node.children.sort((a, b) => {
      const [kindA, atA] = childOrder(a, tabOrder);
      const [kindB, atB] = childOrder(b, tabOrder);
      return kindA - kindB || atA - atB;
    });
  }

  const pinned: ConversationNode[] = [];
  const grouped = new Map<string, SidebarNode[]>();
  const firstPath = new Map<string, string>();
  for (const node of roots) {
    if (isTaskRow(node)) continue;
    const rank = node.kind === 'conversation' && node.session ? input.pins.get(node.session) : null;
    if (rank !== undefined && rank !== null && node.kind === 'conversation') {
      pinned.push(node);
      continue;
    }
    const list = grouped.get(node.project) ?? [];
    list.push(node);
    grouped.set(node.project, list);
    if (!firstPath.has(node.project)) firstPath.set(node.project, node.projectPath);
  }
  pinned.sort(
    (a, b) => (input.pins.get(a.session ?? '') ?? 0) - (input.pins.get(b.session ?? '') ?? 0),
  );
  for (const list of grouped.values()) {
    list.sort((a, b) => rootOrder(a, tabOrder) - rootOrder(b, tabOrder));
  }

  const known = new Map(input.projects.map((project) => [projectKey(project.path), project]));
  const daemonOrder = input.projects.map((project) => projectKey(project.path));
  const order = input.order ?? daemonOrder;
  // Folders only open tabs know of are the newest of all.
  const unknown = [...grouped.keys()].filter((key) => !known.has(key));
  const rest = [...grouped.keys()].filter((key) => known.has(key) && !order.includes(key));
  const keys = [...unknown, ...order.filter((key) => grouped.has(key)), ...rest];
  const projects = keys.map((key): ProjectGroup => {
    const project = known.get(key);
    return {
      key,
      path: project?.path ?? firstPath.get(key) ?? key,
      isLinuxOnly: project?.isLinuxOnly === true,
      updatedAt: time(project?.updatedAt),
      roots: grouped.get(key) ?? [],
    };
  });
  return { pinned, projects, byKey, parentOf };
}

/** Where a conversation's running tasks come from: its tab's chat, else the daemon's word. */
function chatTaskSource(
  holder: ConversationNode,
  chatTasks: ReadonlyMap<string, readonly ChatTaskRef[]>,
): { source: ChatTaskSource; refs: readonly ChatTaskRef[] } | null {
  const ofTab = holder.tab ? chatTasks.get(tabTasksKey(holder.tab.id)) : undefined;
  if (holder.tab && ofTab && ofTab.length > 0) {
    return { source: { kind: 'tab', tab: holder.tab.id }, refs: ofTab };
  }
  const ofDaemon = holder.session ? chatTasks.get(sessionTasksKey(holder.session)) : undefined;
  if (holder.session && ofDaemon && ofDaemon.length > 0) {
    return { source: { kind: 'daemon', session: holder.session }, refs: ofDaemon };
  }
  return null;
}

function addChatTasks(
  holder: ConversationNode,
  chatTasks: ReadonlyMap<string, readonly ChatTaskRef[]> | undefined,
  byKey: Map<string, SidebarNode>,
  parentOf: Map<string, string>,
): void {
  const found = chatTasks ? chatTaskSource(holder, chatTasks) : null;
  if (!found) return;
  const { source, refs } = found;
  const { placed, rest } = placeTasks(refs);
  const titles = new Map(refs.map((ref) => [ref.id, ref.title]));
  for (const { ref, under } of placed) {
    const node: ChatTaskNode = {
      kind: 'chatTask',
      key: chatTaskKey(holder.key, ref.id),
      holder,
      source,
      task: ref,
      parentTitle: under === null ? null : (titles.get(under) ?? null),
      children: [],
    };
    byKey.set(node.key, node);
    parentOf.set(node.key, under === null ? holder.key : chatTaskKey(holder.key, under));
  }
  if (rest === 0) return;
  const more: ChatTasksMoreNode = {
    kind: 'chatTasksMore',
    key: chatTasksMoreKey(holder.key),
    holder,
    source,
    count: rest,
    children: [],
  };
  byKey.set(more.key, more);
  parentOf.set(more.key, holder.key);
}

/** Every node under `node`, at any depth, depth first. */
export function descendants(node: SidebarNode): SidebarNode[] {
  return node.children.flatMap((child) => [child, ...descendants(child)]);
}

/** Whether the tree, narrowed by a search or not, has the row. */
export function hasRow(tree: SidebarTree, key: string): boolean {
  return [...tree.pinned, ...tree.projects.flatMap((project) => project.roots)].some((root) =>
    [root, ...descendants(root)].some((node) => node.key === key),
  );
}

/** The open tabs in the order the sidebar shows them, for the keys that step through tabs. */
export function tabsInOrder(tree: SidebarTree): string[] {
  const ids: string[] = [];
  const walk = (node: SidebarNode) => {
    if (!isTaskRow(node) && node.tab) ids.push(node.tab.id);
    for (const child of node.children) walk(child);
  };
  for (const node of tree.pinned) walk(node);
  for (const project of tree.projects) for (const node of project.roots) walk(node);
  return ids;
}
