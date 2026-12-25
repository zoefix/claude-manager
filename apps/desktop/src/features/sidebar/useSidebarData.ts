// Everything the sidebar shows of one account, read from the daemon's index and the stores the
// open tabs keep, and put together as a tree with a title for every row.
import { useCallback, useDeferredValue, useEffect, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { pinRanks, sessionOf } from '@/features/terminal/conversationLabels';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { isThisComputer } from '@/features/workspace/thisComputer';
import { useConnection } from '@/ipc/DaemonProvider';
import { useConversationIndex, useConversationLabels, useFolders } from '@/ipc/queries';
import type {
  ConversationIndex,
  ConversationLabel,
  IndexedConversation,
  InstanceView,
} from '@/ipc/types';
import { useHeldOrder } from './heldOrder';
import { type ProjectName, projectNames } from './projectPaths';
import { type ChatFacts, type RowTitle, rowTitles } from './rowTitles';
import { type SearchResult, searchTree } from './searchedTree';
import { useShowHeadless, useSidebarStore } from './sidebarStore';
import { buildSidebarTree, isTaskRow, type OpenTab, type SidebarTree } from './sidebarTree';
import { useChatTaskRefs } from './useChatTaskRefs';

/**
 * The conversations the list shows: those that only ran headless (`claude -p` — scripts, the
 * tasks other accounts hand out) only when asked, unless a tab holds one.
 */
export function visibleConversations(
  conversations: readonly IndexedConversation[],
  tabs: readonly OpenTab[],
  showHeadless: boolean,
): readonly IndexedConversation[] {
  if (showHeadless || !conversations.some((item) => item.isHeadless)) return conversations;
  const held = new Set(tabs.flatMap(({ session }) => (session ? [session] : [])));
  return conversations.filter((item) => !item.isHeadless || held.has(item.session));
}

export interface SidebarData {
  /** Everything, for actions and counts, in the order the list has. */
  tree: SidebarTree;
  /** That order waits for the person to leave the list: it has changed since. */
  isHeld: boolean;
  /** What the search leaves. */
  shown: SidebarTree;
  query: string;
  /** What the query finds as it is typed now, which `shown` may not have followed yet. */
  search(): SearchResult;
  titles: ReadonlyMap<string, RowTitle>;
  names: ReadonlyMap<string, ProjectName>;
  labels: ReadonlyMap<string, ConversationLabel>;
  index: ConversationIndex | null;
  isLoading: boolean;
  isFailed: boolean;
  refetch(): void;
  /** The row on screen: its tab's conversation. */
  current: string | null;
  isThisComputer(path: string): boolean;
  /** Whether the account has anything to list at all. */
  isEmpty: boolean;
  /** Conversations that ran headless are listed too. */
  showHeadless: boolean;
  /** How many conversations that ran headless are left out now. */
  hiddenHeadless: number;
}

/** Changes that come together are read once. */
const REFRESH_DELAY_MS = 400;
const NO_TABS: readonly string[] = [];
const NO_LABELS: readonly ConversationLabel[] = [];

export function useSidebarData(view: InstanceView): SidebarData {
  const { t } = useTranslation();
  const { id: instance, slot } = view.instance;
  const ids = useTerminalStore((state) => state.order[slot] ?? NO_TABS);
  const tabs = useTerminalStore(useShallow((state) => ids.flatMap((id) => state.tabs[id] ?? [])));
  const active = useTerminalStore((state) => state.active[slot] ?? null);
  // Only what a title or the tree is made from: the rest of a chat changes at every token.
  const chatFacts = useChatStore(
    useShallow((state) =>
      tabs.map((tab) => {
        const chat = state.chats[tab.id];
        const session = sessionOf(tab, chat);
        const cli = chat?.cliTitle?.session === session ? chat?.cliTitle : null;
        const fact: ChatFacts = {
          session,
          said: chat?.title ?? null,
          wasPasted: chat?.isTitlePasted === true,
          cli: cli ? { title: cli.title, isCustom: cli.isCustom } : null,
        };
        // One string per tab, which compares by value however the chat changes.
        return JSON.stringify(fact);
      }),
    ),
  );
  const facts = useMemo(
    () => chatFacts.map((packed) => JSON.parse(packed) as ChatFacts),
    [chatFacts],
  );
  const links = useSubSessionStore((state) => state.links);
  const givenTitles = useSubSessionStore((state) => state.titles);
  const indexQuery = useConversationIndex(instance);
  const index = indexQuery.data?.instance === instance ? indexQuery.data : null;
  const labelList = useConversationLabels(instance).data?.labels ?? NO_LABELS;
  const chatTabs = useMemo(
    () => tabs.flatMap((tab) => (tab.kind === 'claude' ? [tab.id] : [])),
    [tabs],
  );
  const chatTasks = useChatTaskRefs(instance, chatTabs);
  const { data: folders } = useFolders();
  const query = useSidebarStore((state) => state.query[instance] ?? '');
  const showHeadless = useShowHeadless(instance);
  const isRunning = view.status.state.kind === 'running';

  // Starting or stopping changes where the list comes from and what is open; a tab that comes to
  // hold a conversation, or closes, has just written one the list may not know yet; a daemon that
  // was away may have missed telling of changes.
  const { refetch } = indexQuery;
  const held = facts.map((fact) => fact.session ?? '').join('\n');
  const isConnected = useConnection().connection === 'connected';
  // biome-ignore lint/correctness/useExhaustiveDependencies: read again when any of these changes
  useEffect(() => {
    if (!isConnected) return;
    const timer = window.setTimeout(() => void refetch(), REFRESH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [isRunning, held, isConnected, refetch]);

  const labels = useMemo(
    () => new Map(labelList.map((label) => [label.session, label])),
    [labelList],
  );

  const { latest, hiddenHeadless } = useMemo(() => {
    const open: OpenTab[] = tabs.map((tab, index) => ({
      tab,
      session: tab.kind === 'claude' ? (facts[index]?.session ?? null) : null,
    }));
    const linked = new Map(Object.entries(links).map(([child, link]) => [child, link.parent]));
    const all = index?.conversations ?? [];
    const conversations = visibleConversations(all, open, showHeadless);
    const latest = buildSidebarTree({
      tabs: open,
      conversations,
      projects: index?.projects ?? [],
      links: linked,
      pins: pinRanks(labelList),
      chatTasks,
    });
    return { latest, hiddenHeadless: all.length - conversations.length };
  }, [tabs, facts, links, index, labelList, showHeadless, chatTasks]);
  const { tree, isHeld } = useHeldOrder(latest, index);

  const isHere = useMemo(() => (path: string) => isThisComputer(path, folders), [folders]);

  const titles = useMemo(
    () =>
      rowTitles(tree, {
        factsByTab: new Map(tabs.map((tab, index) => [tab.id, facts[index]])),
        indexedBySession: new Map(
          (index?.conversations ?? []).map((conversation) => [conversation.session, conversation]),
        ),
        labels,
        givenTitles,
        links,
        isHere,
        words: {
          pasted: t('tabs.pastedContent'),
          thisComputer: t('tabs.thisComputer'),
          newConversation: t('sidebar.newConversation'),
          shell: t('sidebar.shell'),
          terminal: t('chat.paneTerminal'),
        },
      }),
    [tree, tabs, facts, index, labels, givenTitles, links, isHere, t],
  );

  const names = useMemo(
    () => projectNames(tree.projects.map((project) => project.path)),
    [tree.projects],
  );

  const search = useCallback(
    (wanted: string) =>
      searchTree(tree, wanted, {
        titles,
        names,
        isThisComputer: isHere,
        thisComputer: t('tabs.thisComputer'),
      }),
    [tree, titles, names, isHere, t],
  );
  // Typing stays quick: the list follows the query when it has the time.
  const searched = useDeferredValue(query);
  const shown = useMemo(() => search(searched).shown, [search, searched]);

  const current = useMemo(() => {
    if (!active) return null;
    for (const node of tree.byKey.values()) {
      if (!isTaskRow(node) && node.tab?.id === active) return node.key;
    }
    return null;
  }, [tree, active]);

  return {
    tree,
    isHeld,
    shown,
    query,
    search: () => search(query),
    titles,
    names,
    labels,
    index,
    isLoading: indexQuery.isPending,
    isFailed: indexQuery.isError && !index,
    refetch: () => void refetch(),
    current,
    isThisComputer: isHere,
    // Hidden ones still need the list, for the switch that shows them.
    isEmpty: tree.byKey.size === 0 && hiddenHeadless === 0,
    showHeadless,
    hiddenHeadless,
  };
}
