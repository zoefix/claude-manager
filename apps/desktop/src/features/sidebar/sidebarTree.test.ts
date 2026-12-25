import { describe, expect, it } from 'vitest';
import { saidProvider } from '@/features/claudeChat/provider';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { IndexedConversation, IndexedProject } from '@/ipc/types';
import { rowProvider } from './rowProvider';
import { filterTree, firstFound, firstPage, moreKey, nextPage, pageOf } from './sidebarFilter';
import {
  buildSidebarTree,
  descendants,
  hasRow,
  projectRowKey,
  type SidebarNode,
  type SidebarTree,
  type TreeInputs,
  tabsInOrder,
} from './sidebarTree';
import { visibleConversations } from './useSidebarData';

const APP = '/Users/me/Developer/app';
const SITE = '/Users/me/Developer/site';
const id = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const at = (hoursAgo: number) => new Date(Date.UTC(2026, 10, 17, 12) - hoursAgo * 3_600_000);

function conversation(
  n: number,
  patch: Partial<IndexedConversation> & { hoursAgo?: number } = {},
): IndexedConversation {
  const { hoursAgo = n, ...rest } = patch;
  return {
    session: id(n),
    project: APP,
    cwd: APP,
    isTitleCustom: false,
    isPasteOnly: false,
    createdAt: at(hoursAgo + 1).toISOString(),
    updatedAt: at(hoursAgo).toISOString(),
    isOpen: false,
    isHeadless: false,
    prompt: `prompt ${n}`,
    ...rest,
  };
}

function project(path: string, hoursAgo: number, extra: Partial<IndexedProject> = {}) {
  return {
    path,
    isLinuxOnly: false,
    updatedAt: at(hoursAgo).toISOString(),
    conversations: 1,
    ...extra,
  };
}

function tab(name: string, patch: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: name,
    slot: 1,
    kind: 'claude',
    cwd: APP,
    chat: true,
    title: 'app',
    phase: 'ready',
    exitCode: null,
    endedByStop: false,
    error: null,
    ...patch,
  };
}

function build(patch: Partial<TreeInputs>): SidebarTree {
  return buildSidebarTree({
    tabs: [],
    conversations: [],
    projects: [],
    links: new Map(),
    pins: new Map(),
    ...patch,
  });
}

const keys = (nodes: readonly SidebarNode[]) => nodes.map((node) => node.key);

