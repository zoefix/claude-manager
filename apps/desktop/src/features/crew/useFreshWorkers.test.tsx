import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { CrewWorker, TeamMemberRef } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useFreshWorkers } from './useFreshWorkers';

const MINUTE = 60_000;

/** One read `ago` milliseconds ago; none where it never was. */
function as(worker: TeamMemberRef, ago?: number, kind: CrewWorker['kind'] = 'account'): CrewWorker {
  const observedAt = new Date(Date.now() - (ago ?? 0)).toISOString();
  return {
    worker,
    name: 'Work',
    kind,
    state: 'ready',
    running: [],
    isLive: true,
    ...(ago === undefined ? {} : { windows: [{ window: 'weekly', usedPercent: 40, observedAt }] }),
  };
}

function List({ workers }: { workers: CrewWorker[] }) {
  const [isListed, setListed] = useState(false);
  useFreshWorkers(workers, isListed);
  return (
    <button type="button" onClick={() => setListed(!isListed)}>
      名單
    </button>
  );
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

async function list(workers: CrewWorker[]) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(1, 'signedIn');
  connection.scenarios.codex.play(2, 'signedIn');
  const call = vi.spyOn(connection.client, 'call');
  const asked = () =>
    call.mock.calls.flatMap(([method, params]) => (method === 'codex.refresh' ? [params] : []));
  const view = renderWithProviders(<List workers={workers} />, { connection });
  const button = await screen.findByRole('button', { name: '名單' });
  // The accounts are known by then.
  await waitFor(() => expect(call.mock.calls.map(([method]) => method)).toContain('instance.list'));
  await act(() => vi.advanceTimersByTimeAsync(100));
  return { ...view, asked, open: () => view.user.click(button) };
}

const WORK = { instance: ids.work };
const PERSONAL = { instance: ids.personal };

it('asks each account’s Codex whose reading is old, once while they are listed', async () => {
  const { asked, open, unmount } = await list([
    as({ account: ids.work }, 60 * MINUTE),
    as({ codex: ids.work }, 11 * MINUTE),
    as({ codex: ids.personal }),
    as({ agent: 'a1cx' }, 60 * MINUTE, 'codex'),
  ]);
  expect(asked()).toEqual([]);
  await open();
  await waitFor(() => expect(asked()).toEqual([WORK, PERSONAL]));
  // Nobody told of a new reading: they are left alone for as long as one would count.
  await act(() => vi.advanceTimersByTimeAsync(9 * MINUTE));
  expect(asked()).toHaveLength(2);
  await act(() => vi.advanceTimersByTimeAsync(2 * MINUTE));
  expect(asked()).toEqual([WORK, PERSONAL, WORK, PERSONAL]);
  await open();
  await act(() => vi.advanceTimersByTimeAsync(30 * MINUTE));
  expect(asked()).toHaveLength(4);
  unmount();
});

it('leaves alone what was read a moment ago, and an account that has no Codex now', async () => {
  const { asked, open, unmount } = await list([
    as({ codex: ids.work }, 9 * MINUTE),
    as({ codex: ids.research }, 60 * MINUTE),
  ]);
  await open();
  await act(() => vi.advanceTimersByTimeAsync(500));
  expect(asked()).toEqual([]);
  unmount();
});
