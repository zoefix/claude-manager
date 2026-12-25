import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetMoveEnd, moveEnded, sayMoveEnd } from '@/features/accounts/disk/moveEnds';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { LinkedWindowInfo, NoticePlace } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import { queryKeys } from '@/ipc/queryKeys';
import type { DiskMoveOutcome } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { NoticePlaces } from './NoticePlaces';

const LISTED = workConversation(5);
const GONE = '0192f7a0-0006-7000-8001-0000000000ff';
const RESEARCH_LISTED = '0192f7a0-0006-7000-8004-000000000002';

const sample = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
  vi.restoreAllMocks();
});

function open(connection = sample(), linked: LinkedWindowInfo | null = null) {
  const view = renderWithProviders(
    <LinkedWindowProvider value={linked}>
      <NoticePlaces />
    </LinkedWindowProvider>,
    { connection, path: '/hardware' },
  );
  dispose = view.unmount;
  const path = () => view.router.state.location.pathname;
  return {
    ...view,
    path,
    leadsTo: (pathname: string) => waitFor(() => expect(path()).toBe(pathname)),
    press: (place: NoticePlace) => act(() => connection.host.simulateNoticeOpen(place)),
  };
}

/** The account's tabs, as the sessions they hold. */
const sessions = (slot: number) => {
  const { order, tabs } = useTerminalStore.getState();
  return (order[slot] ?? []).map((id) => tabs[id]?.resume);
};

const PAGES: [place: NoticePlace, pathname: string, search: object][] = [
  [
    { kind: 'goal', project: 'p1', goal: 'g1' },
    '/team',
    { project: 'p1', tab: 'chat', goal: 'g1' },
  ],
  [
    { kind: 'goal', project: 'p1', goal: 'g1', task: 't1' },
    '/team',
    { project: 'p1', tab: 'chat', goal: 'g1', task: 't1' },
  ],
  [{ kind: 'crew', project: 'p1' }, '/team', { project: 'p1', tab: 'chat' }],
  [{ kind: 'crew' }, '/team', { tab: 'chat' }],
  [{ kind: 'lineup' }, '/team', { tab: 'lineup' }],
  [{ kind: 'notificationSettings' }, '/settings/notifications', {}],
];

describe('where the notice window leads', () => {
  it.each(PAGES)('is the page of %j', async (place, pathname, search) => {
    const { leadsTo, press, router } = open();
    press(place);
    await leadsTo(pathname);
    expect(router.state.location.search).toEqual(search);
  });

  it('is the window as it is for the app itself', async () => {
    const connection = sample();
    const take = vi.spyOn(connection.host, 'takeNoticePlace');
    const { path, press } = open(connection);
    await waitFor(() => expect(take).toHaveBeenCalledTimes(1));
    press({ kind: 'app' });
    await waitFor(() => expect(take).toHaveBeenCalledTimes(2));
    await expect(take.mock.results[1]?.value).resolves.toEqual({ kind: 'app' });
    expect(path()).toBe('/hardware');
  });

  it('is taken once the page is there, and only once', async () => {
    const connection = sample();
    connection.host.simulateNoticeOpen({ kind: 'lineup' });
    const { leadsTo } = open(connection);
    await leadsTo('/team');
    expect(await connection.host.takeNoticePlace()).toBeNull();
  });

  it('is gone to again when it is asked for again', async () => {
    const { leadsTo, press, router } = open();
    press({ kind: 'lineup' });
    await leadsTo('/team');
    act(() => router.history.push('/hardware'));
    await leadsTo('/hardware');
    press({ kind: 'lineup' });
    await leadsTo('/team');
  });

  it('is not a linked window’s to take', async () => {
    const connection = sample();
    const take = vi.spyOn(connection.host, 'takeNoticePlace');
    const { path, press, queryClient } = open(connection, mockLinkedWindow('Ada'));
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    press({ kind: 'lineup' });
    expect(take).not.toHaveBeenCalled();
    expect(path()).toBe('/hardware');
  });
});

