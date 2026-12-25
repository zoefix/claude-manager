// The sidebar's rules, which the daemon follows to give the phones the same list
// (`crates/cm-remote/src/api/list/rules/`): each case's `expected` in
// `crates/cm-daemon/src/remote/list/sidebar_cases.json` is what these rules make of it, and the
// daemon's tests check theirs against it. `CM_WRITE_SIDEBAR_CASES=1` writes it; otherwise this
// checks it is current.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync, writeFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { pinRanks } from '@/features/terminal/conversationLabels';
import type {
  ConversationLabel,
  DesktopRunningTask,
  IndexedConversation,
  IndexedProject,
} from '@/ipc/types';
import { refsOfRunning, sessionTasksKey } from './chatTaskRows';
import { projectKey, projectNames } from './projectPaths';
import { rowTitles } from './rowTitles';
import { buildSidebarTree } from './sidebarTree';
import { visibleConversations } from './useSidebarData';

// Vitest runs in the app's folder.
// @ts-expect-error
const CASES = resolve(process.cwd(), '../../crates/cm-daemon/src/remote/list/sidebar_cases.json');
// @ts-expect-error
const isWriting = process.env.CM_WRITE_SIDEBAR_CASES === '1';

interface Expected {
  pinned: string[];
  projects: {
    path: string;
    name: string;
    hint: string | null;
    isThisComputer: boolean;
    isLinuxOnly: boolean;
    roots: string[];
  }[];
  /** Each row with rows under it: its key, then theirs in order. */
  children: Record<string, string[]>;
  titles: Record<string, { title: string; isCustom: boolean; automatic: string }>;
  hiddenBackground: number;
}

interface SidebarCase {
  name: string;
  showBackground: boolean;
  projects: IndexedProject[];
  conversations: IndexedConversation[];
  labels: ConversationLabel[];
  /** The accounts' own folders (「這臺電腦」). */
  workspaces: string[];
  tasks: Record<string, DesktopRunningTask[]>;
  expected?: Expected;
}

interface CaseFile {
  words: { pasted: string; thisComputer: string };
  cases: SidebarCase[];
}

function expectedOf(item: SidebarCase, words: CaseFile['words']): Expected {
  const conversations = visibleConversations(item.conversations, [], item.showBackground);
  const tree = buildSidebarTree({
    tabs: [],
    conversations,
    projects: item.projects,
    links: new Map(),
    pins: pinRanks(item.labels),
    chatTasks: new Map(
      Object.entries(item.tasks).map(([session, tasks]) => [
        sessionTasksKey(session),
        refsOfRunning(tasks),
      ]),
    ),
  });
  const isHere = (path: string) =>
    item.workspaces.some((folder) => projectKey(folder) === projectKey(path));
  const titles = rowTitles(tree, {
    factsByTab: new Map(),
    indexedBySession: new Map(item.conversations.map((indexed) => [indexed.session, indexed])),
    labels: new Map(item.labels.map((label) => [label.session, label])),
    givenTitles: {},
    links: {},
    isHere,
    words: { ...words, newConversation: 'NEW_CONVERSATION', shell: 'SHELL', terminal: 'TERMINAL' },
  });
  const names = projectNames(tree.projects.map((project) => project.path));
  const children: Expected['children'] = {};
  const titled: Expected['titles'] = {};
  for (const node of tree.byKey.values()) {
    if (node.children.length > 0) children[node.key] = node.children.map((child) => child.key);
    const title = titles.get(node.key);
    if (node.kind !== 'conversation' || !title) continue;
    titled[node.key] = { title: title.title, isCustom: title.isCustom, automatic: title.automatic };
  }
  return {
    pinned: tree.pinned.map((node) => node.key),
    projects: tree.projects.map((project) => ({
      path: project.path,
      name: names.get(project.path)?.name ?? project.path,
      hint: names.get(project.path)?.hint ?? null,
      isThisComputer: isHere(project.path),
      isLinuxOnly: project.isLinuxOnly,
      roots: project.roots.map((node) => node.key),
    })),
    children,
    titles: titled,
    hiddenBackground: item.conversations.length - conversations.length,
  };
}

const file = JSON.parse(readFileSync(CASES, 'utf8')) as CaseFile;

describe('the sidebar cases the daemon checks its list against', () => {
  it.runIf(isWriting)('are written', () => {
    const cases = file.cases.map(({ expected: _old, ...item }) => ({
      ...item,
      expected: expectedOf(item, file.words),
    }));
    writeFileSync(CASES, `${JSON.stringify({ ...file, cases }, null, 2)}\n`);
  });

  it('have names of their own', () => {
    const names = file.cases.map((item) => item.name);
    expect(new Set(names).size).toBe(names.length);
  });

  for (const item of file.cases) {
    it.skipIf(isWriting)(item.name, () => {
      expect(expectedOf(item, file.words)).toEqual(item.expected);
    });
  }
});
