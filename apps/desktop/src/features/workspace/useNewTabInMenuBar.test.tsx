// The Mac's menu bar names whom ⌘T opens a conversation with on the account's page.
import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { keepFolderNotes, noteFolder } from './currentFolder';
import { WorkspacePage } from './WorkspacePage';

vi.mock('@/features/terminal/TerminalArea', () => ({ TerminalArea: () => null }));

const WORK = 1;
const PERSONAL = 2;
const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';

/** The page of Work, which has Codex too, or not. */
async function show(hasCodex: boolean) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (hasCodex) connection.scenarios.codex.play(WORK, 'signedIn');
  const told = vi.spyOn(connection.host, 'setNewTab');
  noteFolder(WORK, APP);
  const view = renderWithProviders(<WorkspacePage />, {
    connection,
    path: `/accounts/${WORK}`,
    route: '/accounts/$slot',
  });
  await screen.findByRole('heading', { level: 1, name: 'Work' });
  return { ...view, told };
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  forgetFolderPrefs();
  keepFolderNotes(new Set());
});

describe('the menu bar’s item for a new conversation', () => {
  it('names whom the person last chose in the folder ⌘T opens in', async () => {
    const { told, unmount } = await show(true);
    expect(told).toHaveBeenLastCalledWith('claude');
    act(() => rememberProvider(ids.work, APP, 'codex'));
    await waitFor(() => expect(told).toHaveBeenLastCalledWith('codex'));
    // Each folder has its own.
    act(() => noteFolder(WORK, WEBSITE));
    await waitFor(() => expect(told).toHaveBeenLastCalledWith('claude'));
    act(() => noteFolder(WORK, APP));
    await waitFor(() => expect(told).toHaveBeenLastCalledWith('codex'));
    act(() => rememberProvider(ids.work, APP, 'claude'));
    await waitFor(() => expect(told).toHaveBeenLastCalledWith('claude'));
    unmount();
  });

  it('goes by the account on screen, and says Claude again once none is', async () => {
    rememberProvider(ids.work, APP, 'codex');
    const { told, router, unmount } = await show(true);
    await waitFor(() => expect(told).toHaveBeenLastCalledWith('codex'));
    act(() => router.history.push(`/accounts/${PERSONAL}`));
    await screen.findByRole('heading', { level: 1, name: 'Personal' });
    expect(told).toHaveBeenLastCalledWith('claude');
    act(() => router.history.push(`/accounts/${WORK}`));
    await waitFor(() => expect(told).toHaveBeenLastCalledWith('codex'));
    unmount();
    expect(told).toHaveBeenLastCalledWith('claude');
  });

  it('never says anything but Claude for an account without Codex', async () => {
    rememberProvider(ids.work, APP, 'codex');
    const { told, unmount } = await show(false);
    act(() => noteFolder(WORK, WEBSITE));
    unmount();
    expect(told.mock.calls.length).toBeGreaterThan(0);
    expect(new Set(told.mock.calls.flat())).toEqual(new Set(['claude']));
  });
});
