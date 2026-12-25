import { ChevronRight, Ellipsis, GitBranch, SquareTerminal, X } from 'lucide-react';
import type { CSSProperties, ReactNode } from 'react';
import { Button, TreeItem, TreeItemContent } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { providerName } from '@/features/claudeChat/provider';
import { TabActivityMark } from '@/features/claudeChat/TabActivityMark';
import { type TabActivity, useTabActivity } from '@/features/claudeChat/tabActivity';
import { requestCloseTab } from '@/features/claudeChat/worktree/worktreeClose';
import { useTabWorktree } from '@/features/claudeChat/worktree/worktreeStore';
import { useFoldedActivity } from '@/features/terminal/foldedActivity';
import { needsCodexSignIn, useEngineRefusal } from '@/features/terminal/hostRefusal';
import {
  contentStart,
  guidePath,
  linesWidth,
  ROW_GEOMETRY,
  type RowGuides,
} from '@/features/terminal/treeGuides';
import type { Color, Provider } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { type FoldedRows, NOTHING_FOLDED } from './foldedRows';
import {
  Age,
  Marked,
  type MenuPoint,
  type Origin,
  OriginBadge,
  type RowStatus,
  StatusMark,
  useOriginText,
} from './RowParts';
import type { RowTitle } from './rowTitles';
import styles from './SidebarRow.module.css';
import type { ConversationNode, ShellNode } from './sidebarTree';
import type { BackgroundRun } from './useBackgroundRuns';

const ACTIVITY_WORDS = {
  waiting: 'tabs.activity.waiting',
  working: 'tabs.activity.working',
  unseen: 'tabs.activity.unseen',
  tasks: 'tabs.activity.tasks',
} as const satisfies Record<TabActivity, string>;

const FOLDED_ACTIVITY_WORDS = {
  waiting: 'tabs.tree.folded.waiting',
  working: 'tabs.tree.folded.working',
  unseen: 'tabs.tree.folded.unseen',
  tasks: 'tabs.tree.folded.tasks',
} as const satisfies Record<TabActivity, string>;

export interface ConversationItemProps {
  node: ConversationNode | ShellNode;
  title: RowTitle;
  color: Color;
  query: string;
  now: number;
  guides?: RowGuides;
  isCurrent: boolean;
  /** The row on screen is folded away under this one. */
  holdsCurrent: boolean;
  /** Shows what hangs under it. */
  isOpen: boolean;
  /** What is open folded away under it, at any depth. */
  folded?: FoldedRows;
  /** It changed since the person last looked. */
  isUnseen: boolean;
  /** Whose agent it is with, where the list has those of another one too. */
  agent?: Provider | null;
  /** Where it is open is being checked before it is taken up. */
  isChecking?: boolean;
  /** The background service runs it itself, with no tab of this window on it. */
  run?: BackgroundRun;
  origin: Origin | null;
  /** The project, said after the title where rows of every project mix (the pinned list). */
  where?: string | null;
  isRenaming: boolean;
  stagger: number;
  onMenu(node: ConversationNode | ShellNode, point: MenuPoint): void;
  /** Its sub-sessions' and running tasks' rows. */
  children?: ReactNode;
}

function statusOf(
  node: ConversationNode | ShellNode,
  activity: TabActivity | null,
  isUnseen: boolean,
  run: BackgroundRun | undefined,
): RowStatus {
  const phase = node.tab?.phase;
  if (phase === 'connecting' || phase === 'starting') return 'starting';
  if (phase === 'failed') return 'failed';
  if (phase === 'ready') return activity ?? 'live';
  if (run) return run.activity ?? 'live';
  if (node.kind === 'conversation' && node.indexed?.isOpen) return 'live';
  if (isUnseen) return 'unseen';
  return hasEnded(node) ? 'ended' : null;
}

/** Its tab is over with what ran in it, which one opened only to be read never had. */
function hasEnded({ tab }: ConversationNode | ShellNode): boolean {
  return tab?.phase === 'exited' && !tab.isPast;
}

/**
 * One conversation or shell. Its mark says whether it runs and what it is doing, or that it ended
 * and its tab is still open; one that is not running reads quieter, and has none when no tab holds
 * it, unless it changed since the person last looked.
 */
