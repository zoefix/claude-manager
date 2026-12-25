import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { crewMock } from '@/features/crew/crewTestKit';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Sidebar } from './Sidebar';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  return { ...renderWithProviders(<Sidebar isHidden={false} />, { path, connection }), crew };
}

const clock = (at: string) =>
  new Intl.DateTimeFormat('zh-TW', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(
    new Date(at),
  );

describe('the sidebar’s 協作 while all work is paused', () => {
  it('carries a pause mark from any page, says since when, and drops it on resuming', async () => {
    const { crew, user } = open('/accounts');
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    const item = await within(nav).findByRole('link', { name: /^協作/ });
    expect(item).toHaveAttribute('href', '/team');
    await waitFor(() => expect(item).toHaveAccessibleName('協作，1 個任務等你'));
    expect(item).toHaveTextContent('1');

    act(() => {
      crew.handlers()['crew.pauseAll'](null);
    });
    await waitFor(() => expect(item).toHaveAccessibleName('協作，已暫停，1 個任務等你'));
    await user.tab();
    act(() => item.focus());
    const tip = await screen.findByRole('tooltip');
    expect(tip).toHaveTextContent(`協作已暫停 · ${clock(crew.pause.since ?? '')} 起`);
    expect(item).toHaveAccessibleDescription(tip.textContent ?? '');

    act(() => {
      crew.handlers()['crew.resumeAll'](null);
    });
    await waitFor(() => expect(item).not.toHaveAccessibleName(/已暫停/));
  });

  it('says which plugin paused it, never that the person did', async () => {
    const { crew, user } = open('/accounts');
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    const item = await within(nav).findByRole('link', { name: /^協作/ });
    await waitFor(() => expect(item).toHaveAccessibleName('協作，1 個任務等你'));

    act(() => {
      crew.setPause(true, { id: 'p1', slug: 'tidy', name: 'Tidy' });
    });
    await waitFor(() => expect(item).toHaveAccessibleName('協作，已暫停，1 個任務等你'));
    await user.tab();
    act(() => item.focus());
    const tip = await screen.findByRole('tooltip');
    expect(tip).toHaveTextContent(`插件「Tidy」暫停了協作 · ${clock(crew.pause.since ?? '')} 起`);
    expect(item).toHaveAccessibleDescription(tip.textContent ?? '');
  });
});
