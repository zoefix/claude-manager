import { History, Info, PanelLeftClose, Pin } from 'lucide-react';
import { type ReactNode, useMemo, useRef } from 'react';
import {
  type Key,
  Tree,
  TreeHeader,
  TreeItem,
  TreeItemContent,
  TreeSection,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { CONVERSATION_WIDTHS } from '@/app/uiPreferences';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { CONVERSATION_LIST_ATTRIBUTE } from '@/features/terminal/listFocus';
import { NewTabMenu } from '@/features/terminal/NewTabMenu';
import { focusPanelToggle } from '@/features/terminal/PanelToggle';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { guidesOf } from '@/features/terminal/treeGuides';
import type { ConversationPanel as PanelState } from '@/features/terminal/useConversationPanel';
import { noteFolder, noteTabOnScreen, useCurrentFolder } from '@/features/workspace/currentFolder';
import { thisComputerOf } from '@/features/workspace/thisComputer';
import { useFolders, useInstances } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { isMac, isWindows } from '@/lib/platform';
import { useNow } from '@/lib/useFormat';
import { EdgeResizer } from '@/ui/EdgeResizer';
import { IconButton } from '@/ui/IconButton';
import { useAtList } from './atList';
import { useAwayFolder } from './awayFolder';
import styles from './ConversationSidebar.module.css';
import { currentProjectKey, useOpenedInSight } from './currentProject';
import { foldedRows } from './foldedRows';
import { ListFilterMenu } from './ListFilterMenu';
import { ProjectRow } from './ProjectRow';
import type { MenuPoint } from './RowParts';
import { RenameOver } from './SidebarDialogs';
import type { MenuRequest } from './SidebarMenu';
import { guideTree, NodeRow, type RowContext } from './SidebarNodes';
import rowStyles from './SidebarRow.module.css';
import { SidebarSearch } from './SidebarSearch';
import { ListEmpty, ListFailed, ListNote, ListSkeleton } from './SidebarStates';
import { sidebarRow } from './sidebarDom';
import { firstPage, moreKey, nextPage, pageOf } from './sidebarFilter';
import { setQuery, setShowHeadless, showMore, useSidebarStore } from './sidebarStore';
import {
  type ConversationNode,
  descendants,
  isLiveTab,
  isTaskRow,
  type ProjectGroup,
  projectRowKey,
  type ShellNode,
  type SidebarNode,
} from './sidebarTree';
import { startInFolder } from './startInFolder';
import { useBackgroundRuns } from './useBackgroundRuns';
import { useCurrentInSight } from './useCurrentInSight';
import { useProjectDrag } from './useProjectDrag';
import type { ProjectOrder } from './useProjectOrder';
import { useRowFocus } from './useRowFocus';
import type { SidebarData } from './useSidebarData';
import { useSidebarExpansion } from './useSidebarExpansion';
import { sidebarKeyHandler, useOverlayFocus, useReveal } from './useSidebarKeys';
import type { SidebarOpen } from './useSidebarOpen';

const MORE_PREFIX = 'more:';
const NO_MORE: Readonly<Record<string, number>> = {};
/** The tree tells of a press on the row on screen too; its selection state's own switch. */
const PRESSED_AGAIN = { allowDuplicateSelectionEvents: true };

export interface ConversationSidebarProps {
  id: string;
  view: InstanceView;
  panel: PanelState;
  data: SidebarData;
  opener: SidebarOpen;
  onMenu(request: MenuRequest): void;
  /** The row whose title is being edited in place. */
  renaming: string | null;
  onRenameEnd(): void;
  /** Opens the conversation closed last again; null while there is none. */
  reopen: (() => void) | null;
  projectOrder: ProjectOrder;
  /** After a row was chosen: a list floating over a narrow card goes away. */
  onPicked(): void;
}

/**
 * A row stays in sight past the first page while it is on screen or runs: in a tab, in the
 * background for a phone or a plugin (`runs`, by session), or somewhere else.
 */
function keepsInSight(
  node: SidebarNode,
  current: string | null,
  runs: ReadonlyMap<string, unknown>,
): boolean {
  if (node.key === current) return true;
  if (isTaskRow(node)) return false;
  if (node.tab && isLiveTab(node.tab)) return true;
  if (node.kind === 'conversation') {
    if (node.indexed?.isOpen || (node.session && runs.has(node.session))) return true;
  }
  return node.children.some((child) => keepsInSight(child, current, runs));
}

/**
 * Every conversation of the account, as Claude Desktop lists them: the pinned ones first, then
 * each project folder with its conversations, the newest first, their sub-sessions and tasks
 * nested under them. Open conversations run; the rest wait, quieter, until chosen. A search
 * narrows all of them; projects fold, and move by dragging.
 */
export function ConversationSidebar({
  id,
  view,
  panel,
  data,
  opener,
  onMenu,
  renaming,
  onRenameEnd,
  reopen,
  projectOrder,
  onPicked,
}: ConversationSidebarProps) {
  const { t } = useTranslation();
  const { id: account, slot, color } = view.instance;
  const sides = useBothSides(view);
  const { isOverlay } = panel;
  const list = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const now = useNow();
  const { data: instances } = useInstances();
  const runs = useBackgroundRuns(account);
  const seen = useSidebarStore((state) => state.seen[account]);
  const more = useSidebarStore((state) => state.more[account] ?? NO_MORE);
  const { tree, shown, query, titles, names, current, index } = data;
  const isSearching = query.trim() !== '';
  const expansion = useSidebarExpansion(account, tree, current, query);
  const currentFolder = useCurrentFolder(view);
  const { data: folders } = useFolders();
  const awayOf = useAwayFolder(account);
  const thisComputer = thisComputerOf(folders, account)?.path ?? null;
  const currentProject = currentProjectKey(currentFolder, tree, current, thisComputer);

  const projects = useMemo(
    () => projectOrder.arranged(shown.projects),
    [projectOrder, shown.projects],
  );

  const pinnedWhere = (project: string, path: string) => {
    if (data.isThisComputer(path)) return t('tabs.thisComputer');
    const group = tree.projects.find((candidate) => candidate.key === project);
    return names.get(group?.path ?? path)?.name ?? path;
  };

  const drag = useProjectDrag({
    list,
    scroller,
    order: projectOrder.order,
    onMove: projectOrder.arrange,
    classes: { ghost: styles.ghost ?? '', line: styles.dropLine ?? '' },
  });

  const moveProject = (key: string, by: number) => {
    projectOrder.move(key, by);
    // The row moved under the keyboard; it keeps it.
    setTimeout(() => sidebarRow(list.current, projectRowKey(key))?.focus(), 0);
  };

  const pick = (key: Key) => {
    const name = String(key);
    if (name.startsWith(MORE_PREFIX)) {
      const project = name.slice(MORE_PREFIX.length);
      const key = moreKey(project, isSearching);
      const limit = more[key] ?? firstPage(isSearching);
      const roots = projects.find((candidate) => candidate.key === project)?.roots ?? [];
      const { hidden } = pageOf(roots, limit, (node) => keepsInSight(node, current, runs));
      showMore(account, key, nextPage(limit, hidden, isSearching));
      return;
    }
    if (name.startsWith('project:')) {
      const project = projects.find((candidate) => projectRowKey(candidate.key) === name);
      if (!project || drag.justDragged(project.key)) return;
      noteFolder(slot, project.path);
      expansion.toggleProject(project.key);
      return;
    }
    const node = tree.byKey.get(name);
    if (!node) return;
    // One that comes on screen makes its folder the current one by itself.
    const holder = isTaskRow(node) ? node.holder : node;
    if (holder.key === current) noteTabOnScreen(slot);
    opener.open(node);
    onPicked();
  };

  /** The first row found for what the search says now, as the list shows them. */
  const firstFound = () => data.search().first(projectOrder.arranged, expansion.isOpen);

  /** Return in the search opens it, and the keyboard goes along, as with ⌘1–9 there. */
  const openFirstFound = () => {
    const key = firstFound();
    const node = key === null ? undefined : tree.byKey.get(key);
    if (!node) return;
    const row = sidebarRow(list.current, node.key);
    if (row) row.focus();
    else search.current?.blur();
    pick(node.key);
    const shown = useTerminalStore.getState().active[slot];
    if (shown && !isTaskRow(node) && node.tab?.id === shown) requestTerminalFocus(shown);
  };

  /** A project folded or unfolded by its arrow or the ← → keys is chosen as by a click. */
  const onExpandedChange = (keys: Set<Key>) => {
    const toggled = projects.find(
      ({ key }) => keys.has(projectRowKey(key)) !== expansion.isProjectOpen(key),
    );
    if (toggled) noteFolder(slot, toggled.path);
    expansion.onExpandedChange(keys);
  };

  useOverlayFocus(list, isOverlay);
  useAtList(scroller);
  useRowFocus(scroller, tree);
  useOpenedInSight({ slot, tree, current, expansion });
  useCurrentInSight(list, scroller, slot, data);
  useReveal(list, account);

  const close = () => {
    panel.dismiss();
    focusPanelToggle();
  };

  const openRowMenu = (node: ConversationNode | ShellNode, point: MenuPoint) => {
    const run = node.kind === 'conversation' ? runs.get(node.session ?? '') : undefined;
    onMenu({ kind: 'row', node, isPlugins: (run?.fromPlugin ?? null) !== null, ...point });
  };

  const onKeyDownCapture = sidebarKeyHandler({
    tree,
    search,
    scroller,
    isSearching,
    isOverlay,
    onMenu,
    onRowMenu: openRowMenu,
    onPick: pick,
    moveProject,
    close,
  });

  const context: RowContext = {
    account,
    has: view.instance,
    color,
    query,
    now,
    current,
    titles,
    seen,
    instances,
    renaming,
    checking: opener.checking,
    runs,
    isOpen: expansion.isOpen,
    onMenu: (node, point) => {
      sidebarRow(list.current, node.key)?.focus();
      openRowMenu(node, point);
    },
  };
  const rows = (nodes: readonly SidebarNode[], where: (node: SidebarNode) => string | null) => {
    const guides = guidesOf(guideTree(nodes), expansion.isOpen);
    return nodes.map((node, index) => (
      <NodeRow
        key={node.key}
        node={node}
        guides={guides}
        where={where(node)}
        stagger={Math.min(index, 16)}
        context={context}
      />
    ));
  };

  const disabledKeys = [
    ...projects.map((project) => projectRowKey(project.key)),
    ...projects.map((project) => `${MORE_PREFIX}${project.key}`),
  ];

  const renderProject = (project: ProjectGroup, position: number): ReactNode => {
    const isOpen = expansion.isProjectOpen(project.key);
    // Many matches are paged too, so a short query never lays out every row at once.
    const base = firstPage(isSearching);
    const limit = more[moreKey(project.key, isSearching)] ?? base;
    const page = pageOf(project.roots, limit, (node) => keepsInSight(node, current, runs));
    const name = names.get(project.path) ?? { name: project.path, hint: null };
    const allNodes = project.roots.flatMap((node) => [node, ...descendants(node)]);
    const holdsCurrent = !isOpen && allNodes.some((node) => node.key === current);
    const canShowLess = page.hidden === 0 && limit > base && project.roots.length > base;
    return (
      <ProjectRow
        key={project.key}
        id={projectRowKey(project.key)}
        view={view}
        project={project}
        away={project.isLinuxOnly ? awayOf(project.path) : null}
        name={name}
        isThisComputer={data.isThisComputer(project.path)}
        isCurrentFolder={project.key === currentProject}
        isOpen={isOpen}
        isFirst={position === 0}
        count={project.roots.length}
        folded={foldedRows(allNodes, runs)}
        color={color}
        query={query}
        holdsCurrent={holdsCurrent}
        stagger={Math.min(position, 16)}
        onNew={() => {
          startInFolder(sides, view, project.path);
          onPicked();
        }}
        onMenu={(point) => {
          sidebarRow(list.current, projectRowKey(project.key))?.focus();
          onMenu({ kind: 'project', project, ...point });
        }}
        onDragStart={(event) => {
          if (!isSearching) drag.onPointerDown(project.key, event);
        }}
      >
        {rows(page.shown, () => null)}
        {(page.hidden > 0 || canShowLess) && (
          <TreeItem
            id={`${MORE_PREFIX}${project.key}`}
            textValue={page.hidden > 0 ? t('sidebar.more.show') : t('sidebar.more.less')}
            className={`${rowStyles.row} ${rowStyles.more}`}
            data-key={`${MORE_PREFIX}${project.key}`}
          >
            <TreeItemContent>
              {page.hidden > 0
                ? t('sidebar.more.showCount', { count: page.hidden })
                : t('sidebar.more.less')}
            </TreeItemContent>
          </TreeItem>
        )}
      </ProjectRow>
    );
  };

  const renamingNode = renaming ? tree.byKey.get(renaming) : undefined;
  const renamingTitle = renaming ? titles.get(renaming) : undefined;
  const hasPinned = shown.pinned.length > 0;
  const hasRows = hasPinned || projects.length > 0;

  return (
    <nav
      id={id}
      className={styles.panel}
      data-overlay={isOverlay || undefined}
      aria-label={t('tabs.list')}
      onPointerDownCapture={(event) => {
        // On a Mac, Control-click is a right-click: it opens the menu and leaves the row alone.
        if (event.ctrlKey && event.button === 0 && isMac()) event.stopPropagation();
      }}
      onKeyDownCapture={onKeyDownCapture}
    >
      <div className={styles.header}>
        {isOverlay && (
          <IconButton
            label={t('tabs.hidePanel')}
            icon={<PanelLeftClose />}
            size="small"
            onPress={close}
          />
        )}
        <h2 className={styles.heading}>{t('tabs.heading')}</h2>
        <NewTabMenu view={view} reopen={reopen} />
      </div>
      <div className={styles.searchRow}>
        <SidebarSearch
          ref={search}
          value={query}
          onChange={(value) => setQuery(account, value)}
          onLeave={() => {
            // Onto what was found, not the folder it is in, which the next Return would fold.
            const key = firstFound();
            const found = key === null ? null : sidebarRow(list.current, key);
            (found ?? list.current?.querySelector<HTMLElement>('[role="row"][data-key]'))?.focus();
          }}
          onOpen={openFirstFound}
        />
        <ListFilterMenu
          account={view.instance}
          showHeadless={data.showHeadless}
          hiddenHeadless={data.hiddenHeadless}
        />
      </div>
      <div ref={scroller} className={styles.scroller}>
        {index?.source === 'saved' && !isSearching && (
          <ListNote icon={<History aria-hidden="true" />}>{t('sidebar.note.saved')}</ListNote>
        )}
        {data.isLoading && !hasRows ? (
          <ListSkeleton />
        ) : data.isFailed && !hasRows ? (
          <ListFailed onRetry={data.refetch} />
        ) : !hasRows ? (
          <ListEmpty
            query={query.trim()}
            hiddenHeadless={data.hiddenHeadless}
            onShowHeadless={() => setShowHeadless(account, true)}
          />
        ) : (
          <Tree
            ref={list}
            {...{ [CONVERSATION_LIST_ATTRIBUTE]: '' }}
            {...PRESSED_AGAIN}
            aria-label={t('tabs.list')}
            className={styles.list}
            selectionMode="single"
            selectionBehavior="toggle"
            disallowEmptySelection
            selectedKeys={current ? [current] : []}
            disabledKeys={disabledKeys}
            disabledBehavior="selection"
            onSelectionChange={(keys) => {
              if (keys === 'all') return;
              const [key] = keys;
              if (key !== undefined) pick(key);
            }}
            onAction={pick}
            expandedKeys={expansion.expandedKeys}
            onExpandedChange={onExpandedChange}
          >
            {hasPinned && (
              <TreeSection id="pinned" className={styles.section} data-section="pinned">
                <TreeHeader className={styles.sectionHeading}>
                  <Pin className={styles.pinGlyph} aria-hidden="true" />
                  {t('sidebar.section.pinned')}
                </TreeHeader>
                {rows(shown.pinned, (node) =>
                  isTaskRow(node) ? null : pinnedWhere(node.project, node.projectPath),
                )}
              </TreeSection>
            )}
            {projects.length > 0 && (
              <TreeSection id="projects" className={styles.section} data-section="projects">
                {hasPinned && (
                  <TreeHeader className={styles.sectionHeading}>
                    {t('sidebar.section.projects')}
                  </TreeHeader>
                )}
                {projects.map(renderProject)}
              </TreeSection>
            )}
          </Tree>
        )}
        {index?.isPartial && !isSearching && (
          <ListNote icon={<Info aria-hidden="true" />}>
            {t('sidebar.note.partial', { count: index.conversations.length })}
          </ListNote>
        )}
      </div>
      {renamingNode?.kind === 'conversation' && renamingNode.session && renamingTitle && (
        <RenameOver
          key={renamingNode.key}
          list={list.current}
          rowKey={renamingNode.key}
          session={renamingNode.session}
          title={renamingTitle}
          instance={account}
          onEnd={onRenameEnd}
        />
      )}
      <div className="visually-hidden" role="status" aria-live="polite">
        {projectOrder.announcement}
      </div>
      {!isOverlay && (
        <EdgeResizer
          className={styles.edge}
          size={panel.size}
          limits={CONVERSATION_WIDTHS}
          controls={id}
          isResizing={panel.isResizing}
          words={{
            name: t('tabs.resizePanel'),
            hint: t('tabs.resizePanelHint'),
            keys: t(isWindows() ? 'tabs.windows.resizePanelKeys' : 'tabs.resizePanelKeys'),
            value: (size) =>
              size.collapsed
                ? t('nav.sidebarHidden')
                : t('nav.sidebarWidth', { width: size.width }),
          }}
          onPreview={panel.preview}
          onChange={panel.change}
          onHiddenByKey={focusPanelToggle}
        />
      )}
    </nav>
  );
}
