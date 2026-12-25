// In a window too low for them, 駕駛員's questions scroll over its box: every answer stays within
// reach, and what is out of sight shows as a fade.
import { fireEvent, screen, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { crewIds, goalIds } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock } from '../crewTestKit';
import { LeadAsks } from './LeadAsks';

let dispose: (() => void) | null = null;

afterEach(() => {
  dispose?.();
  dispose = null;
  vi.restoreAllMocks();
});

it('says on which side there is more of the questions', async () => {
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(100);
  vi.spyOn(Element.prototype, 'scrollHeight', 'get').mockReturnValue(250);
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const goal = crew.changeGoal(goalIds.signIn, {
    asks: [
      {
        id: 'k00009',
        goal: goalIds.signIn,
        kind: 'question',
        text: '先改哪一邊？',
        options: ['前端', '後端'],
        at: new Date().toISOString(),
      },
    ],
  });
  renderWithProviders(<LeadAsks project={crewIds.app} goal={goal} />, { connection });

  const asks = await screen.findByRole('region', { name: '駕駛員的問題' });
  for (const answer of ['前端', '後端']) {
    expect(within(asks).getByRole('button', { name: answer })).toBeEnabled();
  }
  const fold = asks.parentElement as HTMLElement;
  expect(fold).toHaveAttribute('data-more-end');
  expect(fold).not.toHaveAttribute('data-more-start');

  fold.scrollTop = 80;
  fireEvent.scroll(fold);
  expect(fold).toHaveAttribute('data-more-start');
  expect(fold).toHaveAttribute('data-more-end');

  // Only the room under the last of them is out of sight then.
  fold.scrollTop = 141;
  fireEvent.scroll(fold);
  expect(fold).toHaveAttribute('data-more-start');
  expect(fold).not.toHaveAttribute('data-more-end');
});
