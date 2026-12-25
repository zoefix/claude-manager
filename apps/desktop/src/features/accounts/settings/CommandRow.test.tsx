import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { AccountCommand } from '../accountCommands';
import { CommandRow } from './CommandRow';

const CLAUDE: AccountCommand = { provider: 'claude', command: 'claude2' };
const CODEX: AccountCommand = { provider: 'codex', command: 'codex2' };

function show(commands: readonly AccountCommand[]) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const copied = vi.spyOn(connection.host, 'copyText');
  const view = renderWithProviders(
    <>
      <p>here</p>
      <CommandRow commands={commands} />
    </>,
    { connection },
  );
  return { ...view, copied };
}

/** Each command as its line shows it: its words, whose mark is beside them, and what copies it. */
const lines = () =>
  screen.getAllByRole('listitem').map((line) => ({
    text: line.textContent,
    marks: [...line.querySelectorAll('svg')].filter((mark) => !mark.closest('button')).length,
    copy: within(line).getByRole('button').getAttribute('aria-label'),
  }));

describe('the terminal command in an account’s settings', () => {
  it('is copied as it stands', async () => {
    const { user, copied, unmount } = show([CLAUDE]);
    await user.click(await screen.findByRole('button', { name: '複製指令' }));
    expect(copied).toHaveBeenCalledExactlyOnceWith('claude2');
    expect(await screen.findByRole('button', { name: '已複製' })).toBeVisible();
    unmount();
  });

  it('goes without a mark while it is the only one, whose ever it is', async () => {
    const { unmount } = show([CODEX]);
    await screen.findByText('codex2');
    expect(lines()).toEqual([{ text: 'codex2', marks: 0, copy: '複製指令' }]);
    unmount();
  });

  it('is one for each agent, side by side, each with its mark and copied by itself', async () => {
    const { user, copied, unmount } = show([CLAUDE, CODEX]);
    await screen.findByText('claude2');
    expect(lines()).toEqual([
      { text: 'claude2', marks: 1, copy: '複製 claude2' },
      { text: 'codex2', marks: 1, copy: '複製 codex2' },
    ]);
    await user.click(screen.getByRole('button', { name: '複製 codex2' }));
    expect(copied).toHaveBeenCalledExactlyOnceWith('codex2');
    // Only the one that was copied says so.
    await waitFor(() =>
      expect(lines().map(({ copy }) => copy)).toEqual(['複製 claude2', '已複製']),
    );
    unmount();
  });

  it('is not there for an account without any', async () => {
    const { unmount } = show([]);
    await screen.findByText('here');
    expect(screen.queryByText('終端機指令')).toBeNull();
    unmount();
  });
});
