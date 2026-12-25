import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { codexCase, type MockCodexCase } from '@/ipc/mock/codex/cases';
import type { InstanceId, InstanceQuota, InstanceView } from '@/ipc/types';
import { pretendWindowShown, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OverviewPage } from '../OverviewPage';

const MINUTE = 60_000;

let leave = () => {};
beforeEach(() => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
});
afterEach(() => {
  leave();
  leave = () => {};
  vi.restoreAllMocks();
});

const nameOf = (slot: number) => `Account ${slot}`;
const linkOf = (slot: number) => ({ name: new RegExp(`^${nameOf(slot)}(?!\\d)`) });

/** Accounts of both, with Codex as said, all running unless said otherwise. */
function accounts(
  count: number,
  { codex = 'signedIn', isRunning = true }: { codex?: MockCodexCase; isRunning?: boolean } = {},
): InstanceView[] {
  const sample = sampleInstance('personal');
  return Array.from({ length: count }, (_, index) => ({
    instance: {
      ...sample.instance,
      id: `account-${index + 1}`,
      slot: index + 1,
      name: nameOf(index + 1),
      sortOrder: index,
      hasClaude: true,
      hasCodex: true,
    },
    status: {
      ...sample.status,
      state: { kind: isRunning ? 'running' : 'stopped' },
      codex: codexCase(codex, sample.status.since) ?? undefined,
    },
  }));
}

/** The overview of these accounts, and what was asked of the daemon about each's quota. */
async function overview(views: InstanceView[], readAgo = 3 * 60 * MINUTE) {
  const connection: MockConnection = createMockConnection({ live: false, latency: 0 });
  const { client } = connection;
  const real = client.call.bind(client);
  const readAt = new Map<InstanceId, number>();
  const refreshed: InstanceId[] = [];
  const looked = new Set<InstanceId>();
  let isAnswering = true;
  client.call = (async (method: string, params: { instance: InstanceId }) => {
    if (method === 'instance.list') return structuredClone(views);
    if (method === 'instance.quota') {
      looked.add(params.instance);
      const at = readAt.get(params.instance) ?? Date.now() - readAgo;
      const quota: InstanceQuota = {
        fiveHour: null,
        weekly: null,
        readAt: null,
        codex: {
          windows: [{ kind: 'weekly', percent: 40, minutes: 10_080 }],
          isReached: false,
          readAt: new Date(at).toISOString(),
        },
      };
      return quota;
    }
    if (method === 'codex.refresh') {
      refreshed.push(params.instance);
      if (!isAnswering) throw new Error('its service did not start');
      readAt.set(params.instance, Date.now());
      return codexCase('signedIn', new Date().toISOString());
    }
    return real(method as 'chat.hello', params as never);
  }) as typeof client.call;
  // The list that comes with the connection would show the sample's accounts first.
  const subscribe = client.subscribe.bind(client);
  client.subscribe = (listener) =>
    subscribe((event) =>
      listener(
        event.event === 'snapshot'
          ? { ...event, data: { ...event.data, instances: structuredClone(views) } }
          : event,
      ),
    );
  const rendered = renderWithProviders(<OverviewPage />, { connection });
  leave = rendered.unmount;
  await screen.findByRole('link', linkOf(1));
  await waitFor(() => expect(looked.size).toBe(views.length));
  return {
    ...rendered,
    refreshed,
    fail: () => {
      isAnswering = false;
    },
  };
}

const row = (slot: number) => {
  const found = screen.getByRole('link', linkOf(slot)).closest('li');
  if (!found) throw new Error(`no row of account ${slot}`);
  return found;
};

/** Longer than a look takes to settle. */
const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 600)));

describe('whose quota is asked for on the overview', () => {
  it('is that of one of ten accounts: the one somebody points at', async () => {
    const { user, refreshed } = await overview(accounts(10));
    // All ten show what was read last, and nobody was asked for it.
    await waitFor(() => expect(screen.getAllByText('3 小時前讀取')).toHaveLength(10));
    await settle();
    expect(refreshed).toEqual([]);

    await user.hover(row(7));
    await waitFor(() => expect(refreshed).toEqual(['account-7']));
    await waitFor(() => expect(screen.getAllByText('3 小時前讀取')).toHaveLength(9));
    // What it says now is new: staying there asks for nothing more.
    await settle();
    expect(refreshed).toEqual(['account-7']);

    await user.hover(row(2));
    await waitFor(() => expect(refreshed).toEqual(['account-7', 'account-2']));
  });

  it('is that of the one the keyboard is on', async () => {
    const { refreshed } = await overview(accounts(10));
    act(() => screen.getByRole('link', linkOf(4)).focus());
    await waitFor(() => expect(refreshed).toEqual(['account-4']));
  });

  it('is nobody’s for a pointer that only crosses the list', async () => {
    const { refreshed } = await overview(accounts(10));
    const crossed = Array.from({ length: 10 }, (_, index) => row(index + 1));
    for (const each of crossed) {
      fireEvent.pointerEnter(each);
      fireEvent.pointerLeave(each);
    }
    await settle();
    expect(refreshed).toEqual([]);
  });

  it('is that of the only account with Codex, with nobody pointing at it', async () => {
    const { refreshed } = await overview(accounts(1));
    await waitFor(() => expect(refreshed).toEqual(['account-1']));
  });

  it('is nobody’s while the window is not in front', async () => {
    vi.mocked(document.hasFocus).mockReturnValue(false);
    const { user, refreshed } = await overview(accounts(3));
    await user.hover(row(2));
    await settle();
    expect(refreshed).toEqual([]);

    vi.mocked(document.hasFocus).mockReturnValue(true);
    act(() => void window.dispatchEvent(new Event('focus')));
    await waitFor(() => expect(refreshed).toEqual(['account-2']));
  });

  it('is nobody’s while the window is put away', async () => {
    const { user, refreshed } = await overview(accounts(3));
    act(() => pretendWindowShown(false));
    await user.hover(row(2));
    await settle();
    expect(refreshed).toEqual([]);
  });

  it.each([
    ['is off', accounts(1, { isRunning: false })],
    ['has a Codex nobody is signed in to', accounts(1, { codex: 'signedOut' })],
    ['has one with a key, which has no quota', accounts(1, { codex: 'signedInKey' })],
    ['is still installing it', accounts(1, { codex: 'installing' })],
  ])('is not that of an account that %s', async (_, views) => {
    const { user, refreshed } = await overview(views);
    await user.hover(row(1));
    await settle();
    expect(refreshed).toEqual([]);
  });

  it('is not asked for again while what was read is new', async () => {
    const { user, refreshed } = await overview(accounts(1), 5 * MINUTE);
    await user.hover(row(1));
    await settle();
    expect(refreshed).toEqual([]);
  });

  it('leaves what was read last where nobody answers, and does not ask on and on', async () => {
    const { user, refreshed, fail } = await overview(accounts(2));
    fail();
    await user.hover(row(1));
    await waitFor(() => expect(refreshed).toEqual(['account-1']));
    await settle();
    expect(refreshed).toEqual(['account-1']);
    expect(screen.getAllByText('3 小時前讀取')).toHaveLength(2);
  });
});
