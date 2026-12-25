import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { NewAccountSheet } from '@/features/accounts/NewAccountSheet';
import { fill } from '@/features/proxies/proxyTestKit';
import { createMockConnection } from '@/ipc/mock';
import type { ProxyReports } from '@/ipc/proxyChecks';
import { queryKeys } from '@/ipc/queryKeys';
import type { ChatHelloReply, ProxyCheck, RecheckProxy } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  setUiPreferences({ newAccountProviders: [] });
});

const EXIT: ProxyCheck = {
  exitIp: '203.0.113.7',
  country: 'US',
  location: {
    country: 'United States',
    countryCode: 'US',
    region: 'California',
    city: 'Los Angeles',
    timezone: 'America/Los_Angeles',
    source: 'ipwho.is',
  },
  latencyMs: 80,
};
/** Where the same proxy comes out for sites it sends another way than Claude's. */
const OTHER_EXIT: ProxyCheck = { ...EXIT, exitIp: '198.51.100.7', country: 'JP', location: null };

async function openSheet({ canCodex = true } = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: never) => {
    // No account is made before its proxy was tested, which takes the simulated one a while.
    if (method === 'proxy.recheck') {
      const { providers } = params as RecheckProxy;
      return providers && !providers.includes('claude') ? OTHER_EXIT : EXIT;
    }
    const answer = await real(method as 'chat.hello', params);
    if (method !== 'chat.hello' || canCodex) return answer;
    const { capabilities, ...rest } = answer as ChatHelloReply;
    return { ...rest, capabilities: capabilities.filter((each) => each !== 'codex') };
  }) as typeof connection.client.call;
  const call = vi.spyOn(connection.client, 'call');
  const { user, queryClient, unmount } = renderWithProviders(
    <NewAccountSheet isOpen onOpenChange={() => {}} />,
    { connection },
  );
  dispose = unmount;
  const sheet = within(await screen.findByRole('dialog', { name: '新增帳號' }));
  await fill(user, sheet.getByRole('textbox', { name: '名稱' }), 'Side Project');
  const button = () => sheet.getByRole('button', { name: '建立帳號' });
  const create = async () => {
    await user.click(button());
    await waitFor(() => expect(call).toHaveBeenCalledWith('instance.create', expect.anything()));
    return call.mock.calls.find(([method]) => method === 'instance.create')?.[1];
  };
  const made = async () => {
    const views = await connection.client.call('instance.list', null);
    return views.find((view) => view.instance.name === 'Side Project');
  };
  const reports = () => queryClient.getQueryData<ProxyReports>(queryKeys.proxyReports) ?? {};
  return { sheet, user, create, call, made, button, reports };
}

/** The two, once they can be chosen. */
async function choicesOf(sheet: Awaited<ReturnType<typeof openSheet>>['sheet']) {
  const group = await sheet.findByRole('group', { name: '程式助手' });
  const claude = within(group).getByRole('checkbox', { name: 'Claude' });
  const codex = within(group).getByRole('checkbox', { name: 'Codex' });
  return { group, claude, codex };
}

