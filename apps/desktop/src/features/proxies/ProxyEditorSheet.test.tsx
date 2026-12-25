import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { type ProxyReports, reportKey } from '@/ipc/proxyChecks';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ProxyEditorSheet } from './ProxyEditorSheet';
import {
  CHAINED_SOCKS5,
  connectionWithChainedSocks5,
  EXIT_ALONE,
  fill,
  recordCalls,
} from './proxyTestKit';

const close = () => {};

const VLESS =
  'vless://0192f7a0-0001-7000-8000-00000000abcd@sg2.example.com:443?encryption=none&security=reality&sni=www.example.com&fp=chrome&pbk=bW9jay1wdWJsaWMta2V5&sid=ab12&type=tcp&flow=xtls-rprx-vision#SG%20REALITY';
const HY2 = 'hy2://mock-secret@hy.example.net:8443?obfs=salamander&obfs-password=mock#Hy';
const PASTE_LABEL = '貼上代理伺服器網址或分享連結';
/** Text on screen, not what is kept for screen readers to announce. */
const SHOWN = { ignore: 'script, style, .visually-hidden' };

function renderEditor(
  proxyId?: string,
  connection = createMockConnection({ live: false, latency: 0 }),
) {
  const calls = recordCalls(connection, [
    'proxy.create',
    'proxy.update',
    'proxy.testDraft',
    'proxy.test',
  ]);
  const view = renderWithProviders(
    <ProxyEditorSheet isOpen onOpenChange={close} proxyId={proxyId} />,
    { connection },
  );
  return { ...view, calls };
}

/** Taipei has stored credentials, and Personal, which is running, goes through it. */
async function personalOnTaipei(): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('instance.update', {
    id: ids.personal,
    patch: { proxyId: ids.taipei },
  });
  return connection;
}

/** Every word the open sheet shows, placeholders included. */
function sheetText() {
  const placeholders = Array.from(
    document.querySelectorAll('input[placeholder]'),
    (input) => input.getAttribute('placeholder') ?? '',
  );
  return [document.body.textContent, ...placeholders].join('\n');
}

describe('ProxyEditorSheet', () => {
  it('keeps credentials in Windows Credential Manager on Windows', async () => {
    pretendPlatform('windows');
    const created = renderWithProviders(<ProxyEditorSheet isOpen onOpenChange={close} />);
    expect(await screen.findByRole('dialog', { name: '新增代理伺服器' })).toBeVisible();
    expect(sheetText()).not.toContain('鑰匙圈');
    // Nothing runs on a proxy that doesn't exist yet.
    expect(sheetText()).not.toContain('中斷');
    created.unmount();

    const edited = renderWithProviders(
      <ProxyEditorSheet isOpen onOpenChange={close} proxyId={ids.taipei} />,
      { connection: await personalOnTaipei() },
    );
    expect(await screen.findByText('儲存會中斷 Personal 目前的連線')).toBeVisible();
    expect(screen.getByLabelText('密碼')).toHaveAttribute('placeholder', '已存在認證管理員');
    expect(screen.getByText('留白則沿用認證管理員裡的密碼')).toBeVisible();
    expect(sheetText()).not.toContain('鑰匙圈');
    expect(sheetText()).not.toContain('macOS');
    edited.unmount();
  });

  it('keeps credentials in the macOS keychain on macOS', async () => {
    pretendPlatform('mac');
    const created = renderWithProviders(<ProxyEditorSheet isOpen onOpenChange={close} />);
    expect(await screen.findByRole('dialog', { name: '新增代理伺服器' })).toBeVisible();
    expect(sheetText()).not.toContain('認證管理員');
    created.unmount();

    const edited = renderWithProviders(
      <ProxyEditorSheet isOpen onOpenChange={close} proxyId={ids.taipei} />,
      { connection: await personalOnTaipei() },
    );
    expect(await screen.findByText('儲存會中斷 Personal 目前的連線')).toBeVisible();
    expect(screen.getByLabelText('密碼')).toHaveAttribute('placeholder', '已存在鑰匙圈');
    expect(screen.getByText('留白則沿用鑰匙圈裡的密碼')).toBeVisible();
    expect(screen.getByRole('button', { name: '移除帳號密碼' })).toBeVisible();
    expect(sheetText()).not.toContain('認證管理員');
    edited.unmount();
  });

  it('names Windows Credential Manager in English too', async () => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(
      <ProxyEditorSheet isOpen onOpenChange={close} proxyId={ids.taipei} />,
      { language: 'en', connection: await personalOnTaipei() },
    );
    expect(
      await screen.findByText('Leave empty to keep the password in Credential Manager'),
    ).toBeVisible();
    expect(screen.getByLabelText('Password')).toHaveAttribute(
      'placeholder',
      'Saved in Credential Manager',
    );
    expect(screen.getByText('Saving drops the open connections of Personal')).toBeVisible();
    expect(sheetText()).not.toMatch(/keychain/i);
    unmount();
  });
});

