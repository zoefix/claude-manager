import {
  ArrowDown,
  ArrowDownUp,
  ArrowUp,
  CircleStop,
  Copy,
  CopyPlus,
  FolderOpen,
  Hash,
  ListVideo,
  ListX,
  MessageSquarePlus,
  PencilLine,
  Pin,
  PinOff,
  Play,
  RotateCcw,
  SquareTerminal,
  SquareX,
  Trash,
  X,
} from 'lucide-react';
import { Fragment, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { DesktopAppIcon } from '@/features/accounts/desktop/desktopIcon';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { hostPath } from '@/features/claudeChat/fileLinks';
import { endedSession } from '@/features/claudeChat/ownSession';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { canDo, hasDesktopApp } from '@/features/claudeChat/provider';
import { requestCloseTab, requestCloseTabs } from '@/features/claudeChat/worktree/worktreeClose';
import { useTabWorktree } from '@/features/claudeChat/worktree/worktreeStore';
import { useContinueInDesktop } from '@/features/continueInDesktop/useContinueInDesktop';
import { useLabelChanges } from '@/features/terminal/conversationLabels';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { InstanceView, Provider } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { ContextMenu } from '@/ui/ContextMenu';
import { MenuItem, MenuSeparator } from '@/ui/Menu';
import { showToast } from '@/ui/Toast';
import { useAwayFolder } from './awayFolder';
import { BulkDialogs } from './projectBulk/BulkDialogs';
import { BulkMenuItem } from './projectBulk/BulkMenuItem';
import { BulkStrip } from './projectBulk/BulkStrip';
import { useBulkMenu } from './projectBulk/useBulkMenu';
import { type ProjectBulk, useProjectBulk } from './projectBulk/useProjectBulk';
import type { MenuPoint } from './RowParts';
import { rowProvider } from './rowProvider';
import type { RowTitle } from './rowTitles';
import {
  type BulkAction,
  type ConversationAction,
  conversationGroups,
  type ProjectAction,
  projectGroups,
} from './sidebarMenuItems';
import {
  type ConversationNode,
  descendants,
  isTaskRow,
  type ProjectGroup,
  type ShellNode,
  type SidebarTree,
} from './sidebarTree';
import { startInFolder, useStartsInFolder } from './startInFolder';
import type { SidebarOpen } from './useSidebarOpen';

export type MenuRequest =
  | ({
      kind: 'row';
      node: ConversationNode | ShellNode;
      /** A plugin's `claude` runs it, which only reads, whoever took it over, until it ends. */
      isPlugins: boolean;
    } & MenuPoint)
  | ({ kind: 'project'; project: ProjectGroup } & MenuPoint);

export interface SidebarMenuProps {
  view: InstanceView;
  tree: SidebarTree;
  request: MenuRequest | null;
  /** The menu's name: the row's title. */
  name: string;
  /** Every row's title, by its key. */
  titles: ReadonlyMap<string, RowTitle>;
  active: string | null;
  opener: SidebarOpen;
  isArranged: boolean;
  isSearching: boolean;
  onClose(): void;
  onRename(key: string): void;
  onDelete(key: string): void;
  onMoveProject(key: string, by: number): void;
  onResetOrder(): void;
}

const ROW_ICONS: Record<ConversationAction, ReactNode> = {
  rename: <PencilLine />,
  pin: <Pin />,
  unpin: <PinOff />,
  continue: <Play />,
  resume: <RotateCcw />,
  continueInDesktop: <DesktopAppIcon />,
  duplicate: <CopyPlus />,
  reveal: <FolderOpen />,
  copyPath: <Copy />,
  copySession: <Hash />,
  close: <X />,
  closeWithSubSessions: <ListX />,
  closeOthers: <SquareX />,
  delete: <Trash />,
};

const PROJECT_ICONS: Record<ProjectAction, ReactNode> = {
  newConversation: <MessageSquarePlus />,
  newShell: <SquareTerminal />,
  openAll: <ListVideo />,
  stopOpening: <CircleStop />,
  closeAll: <ListX />,
  reveal: <FolderOpen />,
  copyPath: <Copy />,
  moveUp: <ArrowUp />,
  moveDown: <ArrowDown />,
  resetOrder: <ArrowDownUp />,
};

/**
 * A sidebar row's menu, at the pointer or under the row, and what opening or closing many at once
 * asks and shows on the way.
 */
export function SidebarMenu({ request, onClose, name, titles, ...props }: SidebarMenuProps) {
  const { t } = useTranslation();
  const bulk = useProjectBulk(props.view, props.tree, titles);
  return (
    <>
      <ContextMenu state={{ position: request, close: onClose }} aria-label={name}>
        {request?.kind === 'row' ? (
          <RowItems
            {...props}
            name={name}
            node={request.node}
            isPlugins={request.isPlugins}
            bulk={bulk}
          />
        ) : request?.kind === 'project' ? (
          <ProjectItems {...props} project={request.project} bulk={bulk} />
        ) : null}
      </ContextMenu>
      <BulkStrip run={bulk.run} onStop={bulk.stop} />
      <BulkDialogs
        view={props.view}
        bulk={bulk}
        titleOf={(key) => titles.get(key)?.title ?? t('sidebar.newConversation')}
      />
    </>
  );
}

function useFailed() {
  return (error: unknown) =>
    showToast({ title: describeError(toApiError(error), currentLanguage()).title, tone: 'error' });
}

function RowItems({
  view,
  tree,
  node,
  isPlugins,
  bulk,
  active,
  opener,
  name,
  onRename,
  onDelete,
}: Omit<SidebarMenuProps, 'request' | 'onClose' | 'titles'> & {
  node: ConversationNode | ShellNode;
  isPlugins: boolean;
  bulk: ProjectBulk;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const failed = useFailed();
  const changes = useLabelChanges(view.instance.id);
  const tab = node.tab;
  const worktree = useTabWorktree(tab?.id ?? '');
  const desktop = useContinueInDesktop(view);
  const hasSaid = useChatStore(
    (state) =>
      tab !== null &&
      state.chats[tab.id]?.items.some(
        (item) => item.kind === 'user' && !(tab.fork && item.id.startsWith('history-')),
      ) === true,
  );
  const session = node.kind === 'conversation' ? node.session : null;
  const indexed = node.kind === 'conversation' ? node.indexed : null;
  const openUnder = descendants(node).flatMap((child) =>
    !isTaskRow(child) && child.tab ? [child.tab] : [],
  );
  const tabCount = [...tree.byKey.values()].filter(
    (other) => !isTaskRow(other) && other.tab !== null,
  ).length;
  const provider = node.kind === 'conversation' ? rowProvider(node) : undefined;
  const cantGo = isPlugins ? t('continueInDesktop.afterPlugin') : desktop.blocked;
  const canGoAtAll =
    desktop.isSupported &&
    hasDesktopApp(provider) &&
    node.kind === 'conversation' &&
    !node.isLinuxOnly &&
    indexed?.isHeadless !== true;
  const groups = conversationGroups({
    isClaude: node.kind === 'conversation',
    isSubSession: tree.parentOf.has(node.key),
    session,
    hasTranscript: indexed !== null || hasSaid || (tab?.resume !== undefined && !tab.fork),
    isPinned: tree.pinned.some((pinned) => pinned.key === node.key),
    tab: tab === null ? null : tab.phase === 'exited' || tab.phase === 'failed' ? 'ended' : 'live',
    hasOpenSubSessions: openUnder.length > 0,
    // Its sub-sessions stay with it.
    tabCount: tabCount - openUnder.length,
    isAccountRunning: view.status.state.kind === 'running',
    isLinuxOnly: node.kind === 'conversation' && node.isLinuxOnly,
    desktop: canGoAtAll ? (cantGo === undefined ? 'ready' : 'blocked') : 'none',
    canBranch: canDo(provider, 'branch'),
    canDelete: canDo(provider, 'delete'),
  });
  const folder =
    indexed?.cwd ??
    tab?.continues?.folder ??
    (worktree?.path && tab ? hostPath(worktree.path, tab.cwd) : node.projectPath);
  const copy = (text: string, done: string) =>
    host.copyText(text).then(() => showToast({ title: done, tone: 'success' }), failed);
  const withSession = (act: (id: string) => unknown) => () => {
    if (session) void act(session);
  };
  const takeUp = () => {
    if (node.kind === 'conversation') opener.resume(node);
  };
  const run: Record<ConversationAction, () => void> = {
    rename: () => onRename(node.key),
    pin: withSession((id) => changes.pin(id, true)),
    unpin: withSession((id) => changes.pin(id, false)),
    // All three go the way a click does: whether the account can start, and where else it is open.
    continue: takeUp,
    resume: takeUp,
    continueInDesktop: () => {
      const going = (tab && endedSession(tab)) ?? session;
      if (going) desktop.start(going, name);
    },
    duplicate: () => {
      if (node.kind === 'conversation') opener.fork(node);
    },
    reveal: () => void host.revealInFinder(folder).catch(failed),
    copyPath: () => void copy(folder, t('tabs.menu.pathCopied')),
    copySession: withSession((id) => copy(id, t('tabs.menu.sessionCopied'))),
    close: () => tab && requestCloseTab(tab.id),
    closeWithSubSessions: () => {
      // The deepest first: none of them is moved up a level only to be closed.
      const under = openUnder.map((sub) => sub.id).reverse();
      requestCloseTabs(tab ? [...under, tab.id] : under);
    },
    closeOthers: () => tab && bulk.closeOthers(tab.id),
    delete: () => onDelete(node.key),
  };
  const words: Record<ConversationAction, string> = {
    rename: t('tabs.menu.rename'),
    pin: t('tabs.menu.pin'),
    unpin: t('tabs.menu.unpin'),
    continue: t('sidebar.menu.continue'),
    resume: t('tabs.menu.resume'),
    continueInDesktop: t('continueInDesktop.menu'),
    duplicate: t('tabs.menu.duplicate'),
    reveal: t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder'),
    copyPath: t('tabs.menu.copyPath'),
    copySession: t('tabs.menu.copySession'),
    close: t('tabs.menu.close'),
    closeWithSubSessions: t('subSession.closeWith'),
    closeOthers: t('tabs.menu.closeOthers'),
    delete: t('tabs.menu.delete'),
  };
  /** Why an action is greyed out, where its name does not say so. */
  const reasons: Partial<Record<ConversationAction, string>> = {
    rename: t('tabs.menu.needsStart'),
    pin: t('tabs.menu.needsStart'),
    continueInDesktop: cantGo,
    delete: t('tabs.menu.needsRunning'),
  };
  return groups.map((group, index) => (
    <Fragment key={group[0]?.action}>
      {index > 0 && <MenuSeparator />}
      {group.map(({ action, isDisabled }) => (
        <MenuItem
          key={action}
          id={action}
          icon={ROW_ICONS[action]}
          isDisabled={isDisabled}
          isDestructive={action === 'delete'}
          textValue={words[action]}
          shortcut={
            action === 'close' && tab?.id === active ? SHORTCUTS.closeTab.display : undefined
          }
          detail={isDisabled ? reasons[action] : undefined}
          onAction={run[action]}
        >
          {words[action]}
        </MenuItem>
      ))}
    </Fragment>
  ));
}

/** What a folder's menu does that is not about all of its conversations at once. */
type OneAction = Exclude<ProjectAction, BulkAction>;

const isBulk = (action: ProjectAction): action is BulkAction =>
  action === 'openAll' || action === 'stopOpening' || action === 'closeAll';

function ProjectItems({
  view,
  tree,
  project,
  bulk,
  isArranged,
  isSearching,
  onMoveProject,
  onResetOrder,
}: Omit<SidebarMenuProps, 'request' | 'onClose' | 'name' | 'titles'> & {
  project: ProjectGroup;
  bulk: ProjectBulk;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const failed = useFailed();
  const sides = useBothSides(view);
  const { slot } = view.instance;
  const position = tree.projects.findIndex((other) => other.key === project.key);
  const awayOf = useAwayFolder(view.instance.id);
  const away = project.isLinuxOnly ? awayOf(project.path) : null;
  const starts = useStartsInFolder(view, project.path);
  const all = useBulkMenu(project, bulk, away, starts.providers);
  const groups = projectGroups({
    ...all.facts,
    isLinuxOnly: project.isLinuxOnly,
    providers: starts.providers,
    position,
    total: tree.projects.length,
    isArranged,
    isSearching,
  });
  const run: Record<OneAction, (provider?: Provider) => void> = {
    newConversation: (provider) => startInFolder(sides, view, project.path, provider),
    newShell: () => sides.beforeTab(() => openTerminalTab(slot, 'shell', project.path)),
    reveal: () => void host.revealInFinder(project.path).catch(failed),
    copyPath: () =>
      void host
        .copyText(project.path)
        .then(() => showToast({ title: t('tabs.menu.pathCopied'), tone: 'success' }), failed),
    moveUp: () => onMoveProject(project.key, -1),
    moveDown: () => onMoveProject(project.key, 1),
    resetOrder: onResetOrder,
  };
  const words: Record<Exclude<OneAction, 'newConversation'>, string> = {
    newShell: t('sidebar.project.newShell'),
    reveal: t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder'),
    copyPath: t('tabs.menu.copyPath'),
    moveUp: t('sidebar.project.moveUp'),
    moveDown: t('sidebar.project.moveDown'),
    resetOrder: t('sidebar.project.resetOrder'),
  };
  const keys: Partial<Record<ProjectAction, string>> = {
    moveUp: isWindows() ? 'Alt+↑' : '⌥↑',
    moveDown: isWindows() ? 'Alt+↓' : '⌥↓',
  };
  return groups.map((group, index) => (
    <Fragment key={group[0]?.action}>
      {index > 0 && <MenuSeparator />}
      {group.map(({ action, provider, isDisabled }) => {
        const id = provider ? `${action}:${provider}` : action;
        const row = { id, isDisabled, icon: PROJECT_ICONS[action] };
        if (isBulk(action)) return <BulkMenuItem key={id} {...row} item={all.items[action]} />;
        const name =
          action === 'newConversation' ? starts.nameOf(provider ?? starts.usual) : words[action];
        return (
          <MenuItem
            key={id}
            {...row}
            {...(provider ? { icon: <ProviderIcon provider={provider} isTinted /> } : {})}
            textValue={name}
            shortcut={keys[action]}
            onAction={() => run[action](provider)}
          >
            {name}
          </MenuItem>
        );
      })}
    </Fragment>
  ));
}