describe('the agents of a new account', () => {
  it('are Claude alone until somebody says otherwise, and that goes unsaid', async () => {
    const { sheet, create } = await openSheet();
    const { group, claude, codex } = await choicesOf(sheet);
    expect(claude).toBeChecked();
    expect(codex).not.toBeChecked();
    expect(group).toHaveAccessibleDescription('用 Claude 帳號登入');
    const asked = await create();
    expect(asked).not.toHaveProperty('hasClaude');
    expect(asked).not.toHaveProperty('hasCodex');
  });

  it('can be both, each with a sign-in of its own', async () => {
    const { sheet, user, create, made } = await openSheet();
    const { group, codex } = await choicesOf(sheet);
    await user.click(codex);
    expect(group).toHaveAccessibleDescription('各自登入，共用一個沙箱');
    const asked = await create();
    expect(asked).toMatchObject({ name: 'Side Project', hasCodex: true });
    expect(asked).not.toHaveProperty('hasClaude');
    const { instance } = (await made()) ?? {};
    expect(instance).toMatchObject({ hasClaude: true, hasCodex: true });
    const notice = await screen.findByRole('alertdialog', { name: /^已建立 Side Project/ });
    expect(notice).toHaveAccessibleName(
      `已建立 Side Project，終端機指令是 claude${instance?.slot}、codex${instance?.slot}`,
    );
  });

  it('can be Codex alone, and nothing is asked about Claude Code then', async () => {
    const { sheet, user, create, made } = await openSheet();
    const { group, claude, codex } = await choicesOf(sheet);
    await user.click(sheet.getByRole('button', { name: '進階' }));
    await user.click(await sheet.findByRole('button', { name: /Claude Code 版本/ }));
    await user.click(await screen.findByRole('option', { name: '指定版本' }));
    expect(sheet.getByRole('textbox', { name: '版本號碼' })).toBeVisible();
    await user.click(codex);
    await user.click(claude);
    expect(group).toHaveAccessibleDescription('用 ChatGPT 帳號登入');
    expect(sheet.queryByText(/Claude Code|版本號碼/)).toBeNull();
    // A version left empty stands in nobody's way where there is no Claude Code.
    const asked = await create();
    expect(asked).toMatchObject({ hasClaude: false, hasCodex: true });
    expect(asked).not.toHaveProperty('claudeVersion');
    const view = await made();
    expect(view?.instance).toMatchObject({ hasClaude: false, hasCodex: true });
    expect(view?.status.codex?.setup).toEqual({ kind: 'waiting' });
    const command = `終端機指令是 codex${view?.instance.slot}`;
    expect(await screen.findByText(new RegExp(`${command}$`))).toBeVisible();
  });

  it('have the proxy tested for them, and nobody is told what was found for others', async () => {
    const { sheet, user, create, call, made, reports } = await openSheet();
    const { claude, codex } = await choicesOf(sheet);
    expect(await sheet.findByText(/^出口在美國/)).toBeVisible();
    await user.click(codex);
    expect(await sheet.findByText(/^出口在美國/)).toBeVisible();
    await user.click(claude);
    expect(await sheet.findByText(/^出口在日本/)).toBeVisible();
    const asked = call.mock.calls.filter(([method]) => method === 'proxy.recheck');
    expect(asked.map(([, params]) => (params as RecheckProxy).providers)).toEqual([
      undefined,
      ['claude', 'codex'],
      ['codex'],
    ]);

    // Nobody chosen: what was found last stays, for want of anybody to ask for.
    await user.click(codex);
    expect(sheet.getByText(/^出口在日本/)).toBeVisible();
    await user.click(codex);
    expect(await create()).toMatchObject({ timezone: 'Asia/Tokyo', followProxyRegion: true });
    expect(call.mock.calls.filter(([method]) => method === 'proxy.recheck')).toHaveLength(3);
    // The first one there: its workspace knows the exit from the start.
    const proxyId = (await made())?.instance.proxyId ?? '';
    await waitFor(() => expect(reports()[proxyId]?.exitIp).toBe(OTHER_EXIT.exitIp));
  });

  it('are those of the last account that was made, not of one given up', async () => {
    const first = await openSheet();
    const given = await choicesOf(first.sheet);
    await first.user.click(given.codex);
    dispose();

    const second = await openSheet();
    const picked = await choicesOf(second.sheet);
    expect(picked.claude).toBeChecked();
    expect(picked.codex).not.toBeChecked();
    await second.user.click(picked.codex);
    await second.user.click(picked.claude);
    await second.create();
    await waitFor(async () => expect(await second.made()).toBeDefined());
    dispose();

    const third = await openSheet();
    const { group, claude, codex } = await choicesOf(third.sheet);
    expect(claude).not.toBeChecked();
    expect(codex).toBeChecked();
    expect(group).toHaveAccessibleDescription('用 ChatGPT 帳號登入');
    // Nobody but those it asks for is asked about, from the first test on.
    await waitFor(() =>
      expect(third.call).toHaveBeenCalledWith('proxy.recheck', expect.anything()),
    );
    const asked = third.call.mock.calls.filter(([method]) => method === 'proxy.recheck');
    expect(asked.map(([, params]) => params)).toEqual([
      expect.objectContaining({ providers: ['codex'] }),
    ]);
  });

  it('are at least one', async () => {
    const { sheet, user, call, button } = await openSheet();
    const { group, claude, codex } = await choicesOf(sheet);
    await user.click(claude);
    expect(group).toHaveAccessibleDescription('至少選一個');
    expect(button()).toBeDisabled();
    await user.type(sheet.getByRole('textbox', { name: '名稱' }), '{Enter}');
    expect(call).not.toHaveBeenCalledWith('instance.create', expect.anything());
    await user.click(codex);
    expect(button()).toBeEnabled();
  });

  it('are turned on and off with the keyboard too', async () => {
    const { sheet, user } = await openSheet();
    const { claude, codex } = await choicesOf(sheet);
    codex.focus();
    await user.keyboard(' ');
    expect(codex).toBeChecked();
    expect(claude).toBeChecked();
    await user.keyboard(' ');
    expect(codex).not.toBeChecked();
  });

  it('are not asked for before the background service can run Codex', async () => {
    const { sheet, call } = await openSheet({ canCodex: false });
    await waitFor(() => expect(call).toHaveBeenCalledWith('chat.hello', expect.anything()));
    expect(sheet.queryByRole('group', { name: '程式助手' })).toBeNull();
  });

  it('are Claude alone there, whatever was picked for the last one', async () => {
    setUiPreferences({ newAccountProviders: ['codex'] });
    const { create } = await openSheet({ canCodex: false });
    const asked = await create();
    expect(asked).not.toHaveProperty('hasClaude');
    expect(asked).not.toHaveProperty('hasCodex');
  });
});