describe('whom ProxyEditorSheet tests a proxy for', () => {
  it('is the account a new one is meant for, and what was found is kept for that', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const calls = recordCalls(connection, ['proxy.testDraft']);
    const { user, queryClient, unmount } = renderWithProviders(
      <ProxyEditorSheet isOpen onOpenChange={close} providers={['codex']} />,
      { connection },
    );
    const dialog = within(await screen.findByRole('dialog', { name: '新增代理伺服器' }));
    await fill(user, dialog.getByLabelText('名稱'), 'Lisbon');
    // The server of a proxy that sends Claude another way than everybody else.
    await fill(user, dialog.getByLabelText('位址'), 'sg.example.net');
    await user.click(dialog.getByRole('button', { name: '測試連線' }));
    const found = /^已連線 · 198\.51\.100\.77/;
    expect(await dialog.findByText(found, {}, { timeout: 3000 })).toBeVisible();
    expect(calls.map(({ params }) => params.providers)).toEqual([['codex']]);

    await user.click(dialog.getByRole('button', { name: '新增' }));
    await screen.findByText('已新增代理伺服器「Lisbon」。');
    const proxies = await connection.client.call('proxy.list', null);
    const id = proxies.find((proxy) => proxy.name === 'Lisbon')?.id ?? '';
    const reports = queryClient.getQueryData<ProxyReports>(queryKeys.proxyReports) ?? {};
    expect(reports[reportKey(id, ['codex'])]?.exitIp).toBe('198.51.100.77');
    // No account goes through it yet, and most have Claude: to them it says nothing.
    expect(reports[id]).toBeUndefined();
    unmount();
  });

  it('is the accounts there where one is changed, said only when others have more', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { user, calls, queryClient, unmount } = renderEditor(ids.singapore, connection);
    const dialog = within(await screen.findByRole('dialog', { name: '編輯「Singapore」' }));
    await user.click(dialog.getByLabelText('更換連結'));
    await user.paste(HY2);
    await dialog.findByText('hy.example.net:8443');
    const test = async () => {
      const before = calls.length;
      await user.click(dialog.getByRole('button', { name: '測試連線' }));
      await waitFor(() => expect(calls.length).toBeGreaterThan(before));
      await dialog.findByText(/^已連線/, {}, { timeout: 3000 });
      return calls.at(-1);
    };
    const asked = { host: '', port: 0, credentials: null, link: HY2, front: null };
    expect(await test()).toEqual({ method: 'proxy.testDraft', params: asked });

    // Client A, the only one there, goes on with Codex alone.
    act(() => connection.scenarios.codex.takeClaudeOut(3));
    await waitFor(() => {
      const views = queryClient.getQueryData<InstanceView[]>(queryKeys.instances);
      const there = views?.filter(({ instance }) => instance.proxyId === ids.singapore);
      expect(there?.map(({ instance }) => instance.hasClaude)).toEqual([false]);
    });
    expect(await test()).toEqual({
      method: 'proxy.testDraft',
      params: { ...asked, providers: ['codex'] },
    });
    unmount();
  });
});

