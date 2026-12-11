import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CrewGoal, CrewProject, CrewThread } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock } from '../crewTestKit';
import { BoardRail } from './BoardRail';
import { GOAL, PROJECT, sampleBoard, sampleThreads, withBoard } from './testKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  dispose?.();
  dispose = null;
});

function open(board = sampleBoard()) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const { calls } = withBoard(connection, board);
  const handlers = crew.handlers();
  const project = (handlers['crew.projects'](null as never) as CrewProject[]).find(
    (one) => one.id === PROJECT,
  ) as CrewProject;
  const goal = (handlers['crew.goals']({ project: PROJECT } as never) as CrewGoal[]).find(
    (one) => one.id === GOAL,
  ) as CrewGoal;
  const onOpen = vi.fn();
  const rendered = renderWithProviders(
    <BoardRail
      project={project}
      goal={goal}
      tabs={<span id="board-tab">討論</span>}
      panel={{ id: 'board-panel', tab: 'board-tab' }}
      label="討論板"
      openThread={undefined}
      isDrawer={false}
      onOpen={onOpen}
      onClose={() => {}}
    />,
    { connection },
  );
  return { ...rendered, calls, onOpen };
}

const rail = () => screen.findByRole('complementary', { name: '討論板' });
const row = (box: HTMLElement, thread: string) =>
  box.querySelector<HTMLElement>(`[data-thread-open="${thread}"]`);
const shownThreads = (box: HTMLElement) =>
  [...box.querySelectorAll<HTMLElement>('[data-thread-open]')].map(
    (each) => each.dataset.threadOpen,
  );

