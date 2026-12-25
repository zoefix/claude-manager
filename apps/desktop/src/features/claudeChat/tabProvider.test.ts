import { afterEach, describe, expect, it, vi } from 'vitest';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost, Provider } from '@/ipc/types';
import { hasTabTerminal, noteProvider, tabProvider } from './tabProvider';
import { freshHost } from './viewer/daemonTestKit';

const CLIENT = { call: vi.fn() } as never;
const store = () => useTerminalStore.getState();
const open = (provider?: Provider) =>
  store().openTab(3, 'claude', '/work', { chat: true, ...(provider ? { provider } : {}) });
const host = (provider?: Provider): ChatHost => ({
  ...freshHost('h1', 'work'),
  ...(provider ? { provider } : {}),
});

afterEach(() => {
  store().closeAll();
  resetChatHosts();
});

describe('whose agent a tab is with', () => {
  it('is Claude unless the tab was opened with another', () => {
    expect(tabProvider(open())).toBe('claude');
    expect(tabProvider(open('codex'))).toBe('codex');
    expect(tabProvider('gone')).toBe('claude');
  });

  it('is as its host says from then on, also for a tab that thought otherwise', () => {
    const tab = open();
    holdChatHost(tab, host('codex'), CLIENT);
    expect(tabProvider(tab)).toBe('codex');
    expect(store().tabs[tab]?.provider).toBe('codex');
    const other = open('codex');
    holdChatHost(other, { ...host(), id: 'h2' }, CLIENT);
    expect(tabProvider(other)).toBe('claude');
    expect(store().tabs[other]?.provider).toBeUndefined();
  });

  it('says whether the conversation has a terminal too', () => {
    expect(hasTabTerminal(open())).toBe(true);
    expect(hasTabTerminal(open('codex'))).toBe(false);
  });

  it('is as noted for a conversation that is no tab’s, until that is taken back', () => {
    noteProvider('no-tab', 'codex');
    expect(tabProvider('no-tab')).toBe('codex');
    expect(hasTabTerminal('no-tab')).toBe(false);
    expect(tabProvider('another')).toBe('claude');
    noteProvider('no-tab', null);
    expect(tabProvider('no-tab')).toBe('claude');
    expect(hasTabTerminal('no-tab')).toBe(true);
  });

  it('is the tab’s own word where something else was noted under its key', () => {
    const tab = open();
    noteProvider(tab, 'codex');
    expect(tabProvider(tab)).toBe('claude');
    noteProvider(tab, null);
  });
});
