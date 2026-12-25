// Taking a past conversation up: at once when it is open nowhere else and, when nothing can say
// whether it is, only once the person has decided.
import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import type { OpenConversation, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { TakeUpChoice } from './historyActions';
import { InUseDialog } from './InUseDialog';
import { useAskedTakeUp } from './useContinueSession';

const SESSION = '99999999-2222-4333-8444-555555555555';
const UNSURE = '還不能確定這段對話有沒有開在別處';
const takeUp = vi.fn<(choice: TakeUpChoice) => void>();

function PastConversation({ provider }: { provider?: Provider }) {
  const asked = useAskedTakeUp('tab', SESSION, takeUp, provider);
  return (
    <>
      <button type="button" aria-busy={asked.isChecking} onClick={asked.request}>
        Go on
      </button>
      <InUseDialog
        places={asked.places}
        onFork={asked.fork}
        onTakeOver={asked.takeOver}
        onDismiss={asked.dismiss}
      />
    </>
  );
}

type Answer = () => Promise<OpenConversation[]>;
const never: Answer = () => new Promise(() => {});
const nowhereAfter =
  (ms: number): Answer =>
  () =>
    new Promise((resolve) => setTimeout(() => resolve([]), ms));

/** Its button, with `answer` for where it is open. From here on only `pass` moves the clock. */
async function show(answer?: Answer, provider?: Provider) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
    answer && method === 'conversations.inUse'
      ? answer()
      : real(method, params)) as DaemonClient['call']);
  renderWithProviders(<PastConversation provider={provider} />, { connection });
  const button = await screen.findByRole('button', { name: 'Go on' });
  vi.useFakeTimers();
  return { button, connection };
}

const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const question = () => screen.queryByRole('alertdialog');
const choose = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

beforeEach(() => takeUp.mockClear());
afterEach(() => {
  vi.useRealTimers();
  act(() => useTerminalStore.setState({ tabs: {} }));
});

describe('taking a past conversation up', () => {
  it.each<[whose: string, said: Provider | undefined, tabs: Provider | undefined]>([
    ['it is with', 'codex', undefined],
    ['its tab is with', undefined, 'codex'],
  ])('asks nobody where the agent %s lets two programs have it open', async (_w, said, tabs) => {
    useTerminalStore.setState({ tabs: { tab: { provider: tabs } as TerminalTab } });
    const { button, connection } = await show(never, said);
    fireEvent.click(button);
    expect(takeUp).toHaveBeenCalledExactlyOnceWith({});
    expect(connection.client.call).not.toHaveBeenCalledWith(
      'conversations.inUse',
      expect.anything(),
    );
  });

  it('asks about one with Claude from a tab with another agent', async () => {
    useTerminalStore.setState({ tabs: { tab: { provider: 'codex' } as TerminalTab } });
    const { button } = await show(never, 'claude');
    fireEvent.click(button);
    await pass(4000);
    expect(question()).toHaveAccessibleName(UNSURE);
    expect(takeUp).not.toHaveBeenCalled();
  });

  it.each<[when: string, ms: number]>([
    ['at once', 0],
    ['with little time left', 3900],
  ])('asks nothing when it hears %s that it is open nowhere', async (_when, ms) => {
    const { button } = await show(nowhereAfter(ms));
    fireEvent.click(button);
    await pass(ms + 50);
    expect(takeUp).toHaveBeenCalledExactlyOnceWith({});
    expect(question()).toBeNull();
    await pass(10_000);
    expect(question()).toBeNull();
    expect(takeUp).toHaveBeenCalledOnce();
  });

  it.each<[what: string, answer: Answer]>([
    ['never comes', never],
    ['comes too late', nowhereAfter(4500)],
  ])('asks after four seconds when the answer %s, and starts nothing', async (_what, answer) => {
    const { button } = await show(answer);
    fireEvent.click(button);
    await pass(3999);
    expect(question()).toBeNull();
    expect(button).toHaveAttribute('aria-busy', 'true');
    await pass(1);
    expect(question()).not.toBeNull();
    expect(button).toHaveAttribute('aria-busy', 'false');
    await pass(10_000);
    expect(question()).toHaveAccessibleName(UNSURE);
    expect(takeUp).not.toHaveBeenCalled();
  });

  it('asks while the background service is away, and looks again the next time', async () => {
    const { button, connection } = await show();
    act(() => connection.scenarios.dropConnection(5000));
    fireEvent.click(button);
    await pass(100);
    expect(question()).toHaveAccessibleName(UNSURE);
    choose('取消');
    await pass(5000);
    expect(question()).toBeNull();
    expect(takeUp).not.toHaveBeenCalled();

    fireEvent.click(button);
    await pass(100);
    expect(question()).toBeNull();
    expect(takeUp).toHaveBeenCalledExactlyOnceWith({});
  });

  it.each<[button: string, choices: TakeUpChoice[]]>([
    ['在這裡也繼續', [{ takesOver: true }]],
    ['分岔成新的對話', [{ fork: true }]],
    ['取消', []],
  ])('does what the person chooses when nothing can say: %s', async (name, choices) => {
    const { button } = await show(() => Promise.reject(new Error('no answer')));
    fireEvent.click(button);
    await pass(100);
    expect(takeUp).not.toHaveBeenCalled();
    choose(name);
    await pass(100);
    expect(question()).toBeNull();
    expect(takeUp.mock.calls.map(([choice]) => choice)).toEqual(choices);
  });
});
