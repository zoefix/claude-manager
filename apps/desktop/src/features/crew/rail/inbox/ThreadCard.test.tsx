import { waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { goalIds } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { last, threadItem, withBoard } from '../../board/testKit';
import { CrewPage } from '../../CrewPage';
import { crewMock, findRail } from '../../crewTestKit';
import { resetReplies } from './useReplies';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetReplies();
  dispose?.();
  dispose = null;
});

async function open() {
  const { connection } = crewMock();
  dispose = connection.dispose;
  const { calls } = withBoard(connection, undefined, [threadItem()]);
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  const rail = await findRail();
  const tray = await within(rail).findByRole('region', { name: /^等你決定，/ });
  const card = await within(tray).findByRole('article', { name: /^討論：/ });
  return { ...rendered, calls, card };
}

describe('a thread passed to the person', () => {
  it('says who opened it and its first words, with the ways on', async () => {
    const { card } = await open();
    expect(card).toHaveAccessibleName('討論：第三方登入');
    expect(card).toHaveTextContent('後端');
    expect(card).toHaveTextContent('失敗次數的上限是寫死還是讀設定？');
    // An answer, since the thread holds a question.
    expect(await within(card).findByRole('button', { name: '回答' })).toBeInTheDocument();
    for (const name of ['我來決定', '交給駕駛員']) {
      expect(within(card).getByRole('button', { name })).toBeInTheDocument();
    }
  });

  it('replies to whoever asked, in a box Return sends', async () => {
    const { card, user, calls } = await open();
    await user.click(await within(card).findByRole('button', { name: '回答' }));
    const box = within(card).getByRole('textbox', { name: '回答' });
    await user.type(box, '讀設定，預設 5 次{Enter}');
    await waitFor(() =>
      expect(last(calls, 'crew.boardPost')).toEqual({
        method: 'crew.boardPost',
        params: {
          goal: goalIds.signIn,
          thread: 'h3wake',
          kind: 'answer',
          text: '讀設定，預設 5 次',
        },
      }),
    );
  });

  it('decides it, or gives it to 駕駛員', async () => {
    const first = await open();
    await first.user.click(within(first.card).getByRole('button', { name: '我來決定' }));
    await first.user.type(
      within(first.card).getByRole('textbox', { name: '我來決定' }),
      '讀設定{Enter}',
    );
    await waitFor(() =>
      expect(last(first.calls, 'crew.boardSettle')).toEqual({
        method: 'crew.boardSettle',
        params: { thread: 'h3wake', to: 'decided', text: '讀設定' },
      }),
    );
  });

  it('offers no answer where the thread holds no question, only the way to it', async () => {
    const { connection } = crewMock();
    dispose = connection.dispose;
    withBoard(connection, undefined, [{ ...threadItem('h2warn'), task: 't00003' }]);
    renderWithProviders(<CrewPage />, {
      path: `/team?goal=${goalIds.signIn}`,
      route: '/team',
      connection,
    });
    const rail = await findRail();
    const tray = await within(rail).findByRole('region', { name: /^等你決定，/ });
    const card = await within(tray).findByRole('article', { name: /^討論：/ });
    expect(await within(card).findByRole('button', { name: '看討論' })).toBeInTheDocument();
    expect(within(card).queryByRole('button', { name: '回答' })).toBeNull();
  });

  it('gives it to 駕駛員 in a press', async () => {
    const { card, user, calls } = await open();
    await user.click(within(card).getByRole('button', { name: '交給駕駛員' }));
    await waitFor(() =>
      expect(last(calls, 'crew.boardSettle')).toEqual({
        method: 'crew.boardSettle',
        params: { thread: 'h3wake', to: 'lead' },
      }),
    );
  });
});
