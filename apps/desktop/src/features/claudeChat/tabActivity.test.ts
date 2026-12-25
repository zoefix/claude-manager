import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { type ChatItem, type ChatState, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { patchChat, showChat } from './chatTestKit';
import { tabActivityOf, useTabActivity } from './tabActivity';
import type { BackgroundTask, TaskState } from './tasks/taskModel';

const ACTIVE: ChatState = { ...INITIAL_CHAT, phase: 'active', pane: 'chat' };
const RUNNING: ChatState = { ...ACTIVE, isRunning: true };
const CARD: ChatItem = {
  kind: 'request',
  id: 'request-1',
  request: 'permission',
  tool: 'Bash',
  input: {},
  canRemember: false,
  state: 'pending',
  summary: '',
  suggestions: [],
};

const tasks = (...states: TaskState[]) =>
  states.map((state, index) => ({ id: String(index), state }) as BackgroundTask);

describe('tabActivityOf', () => {
  it('says nothing for a tab whose chat is not up', () => {
    expect(tabActivityOf(undefined)).toBeNull();
    expect(tabActivityOf({ ...RUNNING, phase: 'waiting' })).toBeNull();
    expect(tabActivityOf(ACTIVE)).toBeNull();
  });

  it('puts a waiting card, then work, then an unseen end first', () => {
    expect(tabActivityOf({ ...RUNNING, items: [CARD] })).toBe('waiting');
    expect(tabActivityOf(RUNNING)).toBe('working');
    expect(tabActivityOf({ ...ACTIVE, awaitingTurn: true })).toBe('working');
    expect(tabActivityOf({ ...ACTIVE, hasUnseenEnd: true })).toBe('unseen');
    // An end not yet seen waits behind a card the next turn shows.
    expect(tabActivityOf({ ...RUNNING, hasUnseenEnd: true, items: [CARD] })).toBe('waiting');
  });

  it('counts Claude waiting in the terminal as waiting for the person', () => {
    const attention = { reason: 'question' as const, message: '' };
    expect(tabActivityOf({ ...RUNNING, attention })).toBe('waiting');
  });

  it('counts what the CLI asks before it begins, with no chat up yet', () => {
    const startPrompt = { title: 'Is this a project you created or one you trust?' };
    expect(tabActivityOf({ ...INITIAL_CHAT, startPrompt })).toBe('waiting');
    expect(tabActivityOf(INITIAL_CHAT)).toBeNull();
  });

  it('no longer waits once the card is answered', () => {
    expect(tabActivityOf({ ...RUNNING, items: [{ ...CARD, state: 'moved' }] })).toBe('working');
  });

  it('does not wait for what was asked in passing', () => {
    const asked: ChatItem = { ...CARD, request: 'question', isInPassing: true };
    expect(tabActivityOf({ ...RUNNING, items: [asked] })).toBe('working');
    expect(tabActivityOf({ ...ACTIVE, items: [asked] })).toBeNull();
    expect(tabActivityOf({ ...ACTIVE, hasUnseenEnd: true, items: [asked] })).toBe('unseen');
    expect(tabActivityOf({ ...RUNNING, items: [asked, CARD] })).toBe('waiting');
  });

  it('tells a conversation whose background tasks still run from an idle one', () => {
    expect(tabActivityOf({ ...ACTIVE, tasks: tasks('done', 'running') })).toBe('tasks');
    expect(tabActivityOf({ ...ACTIVE, tasks: tasks('done', 'failed', 'stopped') })).toBeNull();
    expect(tabActivityOf({ ...ACTIVE, phase: 'unavailable', tasks: tasks('running') })).toBeNull();
  });

  it('puts all else before background tasks, which may run for days', () => {
    const busy = { ...RUNNING, tasks: tasks('running') };
    expect(tabActivityOf({ ...busy, items: [CARD] })).toBe('waiting');
    expect(tabActivityOf(busy)).toBe('working');
    expect(tabActivityOf({ ...busy, isRunning: false, hasUnseenEnd: true })).toBe('unseen');
  });
});

describe('useTabActivity', () => {
  let tabIds: string[] = [];

  function openTab(): string {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
    tabIds.push(tabId);
    showChat(tabId);
    return tabId;
  }

  afterEach(() => {
    for (const tabId of tabIds) {
      useChatStore.getState().remove(tabId);
      useTerminalStore.getState().closeTab(tabId);
    }
    tabIds = [];
  });

  it('shows the unseen end on a tab that is not selected', () => {
    const background = openTab();
    const selected = openTab();
    useTerminalStore.getState().activateTab(1, selected);
    for (const tabId of [background, selected]) patchChat(tabId, { hasUnseenEnd: true });
    const marks = renderHook(() => [useTabActivity(background), useTabActivity(selected)]);
    expect(marks.result.current).toEqual(['unseen', null]);
  });

  it('shows background tasks on the selected tab too, whose end is no news', () => {
    const tabId = openTab();
    useTerminalStore.getState().activateTab(1, tabId);
    const mark = renderHook(() => useTabActivity(tabId));
    act(() => patchChat(tabId, { hasUnseenEnd: true, tasks: tasks('running') }));
    expect(mark.result.current).toBe('tasks');
    act(() => patchChat(tabId, { tasks: tasks('done') }));
    expect(mark.result.current).toBeNull();
  });

  it('shows work and waiting on the selected tab too', () => {
    const tabId = openTab();
    useTerminalStore.getState().activateTab(1, tabId);
    const mark = renderHook(() => useTabActivity(tabId));
    act(() => patchChat(tabId, { isRunning: true }));
    expect(mark.result.current).toBe('working');
    act(() => patchChat(tabId, { items: [CARD] }));
    expect(mark.result.current).toBe('waiting');
  });
});
