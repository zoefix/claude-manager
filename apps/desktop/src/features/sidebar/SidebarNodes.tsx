// The rows under a project or the pinned heading: each conversation, shell or running task, with
// what hangs under it, drawn with the guide lines of the tree it is part of.
import type { ReactNode } from 'react';
import { namedInList, type ProvidersOfAccount } from '@/features/claudeChat/provider';
import type { RowGuides } from '@/features/terminal/treeGuides';
import type { Color, ConversationStart, InstanceView } from '@/ipc/types';
import { ChatTaskItem, ChatTasksMoreItem } from './ChatTaskItem';
import { ConversationItem } from './ConversationItem';
import { foldedRows } from './foldedRows';
import type { MenuPoint, Origin } from './RowParts';
import { rowSaid } from './rowProvider';
import type { RowTitle } from './rowTitles';
import { isUnseen, type SeenState } from './sidebarStore';
import {
  type ConversationNode,
  descendants,
  type ShellNode,
  type SidebarNode,
} from './sidebarTree';
import type { BackgroundRun } from './useBackgroundRuns';

/** Rows deeper than this many after a row come in no later than it. */
const MAX_STAGGER = 16;

type GuideNode = { tab: { id: string }; level: number; children: GuideNode[] };

/** The shape `guidesOf` draws lines for, from the sidebar's own nodes. */
export function guideTree(nodes: readonly SidebarNode[], level = 1): GuideNode[] {
  return nodes.map((node) => ({
    tab: { id: node.key },
    level,
    children: guideTree(node.children, level + 1),
  }));
}

export interface RowContext {
  account: InstanceView['instance']['id'];
  /** Whose agents the account has. */
  has: ProvidersOfAccount;
  color: Color;
  query: string;
  now: number;
  current: string | null;
  titles: ReadonlyMap<string, RowTitle>;
  seen: SeenState | undefined;
  instances: readonly InstanceView[] | undefined;
  renaming: string | null;
  /** Sessions whose check of where they are open is under way. */
  checking: ReadonlySet<string>;
  /** Conversations the background service runs itself, by session: a phone's, say. */
  runs: ReadonlyMap<string, BackgroundRun>;
  isOpen(key: string): boolean;
  onMenu(node: ConversationNode | ShellNode, point: MenuPoint): void;
}

function originOf(start: ConversationStart | undefined, context: RowContext): Origin | null {
  if (!start) return null;
  if (start.kind === 'computer') return { kind: 'computer' };
  if (start.instance === context.account) return null;
  const view = context.instances?.find((candidate) => candidate.instance.id === start.instance);
  return { kind: 'account', view: view ?? null };
}

/** Who a conversation the background service runs was started by: a phone, or a plugin. */
function runOrigin(run: BackgroundRun | undefined): Origin | null {
  if (run?.isFromPhone) return { kind: 'phone' };
  if (run?.fromPlugin) return { kind: 'plugin', plugin: run.fromPlugin };
  return null;
}

function isLive(node: ConversationNode | ShellNode): boolean {
  const phase = node.tab?.phase;
  return phase === 'connecting' || phase === 'starting' || phase === 'ready';
}

/** One row and, nested in it, the rows under it. */
export function NodeRow({
  node,
  guides,
  where = null,
  stagger,
  context,
}: {
  node: SidebarNode;
  guides: ReadonlyMap<string, RowGuides>;
  /** The project, for a row among rows of every project (the pinned ones). */
  where?: string | null;
  stagger: number;
  context: RowContext;
}): ReactNode {
  const { current } = context;
  if (node.kind === 'chatTask') {
    return (
      <ChatTaskItem
        node={node}
        account={context.account}
        color={context.color}
        guides={guides.get(node.key)}
        stagger={stagger}
        query={context.query}
        isOpen={context.isOpen(node.key)}
      >
        {node.children.length > 0
          ? node.children.map((child, index) => (
              <NodeRow
                key={child.key}
                node={child}
                guides={guides}
                stagger={Math.min(stagger + index + 1, MAX_STAGGER)}
                context={context}
              />
            ))
          : undefined}
      </ChatTaskItem>
    );
  }
  if (node.kind === 'chatTasksMore') {
    return (
      <ChatTasksMoreItem
        node={node}
        color={context.color}
        guides={guides.get(node.key)}
        stagger={stagger}
      />
    );
  }
  const title = context.titles.get(node.key);
  if (!title) return null;
  const isOpen = context.isOpen(node.key);
  const under = node.children.length > 0 && !isOpen ? descendants(node) : null;
  const indexed = node.kind === 'conversation' ? node.indexed : null;
  const session = node.kind === 'conversation' ? node.session : null;
  const run = session === null ? undefined : context.runs.get(session);
  const unseen =
    indexed !== null &&
    session !== null &&
    !isLive(node) &&
    run === undefined &&
    node.key !== current &&
    isUnseen(context.seen, session, Date.parse(indexed.updatedAt));
  return (
    <ConversationItem
      node={node}
      title={title}
      color={context.color}
      query={context.query}
      now={context.now}
      guides={guides.get(node.key)}
      isCurrent={node.key === current}
      holdsCurrent={under?.some((child) => child.key === current) === true}
      isOpen={isOpen}
      folded={under ? foldedRows(under, context.runs) : undefined}
      isUnseen={unseen}
      agent={node.kind === 'conversation' ? namedInList(context.has, rowSaid(node)) : null}
      isChecking={session !== null && context.checking.has(session)}
      origin={runOrigin(run) ?? originOf(indexed?.origin, context)}
      run={isLive(node) ? undefined : run}
      where={where}
      isRenaming={context.renaming === node.key}
      stagger={stagger}
      onMenu={context.onMenu}
    >
      {node.children.length > 0
        ? node.children.map((child, index) => (
            <NodeRow
              key={child.key}
              node={child}
              guides={guides}
              stagger={Math.min(stagger + index + 1, MAX_STAGGER)}
              context={context}
            />
          ))
        : undefined}
    </ConversationItem>
  );
}
