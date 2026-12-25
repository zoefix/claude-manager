import { act, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { startChatTab } from './chatTabStart';
import { TerminalView } from './TerminalView';
import { connectTerminal, focusTerminal, mountTerminal, unmountTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({
  mountTerminal: vi.fn(),
  unmountTerminal: vi.fn(),
  configureTerminal: vi.fn(),
  connectTerminal: vi.fn(),
  fitTerminal: vi.fn(),
  focusTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  inputTerminal: vi.fn(),
}));
vi.mock('./chatTabStart', () => ({ startChatTab: vi.fn(async () => {}) }));

const FOLDER = '/Users/me/Developer/app';
const view = sampleInstance('work');

/** The tab as the tab strip draws it: from the store, so what changes there reaches the view. */
function Live({ id, onFocus }: { id: string; onFocus?: () => void }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  return tab ? <TerminalView tab={tab} view={view} onFocus={onFocus} /> : null;
}

function open(worktree?: WorktreeLaunch) {
  const id = useTerminalStore.getState().openTab(1, 'claude', FOLDER, {
    chat: true,
    ...(worktree ? { worktree } : {}),
  });
  return { id, ...renderWithProviders(<Live id={id} />) };
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  vi.mocked(startChatTab).mockClear();
  vi.mocked(connectTerminal).mockClear();
  vi.mocked(focusTerminal).mockClear();
  vi.mocked(mountTerminal).mockClear();
  vi.mocked(unmountTerminal).mockClear();
});

describe('a tab that comes on screen', () => {
  const open = (provider: 'claude' | 'codex') =>
    useTerminalStore.getState().openTab(1, 'claude', FOLDER, { chat: true, provider });

  it('gives its terminal the keyboard', async () => {
    const id = open('claude');
    renderWithProviders(<Live id={id} />);
    await waitFor(() => expect(focusTerminal).toHaveBeenCalledExactlyOnceWith(id));
  });

  it('gives it to what stands there where it has none', async () => {
    const onFocus = vi.fn();
    renderWithProviders(<Live id={open('codex')} onFocus={onFocus} />);
    await waitFor(() => expect(onFocus).toHaveBeenCalledOnce());
    expect(focusTerminal).not.toHaveBeenCalled();
  });
});

describe('a new Claude tab', () => {
  it('starts its `claude` in the worktree it was opened for', async () => {
    const worktree: WorktreeLaunch = {
      name: null,
      base: 'head',
      setsBase: true,
      isExisting: false,
    };
    const { id } = open(worktree);
    await waitFor(() => expect(startChatTab).toHaveBeenCalledTimes(1));
    expect(startChatTab).toHaveBeenCalledWith(
      expect.objectContaining({ id, kind: 'claude', cwd: FOLDER }),
      expect.objectContaining({ instance: view.instance.id }),
      { resume: undefined, fork: undefined, worktree },
    );
    // The chat start connects the terminal once `claude` runs in the tab's host.
    expect(connectTerminal).not.toHaveBeenCalled();
  });

  it('does not start over when the name Claude Code picked is filled in', async () => {
    const { id } = open({ name: null, base: 'fresh', setsBase: false, isExisting: false });
    await waitFor(() => expect(startChatTab).toHaveBeenCalledTimes(1));
    expect(mountTerminal).toHaveBeenCalledTimes(1);

    act(() => useTerminalStore.getState().nameWorktree(id, 'bright-running-fox'));
    expect(useTerminalStore.getState().tabs[id]?.worktree?.name).toBe('bright-running-fox');
    expect(mountTerminal).toHaveBeenCalledTimes(1);
    expect(startChatTab).toHaveBeenCalledTimes(1);
  });

  it('stays where it is while its conversation changes mode', async () => {
    const { id } = open();
    await waitFor(() => expect(startChatTab).toHaveBeenCalledTimes(1));
    act(() => useTerminalStore.getState().updateTab(id, { phase: 'ready' }));
    for (const mode of ['plan', 'acceptEdits', undefined] as const) {
      act(() => useTerminalStore.getState().updateTab(id, { mode }));
      expect(useTerminalStore.getState().tabs[id]?.mode).toBe(mode);
    }
    // Taken out and put back, it would lose the keyboard.
    expect(unmountTerminal).not.toHaveBeenCalled();
    expect(mountTerminal).toHaveBeenCalledTimes(1);
  });

  it('starts in its folder when no worktree was asked for', async () => {
    const { id } = open();
    await waitFor(() => expect(startChatTab).toHaveBeenCalledTimes(1));
    expect(startChatTab).toHaveBeenCalledWith(
      expect.objectContaining({ id, cwd: FOLDER }),
      expect.anything(),
      { resume: undefined, fork: undefined, worktree: undefined },
    );
  });
});
