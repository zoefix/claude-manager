// The waiting list of a conversation with Codex: what waits can be told while it works, and what it
// was given is on its way to being read, no longer the person's to take back.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { QueuedMessage, QueuedStage } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { announce } from '@/ui/LiveRegion';
import { toastQueue } from '@/ui/Toast';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { WaitingList } from './WaitingList';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));
vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));

const TELL = '現在就告訴它';
let tab: AgentTab;

const waits = (text: string, stage?: QueuedStage): QueuedMessage => ({
  id: `id-${text}`,
  key: `key-${text}`,
  text,
  images: [],
  isFailed: false,
  ...(stage ? { stage } : {}),
});
const holds = (...queue: QueuedMessage[]) => tab.says((log) => log.setQueue(queue));
const told = () => tab.fake.sent('chat.desktopCommand') as { action: { kind: string } }[];
const tellButton = () => screen.queryByRole('button', { name: TELL });
const row = (text: string) => screen.getByText(text).closest('li') as HTMLElement;

/** A turn runs in a conversation with `provider`, and `queue` waits for it. */
async function working(provider: Provider, ...queue: QueuedMessage[]) {
  tab = await openAgentTab(provider);
  tab.fake.answer('chat.desktopCommand', () => null);
  tab.shows({});
  tab.says((log) => {
    log.setStatus({ state: 'replying', turnStartedAt: '2026-12-24T07:00:00Z' });
    log.setQueue(queue);
  });
  const nothing = vi.fn();
  const view = renderWithProviders(
    <WaitingList
      tabId={tab.id}
      onTakeBack={nothing}
      onDiscard={nothing}
      onSendNow={nothing}
      onEmptied={nothing}
    />,
  );
  await screen.findByRole('region', { name: '等待中的訊息' });
  return view;
}

beforeEach(() => {
  vi.mocked(announce).mockClear();
  toastQueue.clear();
});
afterEach(closeAgentTabs);

describe('what waits for Codex', () => {
  it('can be told right away, beside stopping the turn for it', async () => {
    const { user } = await working('codex', waits('one'), waits('two'));
    expect(screen.getByText('2 則等待中 · 這一輪結束後送出')).toBeVisible();
    expect(screen.getByRole('button', { name: '立即送出' })).toBeVisible();
    await user.click(tellButton() as HTMLElement);
    expect(told().map(({ action }) => action)).toEqual([{ kind: 'tellNow' }]);
    expect(tab.sent()).toEqual([]);
  });

  it('says so when it could not be told', async () => {
    const { user } = await working('codex', waits('one'));
    tab.fake.answer('chat.desktopCommand', () => {
      throw { code: 'busy', message: 'not ready', params: { reason: 'notReady' } };
    });
    await user.click(tellButton() as HTMLElement);
    expect(await screen.findByText('沒能告訴它，訊息還在等待')).toBeInTheDocument();
  });

  it('is on its way once Codex has it, and cannot be taken back any more', async () => {
    await working('codex', waits('one'), waits('two'));
    holds(waits('one', 'handed'), waits('two'));
    expect(screen.getByText('1 則等待中 · 這一輪結束後送出')).toBeVisible();
    expect(within(row('one')).getByText('下一步就會讀')).toBeVisible();
    expect(within(row('one')).queryByRole('button')).toBeNull();
    expect(within(row('two')).getAllByRole('button')).toHaveLength(2);
    await waitFor(() => expect(announce).toHaveBeenCalledWith('1 則已送到 · 下一步就會讀'));
    // All of them there, the list's own line says it for each.
    holds(waits('one', 'handed'), waits('two', 'handed'));
    expect(screen.getByText('2 則已送到 · 下一步就會讀')).toBeVisible();
    expect(within(row('one')).queryByText('下一步就會讀')).toBeNull();
    expect(tellButton()).toBeNull();
    expect(screen.getByRole('button', { name: '立即送出' })).toBeVisible();
  });

  it.each<[QueuedStage, string]>([
    ['interrupting', '1 則已送到 · 正在停止，接著就送出'],
    ['compacting', '1 則已送到 · 壓縮完對話就會讀'],
  ])('says what comes before it is read: %s', async (stage, said) => {
    await working('codex', waits('one', stage));
    expect(screen.getByText(said)).toBeVisible();
  });

  it('is not offered to be told what cannot be, or was asked for before', async () => {
    await working('codex', waits('/compact'), waits('/tidy it'), waits('one', 'waiting'));
    // Words like any other, until there is a skill of that name.
    expect(tellButton()).not.toBeNull();
    tab.shows({ commands: [{ name: 'tidy', description: '', isSkill: true }] });
    expect(tellButton()).toBeNull();
    expect(screen.getByText('3 則等待中 · 這一輪結束後送出')).toBeVisible();
    expect(within(row('one')).getAllByRole('button')).toHaveLength(2);
    holds(waits('/clear'));
    expect(tellButton()).not.toBeNull();
  });

  it('cannot be told while the conversation is compacted, or with no turn', async () => {
    await working('codex', waits('one'));
    expect(tellButton()).not.toBeNull();
    tab.shows({ compactingSince: '2026-12-24T07:00:10Z' });
    expect(tellButton()).toBeNull();
    tab.shows({});
    tab.says((log) => log.setStatus({ state: 'idle' }, ['turnStartedAt']));
    expect(tellButton()).toBeNull();
  });
});

it('waits for the turn with Claude', async () => {
  await working('claude', waits('one'));
  expect(tellButton()).toBeNull();
  expect(screen.getByRole('button', { name: '立即送出' })).toBeVisible();
});