export function ConversationItem({
  node,
  title,
  color,
  query,
  now,
  guides,
  isCurrent,
  holdsCurrent,
  isOpen,
  folded = NOTHING_FOLDED,
  isUnseen,
  agent = null,
  isChecking = false,
  run,
  origin,
  where = null,
  isRenaming,
  stagger,
  onMenu,
  children,
}: ConversationItemProps) {
  const { t } = useTranslation();
  const originTextOf = useOriginText();
  const activity = useTabActivity(node.tab?.id ?? '');
  // A card nobody answered in time moved to the terminal, which now waits on the person.
  const hasTabMoved = useChatStore(
    (state) => state.chats[node.tab?.id ?? '']?.attention?.isExpired === true,
  );
  const asksToBegin = useChatStore((state) =>
    Boolean(state.chats[node.tab?.id ?? '']?.startPrompt),
  );
  const tabWorktree = useTabWorktree(node.tab?.id ?? '');
  const worktree =
    tabWorktree?.name ?? (node.kind === 'conversation' ? (node.indexed?.worktree ?? null) : null);
  // A sign-in that is missing waits on the person, who finishes it in the conversation's place.
  const isRefused = useEngineRefusal(node.tab) !== null || needsCodexSignIn(node.tab);
  const status: RowStatus = isChecking
    ? 'starting'
    : isRefused
      ? 'waiting'
      : statusOf(node, node.tab?.phase === 'ready' ? activity : null, isUnseen, run);
  const phase = node.tab?.phase;
  const isRunning =
    phase === 'connecting' ||
    phase === 'starting' ||
    phase === 'ready' ||
    run !== undefined ||
    (node.kind === 'conversation' && node.indexed?.isOpen === true);
  const foldedActivity = useFoldedActivity(folded.tabs, folded.runs);
  const column = guides?.column ?? 1;
  const lines = guides ? guidePath(guides) : '';
  const width = linesWidth(column);
  const updatedAt =
    node.kind === 'conversation' && node.indexed ? Date.parse(node.indexed.updatedAt) : null;
  const isShell = node.kind === 'shell';
  const hasMoved = node.tab?.phase === 'ready' ? hasTabMoved : run?.isExpired === true;
  const terminalWords =
    status !== 'waiting'
      ? null
      : hasMoved
        ? t('sidebar.row.movedToTerminal')
        : run?.isAtTerminal || asksToBegin
          ? t('sidebar.row.atTerminal')
          : null;

  const statusWords = isChecking
    ? t('sidebar.row.opening')
    : status === 'starting'
      ? t('tabs.starting')
      : status === 'failed'
        ? t('tabs.failed')
        : status === 'unseen' && !isRunning
          ? t('sidebar.row.unseen')
          : (terminalWords ??
            (status === 'waiting' ||
            status === 'working' ||
            status === 'unseen' ||
            status === 'tasks'
              ? t(ACTIVITY_WORDS[status])
              : null));
  const endedWords = hasEnded(node) && !isRunning ? t('sidebar.row.ended') : null;
  const runWords =
    endedWords ??
    (isShell ? null : isRunning ? t('sidebar.row.running') : t('sidebar.row.notRunning'));
  const markTitle = status === 'ended' ? (endedWords ?? undefined) : undefined;
  const foldedWords =
    folded.count > 0
      ? [
          t('tabs.tree.folded.count', { count: folded.count }),
          foldedActivity ? t(FOLDED_ACTIVITY_WORDS[foldedActivity]) : null,
        ]
          .filter(Boolean)
          .join(t('common.listSeparator'))
      : null;
  const originText = origin ? originTextOf(origin) : null;
  const worktreeWords = worktree ? t('sidebar.row.worktree', { name: worktree }) : null;
  // Ran with `claude -p` only; listed when the person asked for those.
  const isHeadless = node.kind === 'conversation' && node.indexed?.isHeadless === true;
  const agentName = agent && providerName(agent);
  const label = [
    isShell
      ? t(node.tab?.continues ? 'tabs.terminalTab' : 'tabs.shellTab', { folder: title.place })
      : title.title,
    agentName,
    where,
    isHeadless ? t('sidebar.row.headlessWords') : null,
    worktreeWords,
    runWords,
    statusWords,
    originText,
    foldedWords,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  const folder = tildePath(
    node.kind === 'conversation' ? (node.indexed?.cwd ?? node.projectPath) : node.projectPath,
  );
  const tooltip = [title.isNamed ? title.title : null, folder, originText, terminalWords]
    .filter(Boolean)
    .join('\n');

  return (
    <TreeItem
      id={node.key}
      textValue={title.title}
      className={styles.row}
      data-key={node.key}
      data-tab={node.tab?.id}
      data-current={isCurrent || undefined}
      data-holds-current={holdsCurrent || undefined}
      data-running={isRunning || undefined}
      data-open={isOpen || undefined}
      data-renaming={isRenaming || undefined}
      aria-label={label}
      style={
        {
          '--hue': `var(--hue-${color})`,
          '--inset': `${contentStart(column)}px`,
          '--stagger': stagger,
        } as CSSProperties
      }
      onAuxClick={(event) => {
        if (event.button === 1 && node.tab) requestCloseTab(node.tab.id);
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        onMenu(node, { x: event.clientX, y: event.clientY });
      }}
    >
      <TreeItemContent>
        {lines && (
          <svg
            className={styles.lines}
            width={width}
            height={ROW_GEOMETRY.height + 1}
            viewBox={`0 -1 ${width} ${ROW_GEOMETRY.height + 1}`}
            aria-hidden="true"
            focusable="false"
          >
            <path d={lines} />
          </svg>
        )}
        {column === 1 &&
          (isShell && status !== 'starting' ? (
            <span className={styles.status} aria-hidden="true">
              <SquareTerminal />
            </span>
          ) : (
            <StatusMark status={status} title={markTitle} />
          ))}
        <span className={styles.name}>
          {agent && (
            <span className={styles.agent} title={agentName ?? undefined} aria-hidden="true">
              <ProviderIcon provider={agent} isTinted />
            </span>
          )}
          <span className={styles.title} title={tooltip} data-row-title="">
            <Marked text={title.title} query={query} />
          </span>
          {isHeadless && (
            <span className={styles.headless} aria-hidden="true">
              {t('sidebar.row.headless')}
            </span>
          )}
          {worktree && (
            <span className={styles.branch} title={worktreeWords ?? undefined} aria-hidden="true">
              <GitBranch />
            </span>
          )}
          {where && <span className={styles.where}>{where}</span>}
          {children !== undefined && (
            <Button slot="chevron" className={styles.chevron}>
              <ChevronRight className={styles.turn} aria-hidden="true" />
            </Button>
          )}
        </span>
        {/* A sub-session has no mark of its own before its title, and a shell has its glyph there:
            they say it here. */}
        {(column > 1 || (isShell && status === 'ended')) && status && (
          <StatusMark status={status} title={markTitle} />
        )}
        {foldedWords && (
          <span
            className={styles.count}
            data-activity={foldedActivity ?? undefined}
            title={foldedWords}
            aria-hidden="true"
          >
            {foldedActivity && <TabActivityMark activity={foldedActivity} />}
            {folded.count}
          </span>
        )}
        {origin && <OriginBadge origin={origin} />}
        {updatedAt !== null && <Age time={updatedAt} now={now} />}
        {/* For the pointer; the keyboard has the menu key and Shift+F10. */}
        <span className={styles.tools} aria-hidden="true">
          <span
            className={styles.tool}
            aria-hidden="true"
            data-tool="more"
            title={t('tabs.menu.more')}
            onPointerDown={(event) => event.stopPropagation()}
            onClick={(event) => {
              event.stopPropagation();
              const box = event.currentTarget.getBoundingClientRect();
              onMenu(node, { x: box.left, y: box.bottom + 2 });
            }}
          >
            <Ellipsis />
          </span>
          {node.tab && (
            <span
              className={styles.tool}
              aria-hidden="true"
              data-tool="close"
              title={t('sidebar.row.close')}
              onPointerDown={(event) => event.stopPropagation()}
              onClick={(event) => {
                event.stopPropagation();
                if (node.tab) requestCloseTab(node.tab.id);
              }}
            >
              <X />
            </span>
          )}
        </span>
      </TreeItemContent>
      {children}
    </TreeItem>
  );
}