describe('the sidebar tree', () => {
  it('groups conversations by project in the daemon’s order, newest first in each', () => {
    const tree = build({
      conversations: [
        conversation(3),
        conversation(1, { project: SITE, cwd: SITE }),
        conversation(2),
      ],
      projects: [project(SITE, 1), project(APP, 2)],
    });
    expect(tree.projects.map((group) => group.path)).toEqual([SITE, APP]);
    expect(keys(tree.projects[1]?.roots ?? [])).toEqual([id(2), id(3)]);
  });

  it('marks open conversations with their tab, and puts tabs the index has not seen first', () => {
    const tree = build({
      tabs: [
        { tab: tab('new'), session: null },
        { tab: tab('held'), session: id(2) },
        { tab: tab('shell', { kind: 'shell', chat: false }), session: null },
      ],
      conversations: [conversation(1), conversation(2)],
      projects: [project(APP, 1)],
    });
    const roots = tree.projects[0]?.roots ?? [];
    expect(keys(roots)).toEqual(['tab:new', 'tab:shell', id(1), id(2)]);
    const held = tree.byKey.get(id(2));
    expect(held?.kind === 'conversation' && held.tab?.id).toBe('held');
    expect(tabsInOrder(tree)).toEqual(['new', 'shell', 'held']);
  });

  it('gives a conversation open in two tabs to the one that runs, wherever it is', () => {
    const tree = build({
      tabs: [
        { tab: tab('ended', { phase: 'exited' }), session: id(1) },
        { tab: tab('running'), session: id(1) },
      ],
      conversations: [conversation(1)],
      projects: [project(APP, 1)],
    });
    const held = tree.byKey.get(id(1));
    expect(held?.kind === 'conversation' && held.tab?.id).toBe('running');
    expect(tree.byKey.has('tab:ended')).toBe(true);
  });

  it('gives a second tab of the same conversation a row of its own', () => {
    const tree = build({
      tabs: [
        { tab: tab('a'), session: id(1) },
        { tab: tab('b'), session: id(1) },
      ],
      conversations: [conversation(1)],
      projects: [project(APP, 1)],
    });
    expect(keys(tree.projects[0]?.roots ?? [])).toEqual(['tab:b', id(1)]);
  });

  it('keeps its order when that order is written back to two ended tabs of one conversation', () => {
    const tabs = new Map(
      ['b', 'other', 'a'].map((name) => [
        name,
        {
          tab: tab(name, { phase: name === 'other' ? 'ready' : 'exited' }),
          session: name === 'other' ? id(2) : id(1),
        },
      ]),
    );
    const inOrder = (names: readonly string[]) =>
      build({
        tabs: names.flatMap((name) => tabs.get(name) ?? []),
        conversations: [conversation(1), conversation(2)],
        projects: [project(APP, 1)],
      });
    const first = tabsInOrder(inOrder(['b', 'other', 'a']));
    const again = inOrder(first);
    expect(tabsInOrder(again)).toEqual(first);
    const held = again.byKey.get(id(1));
    expect(held?.kind === 'conversation' && held.tab?.id).toBe('a');
    expect(tabsInOrder(inOrder(['a', 'other', 'b']))).toEqual(first);
  });

  it('nests sub-sessions by the app’s links, its own winning over the daemon’s, at any depth', () => {
    const tree = build({
      conversations: [
        conversation(1),
        conversation(2, { parent: id(9) }),
        conversation(3, { parent: id(2) }),
        conversation(4, { project: SITE, cwd: SITE }),
      ],
      projects: [project(APP, 1), project(SITE, 4)],
      links: new Map([
        [id(2), id(1)],
        [id(4), id(3)],
      ]),
    });
    expect(keys(tree.projects[0]?.roots ?? [])).toEqual([id(1)]);
    const root = tree.byKey.get(id(1));
    expect(root && keys(descendants(root))).toEqual([id(2), id(3), id(4)]);
    // Its folder has nothing left at the top, so it is not listed.
    expect(tree.projects.map((group) => group.path)).toEqual([APP]);
  });

  it('nests a tab under the tab it was started from', () => {
    const tree = build({
      tabs: [
        { tab: tab('parent'), session: id(1) },
        { tab: tab('child', { parent: 'parent' }), session: null },
      ],
      conversations: [conversation(1)],
      projects: [project(APP, 1)],
    });
    expect(keys(tree.byKey.get(id(1))?.children ?? [])).toEqual(['tab:child']);
  });

  it.each([
    ['claude', 'codex'],
    ['codex', 'claude'],
  ] as const)('nests one with another agent, its tab open or not: %s to %s', (from, to) => {
    const own = saidProvider(from);
    const other = saidProvider(to);
    const tree = build({
      tabs: [
        { tab: tab('parent', own), session: id(1) },
        { tab: tab('child', { ...other, parent: 'parent' }), session: id(2) },
      ],
      conversations: [
        conversation(1, own),
        conversation(2, other),
        conversation(3, { ...other, parent: id(1) }),
        conversation(4, other),
      ],
      projects: [project(APP, 1)],
      links: new Map([[id(4), id(1)]]),
    });
    const under = tree.byKey.get(id(1))?.children ?? [];
    expect(keys(under).sort()).toEqual([id(2), id(3), id(4)]);
    const whose = under.map((node) => (node.kind === 'conversation' ? rowProvider(node) : null));
    expect(whose).toEqual([to, to, to]);
  });

  it('puts a terminal under the conversation that goes on in it, its chat open or not', () => {
    const continues = { provider: 'codex', session: id(1), folder: APP } as const;
    const terminal = {
      tab: tab('terminal', { kind: 'shell', chat: false, continues }),
      session: null,
    };
    const listed = { conversations: [conversation(1)], projects: [project(APP, 1)] };
    const open = build({ ...listed, tabs: [{ tab: tab('chat'), session: id(1) }, terminal] });
    expect(keys(open.projects[0]?.roots ?? [])).toEqual([id(1)]);
    expect(open.parentOf.get('tab:terminal')).toBe(id(1));
    expect(tabsInOrder(open)).toEqual(['chat', 'terminal']);
    const closed = build({ ...listed, tabs: [terminal] });
    expect(closed.parentOf.get('tab:terminal')).toBe(id(1));
    // A conversation the list does not have yet: a row of its own.
    const unknown = build({ tabs: [terminal] });
    expect(keys(unknown.projects[0]?.roots ?? [])).toEqual(['tab:terminal']);
  });

  it('keeps a sub-session under the conversation it came from once that one’s tab is closed', () => {
    const nested = {
      conversations: [
        conversation(1),
        conversation(2, { parent: id(1) }),
        conversation(3, { parent: id(2) }),
      ],
      projects: [project(APP, 1)],
    };
    // The middle one closed: what was under its tab moved up under the first.
    const tree = build({
      ...nested,
      tabs: [
        { tab: tab('first'), session: id(1) },
        { tab: tab('last', { parent: 'first' }), session: id(3) },
      ],
    });
    expect(tree.parentOf.get(id(3))).toBe(id(2));
    expect(tree.parentOf.get(id(2))).toBe(id(1));
    // A tab under another conversation than the one its session came from stays where it is.
    const moved = build({
      ...nested,
      conversations: [...nested.conversations, conversation(4)],
      tabs: [
        { tab: tab('other'), session: id(4) },
        { tab: tab('last', { parent: 'other' }), session: id(3) },
      ],
    });
    expect(moved.parentOf.get(id(3))).toBe(id(4));
  });

  it('never makes a loop of links', () => {
    const tree = build({
      conversations: [conversation(1), conversation(2)],
      projects: [project(APP, 1)],
      links: new Map([
        [id(1), id(2)],
        [id(2), id(1)],
      ]),
    });
    const all = [...tree.byKey.values()];
    expect(all.every((node) => !descendants(node).includes(node))).toBe(true);
    expect(tree.projects[0]?.roots).toHaveLength(1);
  });

  it('takes pinned conversations from every project to the top, in the order they were pinned', () => {
    const tree = build({
      conversations: [
        conversation(1),
        conversation(2, { project: SITE, cwd: SITE }),
        conversation(3, { parent: id(1) }),
      ],
      projects: [project(APP, 1), project(SITE, 2)],
      pins: new Map([
        [id(2), 0],
        [id(1), 1],
        [id(3), 2],
      ]),
    });
    expect(keys(tree.pinned)).toEqual([id(2), id(1)]);
    // A sub-session stays with its parent, pinned or not.
    expect(keys(tree.pinned[1]?.children ?? [])).toEqual([id(3)]);
    expect(tree.projects).toEqual([]);
  });

  it('puts folders only open tabs know of first, then follows an order given in its place', () => {
    const tree = build({
      tabs: [{ tab: tab('new', { cwd: '/Users/me/fresh' }), session: null }],
      conversations: [conversation(1), conversation(2, { project: SITE, cwd: SITE })],
      projects: [project(APP, 1), project(SITE, 2)],
      order: [SITE, APP],
    });
    expect(tree.projects.map((group) => group.path)).toEqual(['/Users/me/fresh', SITE, APP]);
  });

  it('knows which conversations live only in Linux', () => {
    const tree = build({
      conversations: [conversation(1, { project: '/home/claude/x', cwd: '/home/claude/x' })],
      projects: [project('/home/claude/x', 1, { isLinuxOnly: true })],
    });
    const node = tree.byKey.get(id(1));
    expect(node?.kind === 'conversation' && node.isLinuxOnly).toBe(true);
    expect(tree.projects[0]?.isLinuxOnly).toBe(true);
  });
});

