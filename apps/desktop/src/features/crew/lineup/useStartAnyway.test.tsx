import { screen, waitFor } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { TeamMemberRef } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { workerKey } from '../model/workers';
import { restTarget, useStartAnyway } from './useStartAnyway';

/** An account's Claude, its Codex, and a program on this computer that goes by the same id. */
const WORKERS: readonly TeamMemberRef[] = [{ account: 'a1' }, { codex: 'a1' }, { agent: 'a1' }];

function Each() {
  const anyway = useStartAnyway();
  return WORKERS.map((worker) => (
    <button
      key={workerKey(worker)}
      type="button"
      aria-busy={anyway.isStarting(worker)}
      onClick={() => anyway.start(worker)}
    >
      {workerKey(worker)}
    </button>
  ));
}

it('says to the daemon which of them it is about', () => {
  expect(WORKERS.map((worker) => restTarget(worker))).toEqual([
    { helper: 'a1' },
    { codex: 'a1' },
    { agent: 'a1' },
  ]);
});

it.each(WORKERS)('is under way for the one that was asked for alone: %o', async (worker) => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation((method, params) =>
    method === 'crew.endRest' ? new Promise<never>(() => {}) : real(method, params as never),
  );
  const { user, unmount } = renderWithProviders(<Each />, { connection });
  await user.click(await screen.findByRole('button', { name: workerKey(worker) }));
  const busy = () =>
    screen.getAllByRole('button').filter((each) => each.getAttribute('aria-busy') === 'true');
  await waitFor(() => expect(busy().map((each) => each.textContent)).toEqual([workerKey(worker)]));
  unmount();
});