describe('ProxyEditorSheet with share links', () => {
  it('reads a pasted link: its server in place of the SOCKS5 fields, named after the link', async () => {
    pretendPlatform('mac');
    const { user, calls, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    const paste = within(dialog).getByLabelText(PASTE_LABEL);
    expect(paste).toHaveAttribute('placeholder', 'socks5:// · vless:// · vmess:// · hy2:// …');
    await user.click(paste);
    await user.paste(VLESS);

    expect(await within(dialog).findByText('sg2.example.com:443')).toBeVisible();
    expect(within(dialog).getByText('VLESS')).toBeVisible();
    expect(within(dialog).getByText('REALITY · Vision')).toBeVisible();
    expect(within(dialog).getByText('已讀取連結', SHOWN)).toBeVisible();
    expect(within(dialog).getByText('已讀取 VLESS 連結：sg2.example.com:443')).toHaveAttribute(
      'role',
      'status',
    );
    expect(paste).toHaveValue('');
    expect(within(dialog).getByLabelText('名稱')).toHaveValue('SG REALITY');
    expect(within(dialog).queryByLabelText('位址')).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText('密碼')).not.toBeInTheDocument();
    // The secrets stay out of everything shown.
    expect(dialog.textContent).not.toContain('0192f7a0');

    await user.click(within(dialog).getByRole('button', { name: '測試連線' }));
    expect(
      await within(dialog).findByText(/^已連線 · 203\.0\.113\.7/, {}, { timeout: 3000 }),
    ).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.testDraft',
      params: { host: '', port: 0, credentials: null, link: VLESS, front: null },
    });

    await user.click(within(dialog).getByRole('button', { name: '新增' }));
    expect(await screen.findByText('已新增代理伺服器「SG REALITY」。')).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.create',
      params: {
        name: 'SG REALITY',
        host: '',
        port: 0,
        credentials: null,
        link: VLESS,
        front: null,
      },
    });
    unmount();
  });

  it('saves with Enter while a pasted link folds the typed fields away', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    const invalid: string[] = [];
    dialog.addEventListener(
      'invalid',
      (event) => invalid.push((event.target as HTMLInputElement).name || 'field'),
      true,
    );
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste(VLESS);
    await user.click(within(dialog).getByLabelText('名稱'));
    await user.keyboard('{Enter}');
    // The empty address is the draft's to judge; the browser's own check never stops it.
    expect(invalid).toEqual([]);
    unmount();
  });

  it('keeps a name the person typed, and goes back to the fields when the link is removed', async () => {
    const { user, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    await user.type(within(dialog).getByLabelText('名稱'), 'Mine');
    const paste = within(dialog).getByLabelText(PASTE_LABEL);
    await user.click(paste);
    await user.paste(VLESS);
    expect(await within(dialog).findByText('sg2.example.com:443')).toBeVisible();
    expect(within(dialog).getByLabelText('名稱')).toHaveValue('Mine');

    await user.click(within(dialog).getByRole('button', { name: '移除連結' }));
    expect(within(dialog).getByLabelText('位址')).toBeVisible();
    expect(within(dialog).queryByText('sg2.example.com:443')).not.toBeInTheDocument();
    expect(paste).toHaveFocus();
    unmount();
  });

  it('explains a link it can’t use, in the background service’s words', async () => {
    const { user, calls, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    await user.type(within(dialog).getByLabelText('名稱'), 'Typed');
    await user.type(within(dialog).getByLabelText('位址'), 'proxy.example.com');
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste('xyz://user@host.example.com:443');
    expect(await within(dialog).findByText('無法使用這個代理連結', SHOWN)).toBeVisible();
    // The link is what was meant, so the SOCKS5 fields step aside.
    expect(within(dialog).queryByLabelText('位址')).not.toBeInTheDocument();
    expect(within(dialog).getByText(/^請確認連結完整複製/)).toBeVisible();
    expect(within(dialog).getByLabelText(PASTE_LABEL)).toHaveValue(
      'xyz://user@host.example.com:443',
    );
    // Saving waits until the link is fixed or cleared, then the fields are what is saved.
    await user.click(within(dialog).getByRole('button', { name: '新增' }));
    expect(calls.map((call) => call.method)).not.toContain('proxy.create');
    await user.clear(within(dialog).getByLabelText(PASTE_LABEL));
    expect(within(dialog).queryByText('無法使用這個代理連結', SHOWN)).not.toBeInTheDocument();
    expect(within(dialog).getByLabelText('位址')).toHaveValue('proxy.example.com');
    await user.click(within(dialog).getByRole('button', { name: '新增' }));
    await waitFor(() => expect(calls.at(-1)?.params).toMatchObject({ host: 'proxy.example.com' }));
    unmount();
  });

  it('warns when a link does not encrypt its traffic', async () => {
    const { user, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste('trojan://mock-password@192.168.1.20:8443?security=none#TR');
    expect(await within(dialog).findByText('Trojan')).toBeVisible();
    expect(
      within(dialog).getByText('這個連結不加密（未使用 TLS），只適合在本機或區網內使用。'),
    ).toBeVisible();
    unmount();
  });

  it('takes pasted Xray JSON over several lines whole', async () => {
    const { user, calls, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    const json =
      '{\n  "protocol": "vless",\n  "settings": {\n    "address": "js.example.net",\n    "port": 443,\n    "id": "0192f7a0-0001-7000-8000-00000000abcd"\n  }\n}';
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste(json);
    expect(await within(dialog).findByText('js.example.net:443')).toBeVisible();
    await user.type(within(dialog).getByLabelText('名稱'), 'JSON');
    await user.click(within(dialog).getByRole('button', { name: '新增' }));
    await waitFor(() => expect(calls.at(-1)?.method).toBe('proxy.create'));
    expect(calls.at(-1)?.params.link).toBe(json);
    unmount();
  });

  it('still fills the fields from a SOCKS5 address', async () => {
    const { user, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste('socks5://demo:pw@jp3.example.net:1080');
    expect(within(dialog).getByLabelText('位址')).toHaveValue('jp3.example.net');
    expect(within(dialog).getByText('已填入下方欄位', SHOWN)).toBeVisible();
    expect(within(dialog).getByLabelText('名稱')).toHaveValue('jp3');
    unmount();
  });

  it('shows a saved link proxy by its server, and replaces the link with a new one', async () => {
    pretendPlatform('mac');
    const { user, calls, unmount } = renderEditor(ids.singapore);
    const dialog = await screen.findByRole('dialog', { name: '編輯「Singapore」' });
    expect(within(dialog).getByText('VLESS')).toBeVisible();
    expect(within(dialog).getByText('sg.example.net:443')).toBeVisible();
    expect(within(dialog).getByText('REALITY · Vision')).toBeVisible();
    expect(within(dialog).getByText('連結存在鑰匙圈，不會顯示')).toBeVisible();
    expect(within(dialog).queryByLabelText('位址')).not.toBeInTheDocument();

    // Unchanged, the saved proxy is what gets tested.
    await user.click(within(dialog).getByRole('button', { name: '測試連線' }));
    await waitFor(() => expect(calls.at(-1)?.method).toBe('proxy.test'));

    const replace = within(dialog).getByLabelText('更換連結');
    await user.click(replace);
    await user.paste(HY2);
    expect(await within(dialog).findByText('hy.example.net:8443')).toBeVisible();
    expect(within(dialog).getByText('Hysteria 2')).toBeVisible();
    expect(within(dialog).getByText('儲存後取代原本的連結')).toBeVisible();
    // A saved name is never replaced by the link's.
    expect(within(dialog).getByLabelText('名稱')).toHaveValue('Singapore');

    await user.click(within(dialog).getByRole('button', { name: '沿用原本的連結' }));
    expect(within(dialog).getByText('sg.example.net:443')).toBeVisible();
    await user.click(replace);
    await user.paste(HY2);
    expect(await within(dialog).findByText('hy.example.net:8443')).toBeVisible();

    await user.click(within(dialog).getByRole('button', { name: '儲存' }));
    expect(await screen.findByText('已儲存「Singapore」。')).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.update',
      params: {
        id: ids.singapore,
        patch: { name: 'Singapore', link: HY2 },
        credentials: 'keep',
        front: 'keep',
      },
    });
    unmount();
  });

  it('reads a SOCKS5 server behind a front node as a link, not into the fields', async () => {
    const { user, calls, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste(CHAINED_SOCKS5);
    expect(await within(dialog).findByText('203.0.113.50:1080')).toBeVisible();
    expect(within(dialog).getByText('SOCKS5')).toBeVisible();
    expect(within(dialog).getByText('經前置節點')).toBeVisible();
    expect(within(dialog).queryByLabelText('位址')).not.toBeInTheDocument();
    expect(dialog.textContent).not.toContain('mock-password');

    const name = within(dialog).getByLabelText('名稱');
    await user.clear(name);
    await user.type(name, 'Static IP');
    await user.click(within(dialog).getByRole('button', { name: '新增' }));
    expect(await screen.findByText('已新增代理伺服器「Static IP」。')).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.create',
      params: {
        name: 'Static IP',
        host: '',
        port: 0,
        credentials: null,
        link: CHAINED_SOCKS5,
        front: null,
      },
    });
    unmount();
  });

  it('says that the front node was not pasted along', async () => {
    const { user, unmount } = renderEditor();
    const dialog = await screen.findByRole('dialog', { name: '新增代理伺服器' });
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste(EXIT_ALONE);
    expect(await within(dialog).findByText('無法使用這個代理連結', SHOWN)).toBeVisible();
    expect(within(dialog).getByText(/請把前置節點一起放進 outbounds/)).toBeVisible();
    unmount();
  });

  it('renames a saved SOCKS5 server behind a front node without touching its link', async () => {
    pretendPlatform('mac');
    const { connection, proxy } = await connectionWithChainedSocks5();
    const { user, calls, unmount } = renderEditor(proxy.id, connection);
    const dialog = await screen.findByRole('dialog', { name: '編輯「Static IP」' });
    expect(within(dialog).getByText('SOCKS5')).toBeVisible();
    expect(within(dialog).getByText('203.0.113.50:1080')).toBeVisible();
    expect(within(dialog).getByText('經前置節點')).toBeVisible();
    expect(within(dialog).getByText('連結存在鑰匙圈，不會顯示')).toBeVisible();
    expect(within(dialog).queryByLabelText('位址')).not.toBeInTheDocument();

    const name = within(dialog).getByLabelText('名稱');
    await user.clear(name);
    await user.type(name, 'Static IP 2');
    await user.click(within(dialog).getByRole('button', { name: '儲存' }));
    expect(await screen.findByText('已儲存「Static IP 2」。')).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.update',
      params: {
        id: proxy.id,
        patch: { name: 'Static IP 2' },
        credentials: 'keep',
        front: 'keep',
      },
    });
    unmount();
  });

  it('takes the front node away with a plain address, sent as the new link', async () => {
    const address = '203.0.113.60:1080:demo:mock-password';
    const { connection, proxy } = await connectionWithChainedSocks5();
    const { user, calls, unmount } = renderEditor(proxy.id, connection);
    const dialog = await screen.findByRole('dialog', { name: '編輯「Static IP」' });
    await user.click(within(dialog).getByLabelText('更換連結'));
    await user.paste(address);
    expect(await within(dialog).findByText('203.0.113.60:1080')).toBeVisible();
    expect(within(dialog).getByText('含帳號密碼')).toBeVisible();
    expect(within(dialog).queryByText('經前置節點')).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '儲存' }));
    expect(await screen.findByText('已儲存「Static IP」。')).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.update',
      params: {
        id: proxy.id,
        patch: { name: 'Static IP', link: address },
        credentials: 'keep',
        front: 'keep',
      },
    });
    unmount();
  });

  it('turns a SOCKS5 proxy into one from a link', async () => {
    const { user, calls, unmount } = renderEditor(ids.tokyo);
    const dialog = await screen.findByRole('dialog', { name: '編輯「Tokyo 1」' });
    expect(within(dialog).getByLabelText('位址')).toHaveValue('tokyo1.example.net');
    await user.click(within(dialog).getByLabelText(PASTE_LABEL));
    await user.paste(VLESS);
    expect(await within(dialog).findByText('sg2.example.com:443')).toBeVisible();
    expect(within(dialog).queryByLabelText('位址')).not.toBeInTheDocument();
    expect(within(dialog).getByLabelText('名稱')).toHaveValue('Tokyo 1');
    await user.click(within(dialog).getByRole('button', { name: '儲存' }));
    expect(await screen.findByText('已儲存「Tokyo 1」。')).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.update',
      params: {
        id: ids.tokyo,
        patch: { name: 'Tokyo 1', link: VLESS },
        credentials: 'keep',
        front: 'keep',
      },
    });
    unmount();
  });
});