describe('a conversation opened from a card', () => {
  const chat = (session: string, instance: string = ids.work): NoticePlace => ({
    kind: 'chat',
    chat: { instance, session },
  });

  it('comes on screen in the tab it has', async () => {
    const openTab = (resume: string) =>
      useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true, resume });
    const holder = openTab(LISTED);
    openTab(workConversation(6));
    const { leadsTo, press } = open();
    press(chat(LISTED));
    await leadsTo('/accounts/1');
    await waitFor(() => expect(useTerminalStore.getState().active[1]).toBe(holder));
    expect(sessions(1)).toHaveLength(2);
  });

  it('is taken up in a new tab when it has none', async () => {
    const { leadsTo, press } = open();
    press(chat(LISTED));
    await leadsTo('/accounts/1');
    await waitFor(() => expect(sessions(1)).toEqual([LISTED]));
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('is taken up without asking in a stopped account, as from its row in the list', async () => {
    const { leadsTo, press } = open();
    press(chat(RESEARCH_LISTED, ids.research));
    await leadsTo('/accounts/4');
    await waitFor(() => expect(sessions(4)).toEqual([RESEARCH_LISTED]));
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('leaves the account’s page as it is when it is gone', async () => {
    const { leadsTo, press, queryClient } = open();
    press(chat(GONE));
    await leadsTo('/accounts/1');
    const index = queryKeys.conversationIndex(ids.work);
    await waitFor(() => expect(queryClient.getQueryData(index)).toBeDefined());
    await waitFor(() => expect(queryClient.isFetching({ queryKey: index })).toBe(0));
    expect(sessions(1)).toEqual([]);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });
});

describe('an account opened from a card', () => {
  it('shows its page, and asks for nothing while it is signed in', async () => {
    const { leadsTo, press } = open();
    press({ kind: 'account', instance: ids.work });
    await leadsTo('/accounts/1');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('signs in again there when that ended', async () => {
    const connection = sample();
    connection.scenarios.engines(2, 'cliEnded');
    const { leadsTo, press } = open(connection);
    press({ kind: 'account', instance: ids.personal });
    await leadsTo('/accounts/2');
    const sheet = await screen.findByRole('dialog');
    expect(within(sheet).getByRole('heading', { name: '登入 CLI' })).toBeVisible();
  });

  it('signs in to Codex there when the card is about that', async () => {
    const connection = sample();
    connection.scenarios.codex.play(2, 'ended');
    const { leadsTo, press } = open(connection);
    press({ kind: 'account', instance: ids.personal, provider: 'codex' });
    await leadsTo('/accounts/2');
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
  });

  it('signs in to the one each card is about where both ended', async () => {
    const connection = sample();
    connection.scenarios.engines(2, 'cliEnded');
    connection.scenarios.codex.play(2, 'ended');
    connection.scenarios.codex.signInEnds('waits');
    const { press } = open(connection);
    const codex = { name: '登入 Personal 的 Codex' };
    press({ kind: 'account', instance: ids.personal, provider: 'codex' });
    expect(await screen.findByRole('dialog', codex)).toBeVisible();
    press({ kind: 'account', instance: ids.personal });
    expect(await screen.findByRole('heading', { name: '登入 CLI' })).toBeVisible();
    expect(screen.queryByRole('dialog', codex)).toBeNull();
    press({ kind: 'account', instance: ids.personal, provider: 'codex' });
    expect(await screen.findByRole('dialog', codex)).toBeVisible();
    expect(screen.queryByRole('heading', { name: '登入 CLI' })).toBeNull();
  });

  it.each([
    ['Codex', 'cliEnded', 'signedIn', { provider: 'codex' }],
    ['Claude', 'both', 'ended', {}],
  ] as const)(
    'asks for nothing while the one its card is about is signed in (%s)',
    async (_who, claude, codex, about) => {
      const connection = sample();
      connection.scenarios.engines(2, claude);
      connection.scenarios.codex.play(2, codex);
      const { leadsTo, press } = open(connection);
      press({ kind: 'account', instance: ids.personal, ...about });
      await leadsTo('/accounts/2');
      expect(screen.queryByRole('dialog')).toBeNull();
    },
  );

  it('is every account’s page when it is gone', async () => {
    const { leadsTo, press } = open();
    press({ kind: 'account', instance: GONE });
    await leadsTo('/accounts');
  });
});

describe('an account opened once its sandbox moved', () => {
  const place = (trouble?: DiskMoveOutcome): NoticePlace => ({
    kind: 'diskMove',
    instance: ids.research,
    ...(trouble ? { trouble } : {}),
  });
  const full: DiskMoveOutcome = {
    kind: 'failed',
    error: {
      code: 'disk_move_failed',
      message: 'disk full',
      params: { account: 'Research', path: '/Volumes/T7/CM', reason: 'target_full' },
    },
  };

  afterEach(() => forgetMoveEnd(ids.research));

  it('shows its page alone when that went well', async () => {
    const { leadsTo, press } = open();
    press(place());
    await leadsTo('/accounts/4');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('shows the sheet that says why it did not move, in an app opened since', async () => {
    const { leadsTo, press } = open();
    press(place(full));
    await leadsTo('/accounts/4');
    const sheet = within(await screen.findByRole('dialog', { name: '搬移「Research」的沙箱' }));
    expect(sheet.getByText(/搬移時「T7」寫滿了/)).toBeVisible();
  });

  it('shows it in place of the toast that said it', async () => {
    moveEnded(ids.research, full, sampleInstance('research').status);
    const { press } = open();
    act(() => sayMoveEnd(ids.research, { title: '沒有搬過去' }, { timeout: 0 }));
    press(place(full));
    await screen.findByRole('dialog', { name: '搬移「Research」的沙箱' });
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('shows there what the account did not start for', async () => {
    const { press } = open();
    press(place({ kind: 'startFailed', error: { code: 'vm_start_failed', message: 'no' } }));
    const sheet = within(await screen.findByRole('dialog', { name: '搬移「Research」的沙箱' }));
    expect(sheet.getByText('「Research」在新位置沒能啟動')).toBeVisible();
  });
});

describe('a plugin opened from a card', () => {
  it('shows its page', async () => {
    const { leadsTo, press } = open();
    press({ kind: 'plugin', plugin: pluginIdOf('quota-radar'), page: 'main' });
    await leadsTo('/plugins/quota-radar/main');
  });

  it('is the plugins’ settings when it is gone', async () => {
    const { leadsTo, press } = open();
    press({ kind: 'plugin', plugin: pluginIdOf('never-installed') });
    await leadsTo('/settings/plugins');
  });
});
