import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { apiError } from '@/ipc/errors';
import { mostUrgent, useFoldedActivity } from './foldedActivity';
import { useEngineRefusal, useHostRefusals } from './hostRefusal';
import { useTerminalStore } from './terminalStore';

const SIGNED_OUT = apiError('engine_signed_out', 'no', { engine: 'cli' });
const CODEX_SIGNED_OUT = apiError('codex_signed_out', 'no');
const LATE = apiError('proxy_timeout', 'late');

describe('the mark a folded conversation shows for what is under it', () => {
  it('is an answer wanted first, then work going on, then news, then background tasks', () => {
    expect(mostUrgent(['unseen', 'working', null, 'waiting'])).toBe('waiting');
    expect(mostUrgent(['unseen', null, 'working'])).toBe('working');
    expect(mostUrgent(['tasks', 'unseen'])).toBe('unseen');
    expect(mostUrgent([null, 'tasks'])).toBe('tasks');
    expect(mostUrgent([null, null])).toBeNull();
  });
});

describe('the mark of the tabs folded away', () => {
  afterEach(() => {
    useTerminalStore.getState().closeAll();
    useChatStore.setState({ chats: {} });
    useHostRefusals.setState({ tabs: {} });
  });

  it('tells no end of the one on screen, but the background tasks it left', () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const id = openTab(1, 'claude', '/work', { chat: true });
    updateTab(id, { phase: 'ready' });
    showChat(id, { hasUnseenEnd: true });
    const mark = renderHook(() => useFoldedActivity([id], []));
    expect(mark.result.current).toBeNull();
    act(() => patchChat(id, { tasks: [{ id: 'build', state: 'running' } as BackgroundTask] }));
    expect(mark.result.current).toBe('tasks');
    act(() => void openTab(1, 'claude', '/work', { chat: true }));
    expect(mark.result.current).toBe('unseen');
  });

  it('is an answer wanted while one waits for a sign-in, whatever else goes on', () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const refused = openTab(1, 'claude', '/work', { chat: true });
    const busy = openTab(1, 'claude', '/work', { chat: true });
    updateTab(busy, { phase: 'ready' });
    showChat(busy, { isRunning: true });
    const mark = renderHook(() => useFoldedActivity([refused, busy], [])).result;
    expect(mark.current).toBe('working');
    act(() => updateTab(refused, { phase: 'failed', error: SIGNED_OUT }));
    expect(mark.current).toBe('waiting');
    // Signed in, it starts again.
    act(() => updateTab(refused, { phase: 'connecting', error: null }));
    expect(mark.current).toBe('working');
  });

  it('is one while the account is not signed in to Codex, until the tab starts again', () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const id = openTab(1, 'claude', '/work', { chat: true, provider: 'codex' });
    const mark = renderHook(() => useFoldedActivity([id], [])).result;
    expect(mark.current).toBeNull();
    act(() => updateTab(id, { phase: 'failed', error: CODEX_SIGNED_OUT }));
    expect(mark.current).toBe('waiting');
    act(() => updateTab(id, { phase: 'connecting' }));
    expect(mark.current).toBeNull();
    act(() => updateTab(id, { phase: 'failed', error: LATE }));
    expect(mark.current).toBeNull();
  });

  it.each(['claude', 'shell'] as const)(
    'has a %s tab wait for a sign-in just when its own row does',
    (kind) => {
      const { openTab, updateTab } = useTerminalStore.getState();
      const id = openTab(1, kind, '/work');
      const { result } = renderHook(() => ({
        own: useEngineRefusal(useTerminalStore((state) => state.tabs[id] ?? null)),
        folded: useFoldedActivity([id], []),
      }));
      for (const isTold of [false, true]) {
        for (const phase of ['connecting', 'starting', 'ready', 'exited', 'failed'] as const) {
          for (const error of [null, LATE, SIGNED_OUT]) {
            act(() => {
              useHostRefusals.setState({ tabs: isTold ? { [id]: SIGNED_OUT } : {} });
              updateTab(id, { phase, error });
            });
            expect(result.current.folded).toBe(result.current.own ? 'waiting' : null);
          }
        }
      }
    },
  );
});
