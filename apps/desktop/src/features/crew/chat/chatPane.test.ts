import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { noteProvider } from '@/features/claudeChat/tabProvider';
import { showPane, useChatPane, usePaneView } from './chatPane';

const KEY = 'crew:o1pane';

afterEach(() => {
  noteProvider(KEY, null);
  act(() => showPane(KEY, 'chat'));
});

describe('which of its two views a conversation shows', () => {
  it('is its terminal once asked for, which then stays under the conversation', () => {
    const { result } = renderHook(() => usePaneView(KEY, vi.fn()));
    expect(result.current).toMatchObject({ pane: 'chat', hasTerminal: false });
    act(() => showPane(KEY, 'terminal'));
    expect(result.current).toMatchObject({ pane: 'terminal', showsTerminal: true });
    act(() => showPane(KEY, 'chat'));
    expect(result.current).toMatchObject({ showsTerminal: false, hasTerminal: true });
  });

  it('is the conversation where that is no terminal, whatever showed there before', () => {
    // Somebody with a terminal led it, and that is what the person looked at.
    showPane(KEY, 'terminal');
    const { result, rerender } = renderHook(
      ({ canBeTerminal }) => usePaneView(KEY, vi.fn(), canBeTerminal),
      { initialProps: { canBeTerminal: true } },
    );
    expect(result.current).toMatchObject({ pane: 'terminal', hasTerminal: true });
    rerender({ canBeTerminal: false });
    expect(result.current).toMatchObject({
      pane: 'chat',
      showsTerminal: false,
      hasTerminal: false,
    });
  });

  it('never becomes a terminal the conversation has not, however it is asked for', () => {
    noteProvider(KEY, 'codex');
    const { result } = renderHook(() => useChatPane(KEY));
    act(() => showPane(KEY, 'terminal'));
    expect(result.current).toBe('chat');
    noteProvider(KEY, 'claude');
    act(() => showPane(KEY, 'terminal'));
    expect(result.current).toBe('terminal');
  });
});
