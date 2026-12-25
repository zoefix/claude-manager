import { type CSSProperties, type ReactNode, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { missingDisk } from '@/features/accounts/accountStatus';
import { isCopyBlocked, isCopyRestrictedError } from '@/features/accounts/copyRestriction';
import { ForkQuestion } from '@/features/claudeChat/branch/ForkQuestion';
import { ChatPaneSwitch } from '@/features/claudeChat/ChatPaneSwitch';
import { InUseDialog } from '@/features/claudeChat/history/InUseDialog';
import { TasksButton } from '@/features/claudeChat/tasks/TasksButton';
import { CloseWorktreeDialog } from '@/features/claudeChat/worktree/CloseWorktreeDialog';
import { useWorktreeToasts } from '@/features/claudeChat/worktree/useWorktreeToasts';
import { MoveStrip } from '@/features/continueInDesktop/MoveStrip';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { PhoneTerminalChip } from '@/features/phoneRemote/PhoneTerminalChip';
import { ConversationSidebar } from '@/features/sidebar/ConversationSidebar';
import { rowProvider } from '@/features/sidebar/rowProvider';
import { CantStartDialog } from '@/features/sidebar/SidebarDialogs';
import { type MenuRequest, SidebarMenu } from '@/features/sidebar/SidebarMenu';
import { setQuery, useSidebarStore } from '@/features/sidebar/sidebarStore';
import { descendants, hasRow, type SidebarNode } from '@/features/sidebar/sidebarTree';
import { useProjectOrder } from '@/features/sidebar/useProjectOrder';
import { type SidebarData, useSidebarData } from '@/features/sidebar/useSidebarData';
import { useSidebarOpen } from '@/features/sidebar/useSidebarOpen';
import { useLinkSync, useSeenTracking, useTabOrderSync } from '@/features/sidebar/useSidebarSync';
import { BootChecklist } from '@/features/workspace/BootChecklist';
import { WorkspaceEmpty } from '@/features/workspace/WorkspaceEmpty';
import { usePreferences } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFolded } from '@/lib/useFolded';
import { useResolvedTheme } from '@/lib/useResolvedTheme';
import { BackgroundSessions } from './BackgroundSessions';
import { BesideSwitch } from './BesideSwitch';
import { CliSessionsButton } from './CliSessionsButton';
import { ConversationHeading } from './ConversationHeading';
import { DeleteConversationDialog } from './DeleteConversationDialog';
import { HeldChatsDevMenu } from './HeldChatsDevMenu';
import { useEngineRefusal } from './hostRefusal';
import { NewTabMenu } from './NewTabMenu';
import { PanelToggle } from './PanelToggle';
import { TabContent } from './TabContent';
import styles from './TerminalArea.module.css';
import { useTerminalStore } from './terminalStore';
import { useConversationPanel } from './useConversationPanel';
import { useReopenClosed } from './useReopenClosed';
import { useScreenChange } from './useScreenChange';

const NO_TABS: string[] = [];

/** What steps back to its mark where the bar is short of room for the title, first to last. */
const BAR_FOLDS = ['agent', 'panes'];

interface TerminalAreaProps {
  view: InstanceView;
  findBar?: ReactNode;
}

/**
 * The opaque card of an account's sessions: the list of its conversations and shells on the
 * left, the one on screen beside it under a bar with its name and its tools. Menus and dialogs
 * sit at the card's end.
 */
