import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexQuota } from '@/ipc/mock/accountQuota';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import { useInstanceById } from '@/ipc/queries';
import type { Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountQuota } from './AccountQuota';

const HOUR = 3_600_000;

let leave = () => {};
afterEach(() => {
  leave();
  leave = () => {};
});

function Quota({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? (
    <>
      <span>{view.instance.name}</span>
      <AccountQuota view={view} />
    </>
  ) : null;
}

interface Scene {
  /** Personal unless said otherwise. */
  id?: string;
  codex?: MockCodexCase;
  quota?: MockCodexQuota;
  readAgo?: number;
  language?: Language;
  prepare?: (connection: MockConnection) => void;
}

async function show({ id = ids.personal, codex, quota, readAgo, language, prepare }: Scene = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { scenarios } = connection;
  if (codex) scenarios.codex.play(2, codex);
  if (quota) scenarios.quotas.codex(quota, readAgo);
  prepare?.(connection);
  const rendered = renderWithProviders(<Quota id={id} />, {
    connection,
    ...(language ? { language } : {}),
  });
  leave = rendered.unmount;
  await screen.findByText(id === ids.personal ? 'Personal' : 'Research');
  return { ...rendered, connection };
}

const groups = () =>
  screen.queryAllByRole('group').map((group) => group.getAttribute('aria-label'));

const group = (name: string) => screen.findByRole('group', { name });

/** What the bars of a group say, as a screen reader has them. */
const bars = (of: HTMLElement) =>
  within(of)
    .getAllByRole('meter')
    .map((meter) => meter.getAttribute('aria-valuetext'));

describe('the quotas on an account’s card', () => {
  it('has a line for each of the two, named', async () => {
    await show({ codex: 'signedIn' });
    const claude = await group('Claude 的額度');
    const codex = await group('Codex 的額度');
    expect(groups()).toEqual(['Claude 的額度', 'Codex 的額度']);
    expect(within(claude).getByText('Claude')).toBeVisible();
    expect(within(codex).getByText('Codex')).toBeVisible();
    expect(bars(claude)).toEqual([
      expect.stringMatching(/^5 小時額度已用 93%，快用完了，.*恢復，4 分鐘前讀取$/),
      expect.stringMatching(/^每週額度已用 71%，.*恢復，4 分鐘前讀取$/),
    ]);
    expect(bars(codex)).toEqual([
      expect.stringMatching(/^5 小時額度已用 23%，3 小時 1\d 分後恢復，4 分鐘前讀取$/),
      expect.stringMatching(/^每週額度已用 41%，.*恢復，4 分鐘前讀取$/),
    ]);
    // Neither is old, so no line says when it was read.
    expect(screen.queryByText(/讀取/)).toBeNull();
  });

  it('names nobody on the card of an account with one of them', async () => {
    await show();
    const claude = await group('Claude 的額度');
    expect(groups()).toEqual(['Claude 的額度']);
    expect(within(claude).queryByText('Claude')).toBeNull();
    expect(within(claude).getAllByRole('meter')).toHaveLength(2);
    expect(screen.queryByText(/Codex/)).toBeNull();
  });

  it('is Codex’s line alone for an account with Codex alone', async () => {
    await show({ codex: 'signedIn', prepare: (it) => it.scenarios.codex.takeClaudeOut(2) });
    const codex = await group('Codex 的額度');
    expect(groups()).toEqual(['Codex 的額度']);
    expect(within(codex).queryByText('Codex')).toBeNull();
    expect(bars(codex)).toHaveLength(2);
  });

  it('has a week alone where there is no other window', async () => {
    await show({ codex: 'signedIn', quota: 'pro' });
    const codex = await group('Codex 的額度');
    expect(bars(codex)).toEqual([expect.stringMatching(/^每週額度已用 64%/)]);
    expect(within(codex).queryByText('5 小時')).toBeNull();
  });

  it('says how long a window of another length is', async () => {
    await show({ codex: 'signedIn', quota: 'free' });
    expect(bars(await group('Codex 的額度'))).toEqual([expect.stringMatching(/^每月額度已用 86%/)]);
  });

  it.each([
    ['signedInKey', undefined],
    ['signedOut', undefined],
    ['signedIn', 'none'],
  ] as const)('has no line for a Codex with no quota (%s, %s)', async (codex, quota) => {
    await show({ codex, ...(quota ? { quota } : {}) });
    await group('Claude 的額度');
    expect(groups()).toEqual(['Claude 的額度']);
  });

  it('says of Codex that it is used up and when there is more, and leaves Claude’s as it is', async () => {
    await show({ codex: 'signedIn', quota: 'full' });
    const codex = await group('Codex 的額度');
    expect(bars(codex)[0]).toMatch(/^5 小時額度已用完，4\d 分鐘後恢復/);
    expect(within(codex).getByText('已滿')).toBeVisible();
    expect(bars(await group('Claude 的額度'))[0]).toMatch(/^5 小時額度已用 93%/);
  });

  it('tells what the company allows from the account’s own quota', async () => {
    await show({ codex: 'signedIn', quota: 'workspace' });
    const codex = await group('Codex 的額度');
    expect(within(codex).getByText('公司或工作區的上限到了')).toBeVisible();
    expect(bars(codex)).toEqual([expect.stringMatching(/^每週額度已用 38%/)]);
    expect(within(codex).queryByText('已滿')).toBeNull();
  });

  it('says when an old reading was taken, on that line alone', async () => {
    await show({ codex: 'signedIn', quota: 'plus', readAgo: 20 * HOUR });
    const codex = await group('Codex 的額度');
    expect(within(codex).getByText('20 小時前讀取')).toBeVisible();
    expect(within(await group('Claude 的額度')).queryByText(/讀取/)).toBeNull();
  });

  it('says when it was read once Linux is off, however short ago', async () => {
    const { connection } = await show({ codex: 'signedIn' });
    await group('Codex 的額度');
    expect(screen.queryByText(/讀取/)).toBeNull();
    await act(() =>
      connection.client.call('instance.stop', { instance: ids.personal, force: true }),
    );
    await waitFor(() => expect(screen.getAllByText('4 分鐘前讀取')).toHaveLength(2));
  });

  it.each([
    ['zh-CN', 'Codex 的额度', '公司或工作区的上限到了', '每周'],
    ['en', 'Codex usage', 'Company or workspace limit reached', 'Weekly'],
    ['ja', 'Codex の使用量', '会社またはワークスペースの上限に達しました', '週間'],
  ] as const)('says it in %s', async (language, name, limit, week) => {
    await show({ codex: 'signedIn', quota: 'workspace', language });
    const codex = await group(name);
    expect(within(codex).getByText(limit)).toBeVisible();
    expect(within(codex).getByText(week)).toBeVisible();
  });
});
