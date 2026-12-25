// The title of every row of the sidebar's tree, from what the open tabs' chats say, the daemon's
// index, and the person's own titles. Pure: the hook around it reads the stores. The daemon names
// a phone's list by the same rules (`crates/cm-remote/src/api/list/rules/title.rs`).
import type { SessionLink } from '@/features/claudeChat/subSession/subSessionStore';
import { chooseTitle, titleSources } from '@/features/terminal/conversationLabel';
import { indexedFor } from '@/features/terminal/conversationLabels';
import type { ConversationLabel, IndexedConversation } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isTaskRow, type SidebarTree } from './sidebarTree';

export interface RowTitle {
  title: string;
  /** The title says what it is about, rather than where it works. */
  isNamed: boolean;
  /** The person gave it in this app. */
  isCustom: boolean;
  /** What it would go by without the person's title, for renaming. */
  automatic: string;
  /** Where it works: its worktree or folder. */
  place: string;
}

/** What an open tab's chat says of its conversation. */
export interface ChatFacts {
  session: string | null;
  said: string | null;
  wasPasted: boolean;
  cli: { title: string; isCustom: boolean } | null;
}

/** The words a title may need, in the person's language. */
export interface RowTitleWords {
  pasted: string;
  thisComputer: string;
  newConversation: string;
  shell: string;
  /** Of a tab in which a conversation goes on as a terminal; its row stands under that one's. */
  terminal: string;
}

export interface RowTitleInputs {
  /** By tab id. */
  factsByTab: ReadonlyMap<string, ChatFacts | undefined>;
  /** Every conversation the daemon indexed, shown or not. */
  indexedBySession: ReadonlyMap<string, IndexedConversation>;
  /** The person's own titles and pins, by session. */
  labels: ReadonlyMap<string, ConversationLabel>;
  /** The title each sub-session was started with, by tab. */
  givenTitles: Readonly<Record<string, string>>;
  /** Sub-session links, by the sub-session's session. */
  links: Readonly<Record<string, Pick<SessionLink, 'title'>>>;
  isHere(path: string): boolean;
  words: RowTitleWords;
}

export function rowTitles(tree: SidebarTree, inputs: RowTitleInputs): Map<string, RowTitle> {
  const { factsByTab, indexedBySession, labels, givenTitles, links, isHere, words } = inputs;
  const result = new Map<string, RowTitle>();
  for (const node of tree.byKey.values()) {
    if (isTaskRow(node)) continue;
    const place =
      node.kind === 'conversation' && node.indexed?.worktree
        ? node.indexed.worktree
        : isHere(node.projectPath)
          ? words.thisComputer
          : baseName(node.projectPath);
    if (node.kind === 'shell') {
      const title = node.tab.continues ? words.terminal : words.shell;
      result.set(node.key, { title, isNamed: false, isCustom: false, automatic: title, place });
      continue;
    }
    // A second tab of a conversation is still that conversation.
    const indexed =
      node.indexed ?? indexedFor(node.tab, node.session, (id) => indexedBySession.get(id));
    const sources = titleSources({
      custom: node.session && labels.get(node.session)?.title,
      chat: node.tab ? factsByTab.get(node.tab.id) : undefined,
      indexed,
      tabTitle: node.tab && givenTitles[node.tab.id],
      linkTitle: node.session && links[node.session]?.title,
    });
    const named = chooseTitle(sources, words.pasted);
    const automatic = chooseTitle({ ...sources, custom: null }, words.pasted);
    // One a tab takes up was talked in, also while the list is still being read; a copy was not.
    const isTakenUp = node.tab?.resume !== undefined && node.tab.fork !== true;
    const fallback = indexed || isTakenUp ? place : words.newConversation;
    result.set(node.key, {
      title: named ?? fallback,
      isNamed: named !== null,
      isCustom: sources.custom !== null,
      automatic: automatic ?? fallback,
      place,
    });
  }
  return result;
}