export function TerminalArea({ view, findBar }: TerminalAreaProps) {
  const { t } = useTranslation();
  const { id: account, slot } = view.instance;
  const card = useRef<HTMLElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const folded = useFolded(bar, BAR_FOLDS);
  const panelId = useId();
  const headingId = useId();
  const ids = useTerminalStore((state) => state.order[slot] ?? NO_TABS);
  const tabs = useTerminalStore(useShallow((state) => ids.flatMap((id) => state.tabs[id] ?? [])));
  const active = useTerminalStore((state) => state.active[slot] ?? null);
  const { data: preferences } = usePreferences();
  const appTheme = useResolvedTheme();
  const panel = useConversationPanel(card);
  const sidebar = useSidebarData(view);
  const projectOrder = useProjectOrder(account, sidebar.tree, (project) =>
    sidebar.isThisComputer(project.path)
      ? t('tabs.thisComputer')
      : (sidebar.names.get(project.path)?.name ?? project.path),
  );
  // As the list shows it: folders where the person put them.
  const tree = { ...sidebar.tree, projects: projectOrder.arranged(sidebar.tree.projects) };
  // Kept up while the list is put away too.
  useSeenTracking(account, sidebar.index, sidebar.tree, sidebar.current);
  useLinkSync(account, sidebar.tree);
  useTabOrderSync(slot, tree);
  const [menu, setMenu] = useState<MenuRequest | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const terminalTheme = preferences?.terminal.theme ?? 'system';
  // The card takes the terminal's scheme, so its list stays legible beside a dark terminal.
  const scheme = terminalTheme === 'light' || terminalTheme === 'dark' ? terminalTheme : appTheme;
  const { state } = view.status;
  const activeTab = tabs.find((tab) => tab.id === active) ?? tabs[0];
  // While the list is read the first time it holds its place, so the card does not jump.
  const hasList = !sidebar.isEmpty || sidebar.isLoading || sidebar.isFailed;
  const isListShown = hasList && panel.isShown;
  const isBeside = isListShown && !panel.isOverlay;
  const deletingNode = deleting ? (sidebar.tree.byKey.get(deleting) ?? null) : null;
  useWorktreeToasts();

  // Asked to show a project from elsewhere (the start screen's 「查看全部」): the list comes out,
  // over a narrow card too.
  const reveal = useSidebarStore((state) => state.reveal);
  const isRevealHere = reveal?.account === account;
  // biome-ignore lint/correctness/useExhaustiveDependencies: once per request
  useEffect(() => {
    if (isRevealHere && !panel.isShown) panel.toggle();
  }, [reveal]);

  useScreenChange(slot, ({ isNew, isAfterClose }) => {
    // A floating list has done its part once a conversation came up; one closed in it has not.
    if (isNew || !isAfterClose) panel.dismiss();
    // Left out by a search, one just opened would seem not to have opened: the search ends.
    if (isNew && sidebar.current && !hasRow(sidebar.shown, sidebar.current)) setQuery(account, '');
  });

  const opener = useSidebarOpen(view);
  const reopen = useReopenClosed(slot, sidebar, opener);
  // Waiting for a sign-in, it has neither a conversation nor a terminal to show.
  const isRefused = useEngineRefusal(activeTab ?? null) !== null;

  return (
    <section
      ref={card}
      className={styles.card}
      style={
        {
          colorScheme: scheme,
          '--conversations': isBeside ? `${panel.size.width}px` : '0px',
        } as CSSProperties
      }
      data-resizing={panel.isResizing || undefined}
      aria-label={t('terminal.region')}
    >
      {isListShown && (
        <ConversationSidebar
          id={panelId}
          view={view}
          panel={panel}
          data={sidebar}
          opener={opener}
          onMenu={setMenu}
          renaming={renaming}
          onRenameEnd={() => setRenaming(null)}
          reopen={reopen}
          projectOrder={projectOrder}
          onPicked={() => {
            if (panel.isOverlay) panel.dismiss();
          }}
        />
      )}
      {isListShown && panel.isOverlay && (
        <div className={styles.scrim} aria-hidden="true" onPointerDown={panel.dismiss} />
      )}
      <div ref={bar} className={styles.bar} data-folded={folded || undefined}>
        {hasList && (
          <PanelToggle
            slot={slot}
            active={activeTab?.id ?? null}
            controls={panelId}
            isShown={isListShown}
            onPress={panel.toggle}
          />
        )}
        {!isListShown && <NewTabMenu view={view} reopen={reopen} />}
        {activeTab ? (
          <ConversationHeading id={headingId} tab={activeTab} />
        ) : (
          <span className={styles.spacer} />
        )}
        <div className={styles.trailing}>
          {activeTab?.chat && !isRefused && <PhoneTerminalChip tabId={activeTab.id} />}
          {activeTab?.chat && !isRefused && <TasksButton tabId={activeTab.id} />}
          {activeTab?.chat && !isRefused && <ChatPaneSwitch tabId={activeTab.id} />}
          {activeTab && !isRefused && <BesideSwitch tab={activeTab} />}
          <CliSessionsButton view={view} />
          <HeldChatsDevMenu />
        </div>
      </div>
      {activeTab ? (
        <section key={activeTab.id} className={styles.panel} aria-labelledby={headingId}>
          <TabContent tab={activeTab} view={view} />
        </section>
      ) : (
        <div className={styles.empty}>
          {state.kind === 'starting' ? (
            <BootChecklist view={view} />
          ) : (
            <div className={styles.emptyStack}>
              {/* The workspace's own notice already says why a blocked copy, or an account whose
                  disk is missing, can't start. */}
              {state.kind === 'failed' &&
                !missingDisk(view.status) &&
                !(isCopyBlocked(view.status) && isCopyRestrictedError(state.error)) && (
                  <ErrorNotice
                    error={state.error}
                    instanceId={view.instance.id}
                    title={t('overview.fixTitle', { name: view.instance.name })}
                  />
                )}
              <WorkspaceEmpty view={view} />
            </div>
          )}
        </div>
      )}
      <MoveStrip view={view} tab={activeTab ?? null} />
      <BackgroundSessions view={view} />
      {findBar}
      <SidebarMenu
        view={view}
        tree={tree}
        request={menu}
        name={menuName(menu, sidebar, t('tabs.list'))}
        titles={sidebar.titles}
        active={activeTab?.id ?? null}
        opener={opener}
        isArranged={sidebar.index?.isArranged === true}
        isSearching={sidebar.query.trim() !== ''}
        onClose={() => setMenu(null)}
        onRename={(key) => {
          // A list folded away over a narrow card comes out to show the field.
          if (!panel.isShown) panel.toggle();
          setRenaming(key);
        }}
        onDelete={setDeleting}
        onMoveProject={projectOrder.move}
        onResetOrder={projectOrder.reset}
      />
      {deletingNode?.kind === 'conversation' && deletingNode.session && (
        <DeleteConversationDialog
          view={view}
          tab={deletingNode.tab}
          isInWorktree={deletingNode.indexed?.worktree !== undefined}
          title={sidebar.titles.get(deletingNode.key)?.title ?? ''}
          session={deletingNode.session}
          provider={rowProvider(deletingNode)}
          subSessions={
            descendants(deletingNode).filter((node) => node.kind === 'conversation').length
          }
          onOpenChange={(isOpen) => {
            if (!isOpen) setDeleting(null);
          }}
        />
      )}
      <CantStartDialog view={view} isOpen={opener.isBlocked} onClose={opener.dismissBlocked} />
      <InUseDialog
        places={opener.places}
        onFork={opener.forkInstead}
        onTakeOver={opener.takeOver}
        onDismiss={opener.dismissPlaces}
      />
      <ForkQuestion
        isOpen={opener.isForkAsked}
        onOpenChange={(isOpen) => {
          if (!isOpen) opener.dismissFork();
        }}
        onConfirm={opener.confirmFork}
      />
      <CloseWorktreeDialog slot={slot} />
    </section>
  );
}

/** The menu's name: the title of the row it is for. */
function menuName(menu: MenuRequest | null, sidebar: SidebarData, fallback: string): string {
  if (!menu) return fallback;
  if (menu.kind === 'project') return sidebar.names.get(menu.project.path)?.name ?? fallback;
  return sidebar.titles.get((menu.node as SidebarNode).key)?.title ?? fallback;
}
