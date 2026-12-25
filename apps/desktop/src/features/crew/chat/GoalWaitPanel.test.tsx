// Where a new conversation helps a goal that waits, the panel offers one: first where another try
// would stop at the same place, else beside it (docs/crew.md, 駕駛員).
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { MockConnection } from '@/ipc/mock';
import { goalIds } from '@/ipc/mock/crew';
import type { CrewGoal, CrewGoalWaiting } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock } from '../crewTestKit';
import { GoalWaitPanel } from './GoalWaitPanel';

let dispose: (() => void) | null = null;

afterEach(() => {
  dispose?.();
  dispose = null;
  vi.useRealTimers();
});

async function open(
  waiting: Omit<CrewGoalWaiting, 'worker'>,
  patch: Partial<CrewGoal> = {},
  prepare?: (connection: MockConnection) => void,
) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare?.(connection);
  const goal = crew.changeGoal(goalIds.signIn, {
    state: 'waiting',
    chat: undefined,
    waiting: { ...waiting, worker: { worker: { account: '1' }, name: 'Work' } },
    ...patch,
  });
  const view = renderWithProviders(<GoalWaitPanel goal={goal} onSettings={() => undefined} />, {
    connection,
  });
  const call = vi.spyOn(view.connection.client, 'call');
  const panel = await screen.findByRole('status');
  /** Each button's words and look, in order. */
  const buttons = within(panel)
    .getAllByRole('button')
    .map((button) => [button.textContent, button.getAttribute('data-variant')]);
  return { ...view, call, panel, buttons };
}

const ANEW = '開新對話接手';
const AGAIN = '再試一次';
const LARGE = { bytes: 3.6e9, limit: 1e9 };

describe('a goal that waits', () => {
  it('goes on in a new conversation first when Claude Code cannot find its record', async () => {
    const { call, user, panel, buttons } = await open(
      { reason: 'claude_not_ready', why: 'record_not_found' },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('Claude Code 找不到這段對話的紀錄。');
    // Its size has nothing to do with it.
    expect(panel).not.toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([
      [ANEW, 'primary'],
      [AGAIN, 'card'],
    ]);

    await user.click(within(panel).getByRole('button', { name: ANEW }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn, anew: true });
  });

  it.each([
    ['records_not_mounted', '接上就自動接著做'],
    ['records_account_stopped', '準備好就自動接著做'],
  ] as const)('tries again first while its conversations are away: %s', async (why, said) => {
    const { call, user, panel, buttons } = await open({ reason: 'claude_not_ready', why });
    expect(panel).toHaveTextContent(said);
    expect(buttons).toEqual([
      [ANEW, 'card'],
      [AGAIN, 'primary'],
    ]);

    await user.click(within(panel).getByRole('button', { name: AGAIN }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn });
  });

  it('may go on in a new conversation when its lead cannot be used now', async () => {
    const { panel, buttons } = await open(
      { reason: 'unavailable', detail: 'No conversation found' },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('No conversation found');
    expect(panel).not.toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([
      ['看陣容', 'card'],
      [ANEW, 'card'],
      [AGAIN, 'primary'],
    ]);
  });

  it('still says how large the record is where that takes Claude Code too long', async () => {
    const { panel, buttons } = await open(
      { reason: 'claude_not_ready', why: 'timed_out' },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([
      [ANEW, 'primary'],
      [AGAIN, 'card'],
    ]);
  });

  it('is tried again by itself, with nothing to decide, after its sandbox was too busy', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2026, 11, 23, 14, 28));
    const until = new Date(2026, 11, 23, 14, 30);
    const { call, user, panel, buttons } = await open(
      { reason: 'claude_not_ready', why: 'timed_out', until: until.toISOString() },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('Work 的沙箱很忙，稍後自動重試');
    expect(panel).toHaveTextContent('14:30 會再試一次');
    // Neither its record nor a new conversation has to do with it.
    expect(panel).not.toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([[AGAIN, 'card']]);

    await user.click(within(panel).getByRole('button', { name: AGAIN }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn });
  });

  it('goes on only when the person says so after they stopped it', async () => {
    const { call, user, panel, buttons } = await open(
      { reason: 'unavailable' },
      { waiting: undefined, record: LARGE },
    );
    expect(panel).toHaveAttribute('data-wait', 'stopped');
    expect(panel).toHaveTextContent(i18n.t('crew.goalWait.stopped'));
    // Nothing is wrong with its lead or its conversation: no lineup, no new conversation.
    expect(buttons).toEqual([['繼續', 'primary']]);

    await user.click(within(panel).getByRole('button', { name: '繼續' }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn });
  });

  it('names Codex, not Claude Code, where an account’s Codex leads it', async () => {
    const codex = { worker: { codex: ids.personal }, name: 'Personal · Codex' };
    const waiting: CrewGoalWaiting = {
      reason: 'claude_not_ready',
      why: 'timed_out',
      worker: codex,
    };
    const { panel } = await open(waiting, { waiting, record: LARGE });
    expect(panel).toHaveTextContent('Personal 的 Codex 沒有準備好');
    expect(panel).toHaveTextContent('3.6 GB，Codex 要整份讀完才準備得好');
    expect(panel).not.toHaveTextContent('Claude Code');
  });

  it('signs in to that Codex in its place, and goes on once it is done', async () => {
    const codex = { worker: { codex: ids.personal }, name: 'Personal · Codex' };
    const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: codex };
    const { call, user, panel } = await open(waiting, { waiting }, ({ scenarios }) =>
      scenarios.codex.play(2, 'ended'),
    );
    expect(panel).toHaveTextContent('Personal 的 Codex 要重新登入');
    await user.click(await within(panel).findByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn }),
    );
  });

  it.each<[string, CrewGoalWaiting, Partial<CrewGoal>, string[]]>([
    ['its lead is gone', { reason: 'unavailable', why: 'gone' }, {}, ['看陣容', AGAIN]],
    ['a question is open', { reason: 'claude_not_ready', why: 'code_mode' }, {}, [AGAIN]],
    [
      'it has no conversation yet',
      { reason: 'claude_not_ready', why: 'record_not_found' },
      { session: undefined },
      [AGAIN],
    ],
    [
      'it has none yet and its lead cannot be used',
      { reason: 'unavailable' },
      { session: undefined },
      ['看陣容', AGAIN],
    ],
  ])('is offered no new conversation when %s', async (_, waiting, patch, words) => {
    const { buttons } = await open(waiting, patch);
    expect(buttons.map(([said]) => said)).toEqual(words);
  });
});
