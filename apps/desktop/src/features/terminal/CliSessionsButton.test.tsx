import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CliSessionsButton } from './CliSessionsButton';

describe('sessions opened from a terminal', () => {
  it('show as a count at the tab bar’s end, named in full, and list on click', async () => {
    const { user, unmount } = renderWithProviders(
      <CliSessionsButton view={sampleInstance('work')} />,
    );
    const button = await screen.findByRole('button', { name: '另有 3 個工作階段在終端機' });
    expect(button).toHaveTextContent('3');

    await user.click(button);
    const list = await screen.findByRole('dialog', { name: '在終端機中執行' });
    const sessions = within(list).getAllByRole('listitem');
    expect(sessions).toHaveLength(3);
    expect(sessions[0]).toHaveTextContent('~/Developer/app');
    expect(sessions[0]).toHaveTextContent('ttys001');
    unmount();
  });

  it('say whose program each runs, and call every other command a shell', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { client } = connection;
    const real = client.call.bind(client);
    const view = sampleInstance('work');
    const opened = await real('instance.sessions', { instance: view.instance.id });
    const first = opened.find((session) => session.client === 'cli');
    if (!first) throw new Error('no session');
    const sessions = [
      { ...first, id: 'a', kind: 'claude' as const },
      { ...first, id: 'b', kind: 'shell' as const, provider: 'codex' as const },
      { ...first, id: 'c', kind: 'shell' as const },
      { ...first, id: 'd', kind: 'shell' as const, provider: 'unknown' as const },
    ];
    vi.spyOn(client, 'call').mockImplementation(((method: string, params: never) =>
      method === 'instance.sessions'
        ? Promise.resolve(sessions)
        : real(method as never, params)) as typeof client.call);
    const { user, unmount } = renderWithProviders(<CliSessionsButton view={view} />, {
      connection,
    });
    await user.click(await screen.findByRole('button', { name: '另有 4 個工作階段在終端機' }));
    const rows = within(await screen.findByRole('dialog')).getAllByRole('listitem');
    const said = rows.map((row) => /(Claude|Codex|Shell) · /.exec(row.textContent ?? '')?.[1]);
    expect(said).toEqual(['Claude', 'Codex', 'Shell', 'Shell']);
    unmount();
  });
});
