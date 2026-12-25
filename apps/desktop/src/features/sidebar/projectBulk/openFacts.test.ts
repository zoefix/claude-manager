import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { OpenPlace } from '@/features/claudeChat/history/InUseDialog';
import { openPlacesFor } from '@/features/continueInDesktop/goneToDesktop';
import type { DaemonClient } from '@/ipc/client';
import type { ChatHost } from '@/ipc/types';
import type { Candidate } from './bulkRules';
import { conversation, tabOf } from './bulkTestKit';
import { ALL_WITHIN_MS, planOpening } from './openFacts';

vi.mock('@/features/continueInDesktop/goneToDesktop', async (original) => ({
  ...(await original<typeof import('@/features/continueInDesktop/goneToDesktop')>()),
  openPlacesFor: vi.fn(),
}));

const candidate = (session: string): Candidate => ({ node: conversation(session), session });
const place = (instance: string): OpenPlace => ({ instance, busy: false, desktop: false });
const running = (session: string): ChatHost =>
  ({
    host: `host-${session}`,
    instance: 'work',
    engine: 'daemon',
    state: { kind: 'live' },
    terminal: null,
    chat: { session },
  }) as unknown as ChatHost;

function clientWith(hosts: readonly ChatHost[] | null) {
  const call = vi.fn(() =>
    hosts ? Promise.resolve(hosts) : Promise.reject(new Error('no answer')),
  );
  return { call } as unknown as Pick<DaemonClient, 'call'>;
}
const sessions = (list: readonly Candidate[]) => list.map(({ session }) => session);

beforeEach(() => {
  vi.mocked(openPlacesFor).mockReset();
  vi.mocked(openPlacesFor).mockResolvedValue([]);
});
afterEach(() => vi.useRealTimers());

describe('what is in the way of opening them', () => {
  it('sets those open elsewhere apart, with where', async () => {
    vi.mocked(openPlacesFor).mockImplementation(async (_client, _instance, session) =>
      session === 'b' ? [place('research')] : [],
    );
    const plan = await planOpening(clientWith([]), 'work', ['a', 'b', 'c'].map(candidate));
    expect(sessions(plan.free)).toEqual(['a', 'c']);
    expect(plan.elsewhere).toMatchObject([{ session: 'b', places: [{ instance: 'research' }] }]);
  });

  it('leaves out one the background service runs with no tab here', async () => {
    const plan = await planOpening(clientWith([running('phone'), running('tabbed')]), 'work', [
      candidate('phone'),
      { ...candidate('tabbed'), node: conversation('tabbed', { tab: tabOf('t1', 'exited') }) },
    ]);
    expect(sessions(plan.free)).toEqual(['tabbed']);
    expect(plan.elsewhere).toEqual([]);
    expect(vi.mocked(openPlacesFor).mock.calls.map(([, , session]) => session)).toEqual(['tabbed']);
  });

  it('does not look where one with Codex is open, which more than one program may have', async () => {
    const codex = { ...candidate('codex'), node: conversation('codex', { provider: 'codex' }) };
    const plan = await planOpening(clientWith([]), 'work', [candidate('claude'), codex]);
    expect(sessions(plan.free)).toEqual(['claude', 'codex']);
    expect(vi.mocked(openPlacesFor).mock.calls.map(([, , session]) => session)).toEqual(['claude']);
  });

  it('asks about six at a time, and holds nothing up for one nobody answers for', async () => {
    vi.useFakeTimers();
    vi.mocked(openPlacesFor).mockImplementation(() => new Promise(() => {}));
    const all = Array.from({ length: 9 }, (_, index) => candidate(`s${index}`));
    const planned = vi.fn();
    void planOpening(clientWith(null), 'work', all).then(planned);
    await vi.advanceTimersByTimeAsync(ALL_WITHIN_MS - 1);
    expect(openPlacesFor).toHaveBeenCalledTimes(6);
    expect(planned).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(planned).toHaveBeenCalledOnce();
    expect(sessions(planned.mock.calls[0]?.[0].free)).toHaveLength(9);
  });
});
