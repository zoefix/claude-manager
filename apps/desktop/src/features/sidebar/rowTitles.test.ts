import { describe, expect, it } from 'vitest';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { IndexedConversation } from '@/ipc/types';
import { type ChatFacts, rowTitles } from './rowTitles';
import { buildSidebarTree, type OpenTab, tabKey } from './sidebarTree';

const APP = '/Users/me/Developer/app';
const ORIGINAL = '00000000-0000-4000-8000-000000000001';
const STAND_IN = '00000000-0000-4000-8000-000000000002';

function conversation(patch: Partial<IndexedConversation> = {}): IndexedConversation {
  return {
    session: ORIGINAL,
    project: APP,
    cwd: APP,
    isTitleCustom: false,
    isPasteOnly: false,
    updatedAt: '2026-11-17T12:00:00.000Z',
    isOpen: false,
    isHeadless: false,
    ...patch,
  };
}

function tab(patch: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: 'tab',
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

function titlesOf(
  conversations: readonly IndexedConversation[],
  open: OpenTab,
  facts?: Partial<ChatFacts>,
) {
  const tree = buildSidebarTree({
    tabs: [open],
    conversations,
    projects: [],
    links: new Map(),
    pins: new Map(),
  });
  const chat = { session: open.session, said: null, wasPasted: false, cli: null, ...facts };
  return rowTitles(tree, {
    factsByTab: new Map([[open.tab.id, chat]]),
    indexedBySession: new Map(conversations.map((each) => [each.session, each])),
    labels: new Map(),
    givenTitles: {},
    links: {},
    isHere: () => false,
    words: {
      pasted: '貼上的內容',
      thisComputer: '這臺電腦',
      newConversation: '新對話',
      shell: 'Shell',
      terminal: '終端機',
    },
  });
}

describe('the title of a terminal', () => {
  const titleOf = (patch: Partial<TerminalTab>) =>
    titlesOf([], { tab: tab({ kind: 'shell', chat: false, ...patch }), session: null }).get(
      tabKey('tab'),
    );

  it('is Shell, or 終端機 for one a conversation goes on in, with its project’s folder', () => {
    const continues = { provider: 'codex', session: ORIGINAL, folder: `${APP}/tree` } as const;
    expect(titleOf({})).toMatchObject({ title: 'Shell', place: 'app' });
    expect(titleOf({ continues })).toMatchObject({ title: '終端機', place: 'app' });
  });
});

describe('the title of a copy nothing was said in yet', () => {
  const copy = tab({ resume: ORIGINAL, fork: true });

  it.each([
    ['its title', conversation({ title: '首頁載入速度', prompt: '首頁要 3 秒' }), '首頁載入速度'],
    ['its first message', conversation({ prompt: '首頁要 3 秒' }), '首頁要 3 秒'],
  ])('is the original’s, as when it was made: %s', (_, original, title) => {
    // Put back after the app came back, it has no session; later one the list does not know.
    const back = titlesOf([original], { tab: copy, session: null });
    expect(back.get(tabKey('tab'))).toMatchObject({ title, isNamed: true });
    expect(titlesOf([original], { tab: copy, session: STAND_IN }).get(STAND_IN)?.title).toBe(title);
    expect(back.get(ORIGINAL)?.title).toBe(title);
  });

  it('leaves a new conversation called one', () => {
    const titles = titlesOf([conversation({ title: '首頁載入速度' })], {
      tab: tab(),
      session: null,
    });
    expect(titles.get(tabKey('tab'))).toMatchObject({ title: '新對話', isNamed: false });
  });
});

describe('the title of a conversation without one', () => {
  const open = { tab: tab({ resume: ORIGINAL }), session: ORIGINAL };
  const facts = { said: '那先拆成兩步' };

  it('is its first message, not the first in the pages its chat has read', () => {
    const titles = titlesOf([conversation({ prompt: '付款流程太亂了' })], open, facts);
    expect(titles.get(ORIGINAL)?.title).toBe('付款流程太亂了');
  });

  it('is the chat’s while the list has none', () => {
    expect(titlesOf([conversation()], open, facts).get(ORIGINAL)?.title).toBe('那先拆成兩步');
    expect(titlesOf([], open, facts).get(ORIGINAL)?.title).toBe('那先拆成兩步');
  });
});

describe('the title of a tab’s conversation the list does not have, as before it is read', () => {
  const titleOf = (patch: Partial<TerminalTab>) => {
    const open = { tab: tab(patch), session: STAND_IN };
    return titlesOf([], open).get(STAND_IN);
  };

  it('is its folder for one taken up again, as when the app comes back', () => {
    expect(titleOf({ resume: STAND_IN })).toMatchObject({ title: 'app', isNamed: false });
  });

  it('is 新對話 for one nothing was said in: a new one, or a copy', () => {
    expect(titleOf({ newSession: STAND_IN })?.title).toBe('新對話');
    expect(titleOf({ resume: ORIGINAL, fork: true })?.title).toBe('新對話');
  });
});