describe('the board tab', () => {
  it('shows the hour’s cost, the pinned decisions and each thread with its kind and state', async () => {
    open();
    const box = await rail();
    expect(await within(box).findByText('這一小時討論板引起 4 次回合')).toBeInTheDocument();
    const pinned = within(box).getByRole('region', { name: '目標的決定' });
    expect(within(pinned).getByText('API 一律回傳 ISO 8601 時間字串。')).toBeInTheDocument();
    await waitFor(() => expect(row(box, 'h1ask')).not.toBeNull());
    // A decision pinned on top is not listed again.
    expect(shownThreads(box)).toEqual(['h1ask', 'h2warn', 'h3wake', 'h5sys', 'h6done', 'h7closed']);
    const question = row(box, 'h1ask') as HTMLElement;
    expect(question).toHaveAccessibleName(/^問，前端給後端，待回覆/);
    expect(row(box, 'h3wake')).toHaveAccessibleName(/^問，後端給後端、駕駛員，交給你/);
    expect(row(box, 'h2warn')).toHaveAccessibleName(/^警示，後端給前端/);
    // Its path opens the file, on its own.
    expect(
      within(box).getByRole('button', { name: '打開 src/api/login.ts:42' }),
    ).toBeInTheDocument();
  });

  it('is the panel its tab names', async () => {
    open();
    const box = await rail();
    expect(within(box).getByRole('tabpanel', { name: '討論' })).toHaveAttribute(
      'id',
      'board-panel',
    );
  });

  it('puts the latest active thread first, however the daemon gave them', async () => {
    const threads = sampleThreads();
    const [h1, h2] = threads as [CrewThread, CrewThread];
    const moved = { ...h2, updatedAt: new Date(Date.parse(h1.updatedAt) + 60_000).toISOString() };
    open({ ...sampleBoard(threads.map((one) => (one.id === h2.id ? moved : one))) });
    const box = await rail();
    await waitFor(() => expect(shownThreads(box)[0]).toBe('h2warn'));
  });

  it('finds 駕駛員’s threads by its card, which no task has', async () => {
    const { user, calls } = open();
    const box = await rail();
    await waitFor(() => expect(row(box, 'h1ask')).not.toBeNull());
    await user.click(within(box).getByRole('button', { name: '跟「駕駛員」有關的' }));
    await waitFor(() => expect(shownThreads(box)).toEqual(['h3wake']));
    // The daemon is asked for every thread; 駕駛員's are kept here.
    expect(calls.at(-1)?.params.filter).toBeUndefined();
  });

  it('says how far the board reaches when it is narrowed', async () => {
    const board = sampleBoard();
    open({
      ...board,
      budget: { turns: 20, limit: 20, mode: 'on', brakedUntil: '2026-12-10T07:00:00Z' },
    });
    const box = await rail();
    expect(await within(box).findByText(/前只給駕駛員$/)).toBeInTheDocument();
  });

  it('tells once that the board reaches 駕駛員 only for the rest of the hour', async () => {
    localStorage.removeItem('cm:crew-braked');
    const until = new Date(Date.now() + 30 * 60_000).toISOString();
    const braked = {
      ...sampleBoard(),
      budget: { turns: 20, limit: 20, mode: 'on' as const, brakedUntil: until },
    };
    const first = open(braked);
    const toasts = await screen.findByRole('region', { name: /通知|Notifications/ });
    expect(await within(toasts).findByText(/討論板先改成只給駕駛員$/)).toBeInTheDocument();
    expect(within(toasts).getByText(/^這一小時已用滿 20 次回合，/)).toBeInTheDocument();
    expect(within(toasts).getByRole('button', { name: '看討論' })).toBeInTheDocument();
    first.unmount();
    dispose?.();
    for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
    // Read again within the hour, as after a reload: said once only.
    open(braked);
    await rail();
    await waitFor(() => expect(screen.queryByText(/討論板先改成只給駕駛員$/)).toBeNull());
  });

  it('asks the daemon for one kind, or what one member is part of', async () => {
    const { calls, user } = open();
    const box = await rail();
    await waitFor(() => expect(row(box, 'h1ask')).not.toBeNull());
    await user.click(within(box).getByRole('radio', { name: '警示' }));
    await waitFor(() => expect(shownThreads(box)).toEqual(['h2warn', 'h7closed']));
    expect(calls.at(-1)?.params.filter).toEqual({ kind: 'warning' });
    await user.click(within(box).getByRole('button', { name: '跟「前端」有關的' }));
    await waitFor(() =>
      expect(calls.at(-1)?.params.filter).toEqual({ kind: 'warning', member: 'm4frnt' }),
    );
    await user.click(within(box).getByRole('radio', { name: '全部' }));
    await waitFor(() => expect(calls.at(-1)?.params.filter).toEqual({ member: 'm4frnt' }));
    // Everyone again: the board as first read, not asked again.
    await user.click(within(box).getByRole('button', { name: '跟「前端」有關的' }));
    await waitFor(() => expect(shownThreads(box)).toHaveLength(6));
  });

  it('offers to show everything when a filter finds nothing', async () => {
    const { user } = open({ ...sampleBoard(), threads: [], decisions: [] });
    const box = await rail();
    expect(await within(box).findByText('還沒有討論')).toBeInTheDocument();
    await user.click(within(box).getByRole('radio', { name: '決定' }));
    expect(await within(box).findByText('沒有符合的討論')).toBeInTheDocument();
    await user.click(within(box).getByRole('button', { name: '顯示全部' }));
    expect(await within(box).findByText('還沒有討論')).toBeInTheDocument();
  });

  it('walks the threads by keyboard and opens one', async () => {
    const { user, onOpen } = open();
    const box = await rail();
    await waitFor(() => expect(row(box, 'h1ask')).not.toBeNull());
    (box.querySelector('[data-decision-open]') as HTMLElement).focus();
    await user.keyboard('{ArrowDown}');
    expect(row(box, 'h1ask')).toHaveFocus();
    await user.keyboard('{End}');
    expect(row(box, 'h7closed')).toHaveFocus();
    await user.keyboard('{Home}');
    expect(box.querySelector('[data-decision-open]')).toHaveFocus();
    await user.keyboard('{ArrowDown}{Enter}');
    expect(onOpen).toHaveBeenCalledWith('h1ask');
  });
});