describe('narrowing the tree', () => {
  const tree = build({
    conversations: [
      conversation(1, { prompt: 'fix login' }),
      conversation(2, { parent: id(1), prompt: 'write tests' }),
      conversation(3, { prompt: 'dark mode' }),
      conversation(4, { project: SITE, cwd: SITE, prompt: 'rss' }),
    ],
    projects: [project(APP, 1), project(SITE, 4)],
  });
  const prompt = (node: SidebarNode) =>
    node.kind === 'conversation' ? (node.indexed?.prompt ?? '') : '';

  it('keeps what matches and what it hangs under', () => {
    const found = filterTree(
      tree,
      (node) => prompt(node).includes('tests'),
      () => false,
    );
    expect(found.projects.map((group) => group.path)).toEqual([APP]);
    expect(keys(found.projects[0]?.roots ?? [])).toEqual([id(1)]);
    expect(keys(found.projects[0]?.roots[0]?.children ?? [])).toEqual([id(2)]);
  });

  it('keeps a whole project found by its name', () => {
    const found = filterTree(
      tree,
      () => false,
      (group) => group.path === SITE,
    );
    expect(found.projects.map((group) => group.path)).toEqual([SITE]);
    expect(hasRow(found, id(4))).toBe(true);
    expect(hasRow(found, id(1))).toBe(false);
  });

  it('names the first row that was found, not one kept for what is under it', () => {
    const first = (
      matches: (node: SidebarNode) => boolean,
      projectMatches: (group: { path: string }) => boolean = () => false,
    ) => firstFound(filterTree(tree, matches, projectMatches), matches, projectMatches);
    expect(first((node) => prompt(node).includes('tests'))).toBe(id(2));
    expect(first((node) => prompt(node).includes('dark'))).toBe(id(3));
    expect(
      first(
        () => false,
        (group) => group.path === SITE,
      ),
    ).toBe(id(4));
    expect(first(() => false)).toBeNull();
  });

  it('passes over what is folded away, and what is out of sight under a row', () => {
    const first = (...closed: string[]) =>
      firstFound(
        tree,
        (node) => node.key !== id(1),
        () => false,
        (key) => !closed.includes(key),
      );
    expect(first()).toBe(id(2));
    expect(first(id(1))).toBe(id(3));
    expect(first(projectRowKey(APP))).toBe(id(4));
    expect(first(projectRowKey(APP), projectRowKey(SITE))).toBeNull();
  });

  it('shows the first page, and later rows that have to stay in sight', () => {
    const roots = tree.projects[0]?.roots ?? [];
    expect(pageOf(roots, 1, () => false)).toEqual({ shown: [roots[0]], hidden: 1 });
    expect(pageOf(roots, 1, (node) => node.key === id(3)).hidden).toBe(0);
    expect(pageOf(roots, 5, () => false).hidden).toBe(0);
  });
});

describe('pages of rows', () => {
  it('start larger while searching, and grow until none is left out', () => {
    expect(firstPage(false)).toBe(8);
    expect(firstPage(true)).toBe(25);
    expect(nextPage(8, 42, false)).toBe(28);
    // Nothing left out, though the page is shorter than the list: the rest stay in sight anyway.
    expect(nextPage(28, 0, false)).toBe(8);
    expect(nextPage(45, 0, true)).toBe(25);
  });

  it('keep what a search opened apart from the list without one', () => {
    expect(moreKey('/app', false)).toBe('/app');
    expect(moreKey('/app', true)).not.toBe('/app');
  });
});

describe('conversations that ran headless', () => {
  const all = [
    conversation(1),
    conversation(2, { isHeadless: true }),
    conversation(3, { isHeadless: true }),
  ];

  it('are left out unless asked for, or held by a tab', () => {
    const sessions = (list: readonly { session: string }[]) => list.map((item) => item.session);
    expect(sessions(visibleConversations(all, [], false))).toEqual([id(1)]);
    expect(sessions(visibleConversations(all, [{ tab: tab('t'), session: id(3) }], false))).toEqual(
      [id(1), id(3)],
    );
    expect(visibleConversations(all, [], true)).toBe(all);
  });
});
