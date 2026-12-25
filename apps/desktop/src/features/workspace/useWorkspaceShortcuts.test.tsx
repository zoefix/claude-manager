import { act, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SHORTCUTS, triggerShortcut } from '@/app/shortcuts';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { requestCloseTab } from '@/features/claudeChat/worktree/worktreeClose';
import { CONVERSATION_FIELD_ATTRIBUTE } from '@/features/terminal/listFocus';
import { subscribeTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { pretendPlatform, sampleInstance } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { noteFolder } from './currentFolder';
import { useOpenTab } from './useOpenTab';
import { useWorkspaceShortcuts } from './useWorkspaceShortcuts';

vi.mock('@/features/claudeChat/worktree/worktreeClose', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeClose')>()),
  requestCloseTab: vi.fn(),
}));

function Workspace({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  useWorkspaceShortcuts({ view, actions, tabs, openFind: () => {} });
  return null;
}

const press = (chord: string) =>
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { cancelable: true, ...pressChord(chord) }));
  });

afterEach(() => {
  useTerminalStore.getState().closeAll();
  forgetFolderPrefs();
  vi.mocked(requestCloseTab).mockClear();
});

describe('⌘1–9 and the keys that step through tabs', () => {
  it('take the person along from the list’s search to the conversation', async () => {
    pretendPlatform('mac');
    const store = useTerminalStore.getState();
    const first = store.openTab(1, 'claude', '/Users/me/Developer/app', { chat: true });
    const second = store.openTab(1, 'shell', '/Users/me/Developer/app');
    const { getByRole, unmount } = renderWithProviders(
      <>
        <Workspace view={sampleInstance('work')} />
        <input type="search" {...{ [CONVERSATION_FIELD_ATTRIBUTE]: '' }} />
      </>,
    );
    await waitFor(() => expect(triggerShortcut(SHORTCUTS.closeTab)).toBe(true));
    act(() => getByRole('searchbox').focus());
    const pane = document.body.appendChild(document.createElement('div'));
    const reached: string[] = [];
    const stops = [first, second].map((id) =>
      subscribeTerminalFocus(id, pane, () => reached.push(id)),
    );
    await press('⌘1');
    await waitFor(() => expect(reached).toEqual([first]));
    await press('⇧⌘]');
    await waitFor(() => expect(reached).toEqual([first, second]));
    for (const stop of stops) stop();
    pane.remove();
    unmount();
  });
});

describe('⌘W', () => {
  it('asks to close the tab on screen, so a worktree that holds work can speak up', async () => {
    pretendPlatform('mac');
    const store = useTerminalStore.getState();
    const first = store.openTab(1, 'claude', '/Users/me/Developer/app', { chat: true });
    const second = store.openTab(1, 'shell', '/Users/me/Developer/app');
    renderWithProviders(<Workspace view={sampleInstance('work')} />);
    // The page's keys are bound once it has drawn.
    await waitFor(() => expect(triggerShortcut(SHORTCUTS.closeTab)).toBe(true));
    expect(requestCloseTab).toHaveBeenLastCalledWith(second);
    vi.mocked(requestCloseTab).mockClear();

    act(() => useTerminalStore.getState().activateTab(1, first));
    await press('⌘W');
    expect(requestCloseTab).toHaveBeenCalledExactlyOnceWith(first);
    // Whether it closes is the queue's to say: the tab is still there.
    expect(useTerminalStore.getState().tabs[first]).toBeDefined();
  });

  it('does nothing when the account has no tab', async () => {
    pretendPlatform('mac');
    renderWithProviders(<Workspace view={sampleInstance('work')} />);
    await waitFor(() => expect(triggerShortcut(SHORTCUTS.closeTab)).toBe(true));
    await press('⌘W');
    expect(requestCloseTab).not.toHaveBeenCalled();
  });
});

describe('⌘T and ⌥⌘T', () => {
  const website = '/Users/me/Developer/website';

  it('open in the account’s current folder, which the tab on screen changes', async () => {
    pretendPlatform('mac');
    const { queryClient } = renderWithProviders(<Workspace view={sampleInstance('work')} />);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.folders)).toBeDefined());
    act(() => noteFolder(1, website));
    await press('⌘T');
    await press('⌥⌘T');
    act(() => {
      useTerminalStore.getState().openTab(1, 'claude', '/Users/me/Research/papers');
    });
    // The menu bar's items come the same way.
    act(() => {
      triggerShortcut(SHORTCUTS.claudeTab);
    });
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { kind: 'claude', cwd: website },
      { kind: 'shell', cwd: website },
      { kind: 'claude', cwd: '/Users/me/Research/papers' },
      { kind: 'claude', cwd: '/Users/me/Research/papers' },
    ]);
  });

  it('⌘T starts with the agent the folder had last', async () => {
    pretendPlatform('mac');
    const sample = sampleInstance('work');
    const view = { ...sample, instance: { ...sample.instance, hasCodex: true } };
    const { queryClient } = renderWithProviders(<Workspace view={view} />);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.folders)).toBeDefined());
    act(() => {
      noteFolder(1, website);
      rememberProvider(view.instance.id, website, 'codex');
    });
    await press('⌘T');
    act(() => noteFolder(1, '/Users/me/Developer/app'));
    await press('⌘T');
    const opened = Object.values(useTerminalStore.getState().tabs);
    expect(opened.map(({ cwd, provider }) => [cwd, provider])).toEqual([
      [website, 'codex'],
      ['/Users/me/Developer/app', undefined],
    ]);
  });
});
