import { describe, expect, it } from 'vitest';
import { leadChatKey, taskChatKey } from '@/features/crew/chat/watchedChat';
import type { ChatRef } from '@/ipc/types';
import { type Kept, onScreen, sightOf } from './sight';

const chat = (session: string, instance = 'work'): ChatRef => ({ instance, session });
const watched = (session: string) => ({ viewer: { chat: chat(session) } });
const claude = (id: string, change: { resume?: string; fork?: true } = {}) => ({
  id,
  kind: 'claude' as const,
  ...change,
});

function kept(change: Partial<Kept> = {}): Kept {
  return {
    order: { 1: ['a', 'b'] },
    active: { 1: 'b' },
    tabs: { a: claude('a'), b: claude('b') },
    chats: {},
    viewers: { a: watched('chat-a'), b: watched('chat-b') },
    accounts: [{ instance: { id: 'work', slot: 1 } }],
    project: null,
    ...change,
  };
}

const at = (pathname: string, search: object = {}) => ({ pathname, search });

describe('an account’s page', () => {
  it('shows the conversation of the tab chosen there, else of the first', () => {
    const page = at('/accounts/1');
    expect(onScreen(page, kept())).toEqual({ chats: [chat('chat-b')] });
    const unchosen: Kept['active'][] = [{}, { 1: null }, { 1: 'closed' }];
    for (const active of unchosen) {
      expect(onScreen(page, kept({ active }))).toEqual({ chats: [chat('chat-a')] });
    }
  });

  it('shows what the tab holds before anything watches it', () => {
    const page = at('/accounts/1/');
    const tabs = { a: claude('a'), b: claude('b', { resume: 'taken-up' }) };
    expect(onScreen(page, kept({ tabs, viewers: {} }))).toEqual({ chats: [chat('taken-up')] });
    const chats = { b: { sessionId: 'said' } };
    expect(onScreen(page, kept({ tabs, chats, viewers: {} }))).toEqual({ chats: [chat('said')] });
  });

  it('shows no conversation in a new tab, a fork, a terminal, or with no tab at all', () => {
    const page = at('/accounts/1');
    const nothing = { chats: [] };
    expect(onScreen(page, kept({ viewers: {} }))).toEqual(nothing);
    const fork = { b: claude('b', { resume: 'original', fork: true }) };
    expect(onScreen(page, kept({ tabs: fork, viewers: {} }))).toEqual(nothing);
    const shell = { b: { id: 'b', kind: 'shell' as const } };
    expect(onScreen(page, kept({ tabs: shell }))).toEqual(nothing);
    expect(onScreen(page, kept({ order: {}, active: {} }))).toEqual(nothing);
    expect(onScreen(at('/accounts/2'), kept())).toEqual(nothing);
  });

  it('shows the conversation that goes on in a terminal there', () => {
    const continues = { provider: 'codex', session: 'beside', folder: '/work' } as const;
    const tabs = { b: { id: 'b', kind: 'shell' as const, continues } };
    const seen = onScreen(at('/accounts/1'), kept({ tabs, viewers: {} }));
    expect(seen).toEqual({ chats: [chat('beside')] });
  });

  it('is the only page a tab shows on', () => {
    for (const path of ['/', '/accounts', '/settings/general', '/team']) {
      expect(onScreen(at(path), kept())).toEqual({ chats: [] });
    }
  });
});

describe('協作’s page', () => {
  const viewers = {
    b: watched('chat-b'),
    [leadChatKey('g1')]: watched('lead'),
    [taskChatKey('t1')]: watched('task'),
  };
  const team = (search: object, change: Partial<Kept> = {}) =>
    onScreen(at('/team', search), kept({ project: 'p1', viewers, ...change }));

  it('shows its goal, with 駕駛員’s conversation and the one on a task', () => {
    expect(team({ project: 'p1', tab: 'chat', goal: 'g1', task: 't1' })).toEqual({
      chats: [chat('lead'), chat('task')],
      project: 'p1',
      goal: 'g1',
    });
  });

  it('shows the goal on screen when the address names none, or one that is gone', () => {
    expect(team({ tab: 'chat' }).goal).toBe('g1');
    expect(team({ tab: 'chat', goal: 'gone' }).goal).toBe('g1');
  });

  it('shows the goal the address names while nothing of it is watched yet, or the last still is', () => {
    expect(team({ tab: 'chat', goal: 'g2' }, { viewers: {} }).goal).toBe('g2');
    const both = { ...viewers, [leadChatKey('g2')]: watched('next') };
    expect(team({ tab: 'chat', goal: 'g2' }, { viewers: both }).goal).toBe('g2');
    expect(team({ tab: 'chat', goal: 'g1' }, { viewers: both }).goal).toBe('g1');
  });

  it('shows all of the project where no goal is', () => {
    const alone = { chats: [], project: 'p1' };
    expect(team({ tab: 'lineup', goal: 'g1' }, { viewers: {} })).toEqual(alone);
    expect(team({ tab: 'chat', goal: 'new' }, { viewers: {} })).toEqual(alone);
    expect(team({}, { viewers: {} })).toEqual(alone);
  });
});

describe('what the daemon is told', () => {
  it('is the window’s label alone when it is not in front', () => {
    expect(sightOf('main', null)).toEqual({ window: 'main' });
  });

  it('is that it is in front, whatever page it shows', () => {
    expect(sightOf('main', { chats: [] })).toEqual({ window: 'main', isFront: true });
  });

  it('names the conversations, the project and the goal', () => {
    expect(sightOf('main', { chats: [chat('a')], project: 'p1', goal: 'g1' })).toEqual({
      window: 'main',
      isFront: true,
      chats: [chat('a')],
      project: 'p1',
      goal: 'g1',
    });
  });

  it('names a conversation once, and no more than the daemon takes', () => {
    const many = Array.from({ length: 20 }, (_, index) => chat(`c${index}`));
    const { chats } = sightOf('main', { chats: [chat('c0'), chat('C0'), ...many] });
    expect(chats).toEqual(many.slice(0, 16));
  });
});
