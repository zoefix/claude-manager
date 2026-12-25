import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { ids } from '@/ipc/mock/fixtures';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { EngineSettingsGroup } from './EngineSettingsGroup';

function Group({ id }: { id: InstanceId }) {
  const view = useInstanceById(id);
  return view ? <EngineSettingsGroup view={view} /> : null;
}

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(which: MockEngineCase, prepare?: (connection: MockConnection) => void) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<Group id={ids.personal} />, { connection });
  dispose = view.unmount;
  return { ...view, call };
}

const rowOf = async (engine: 'cli' | 'desktop') => {
  await screen.findByRole('heading', { name: '登入' });
  const found = document.querySelector<HTMLElement>(`[data-engine="${engine}"]`);
  if (!found) throw new Error(`no row for ${engine}`);
  return within(found);
};

describe('「對話引擎」', () => {
  it('says whose each sign-in is, how it stands, and what 自動 comes to', async () => {
    open('bothUnauthorized');
    const cli = await rowOf('cli');
    expect(cli.getByText('hello@example.net')).toBeVisible();
    expect(cli.getByText('已登入')).toBeVisible();
    expect(cli.getByText('使用中')).toBeVisible();
    const desktop = await rowOf('desktop');
    expect(desktop.getByText('studio@example.com')).toBeVisible();
    expect(desktop.getByText('要授權一次')).toBeVisible();
    expect(desktop.getByRole('button', { name: '授權' })).toBeVisible();
    expect(desktop.queryByText('使用中')).toBeNull();
    expect(screen.getByText('現在用 CLI')).toBeVisible();
    expect(screen.getByRole('radio', { name: '自動' })).toBeChecked();
  });

  it('keeps the engine chosen', async () => {
    const { user, call } = open('both');
    await user.click(await screen.findByRole('radio', { name: '桌面版' }));
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.personal,
      patch: { engine: 'desktop' },
    });
    await waitFor(async () => expect((await rowOf('desktop')).getByText('使用中')).toBeVisible());
    expect(screen.queryByText(/^現在用/)).toBeNull();
  });

  it('offers what fits: nothing for one sign-in, a sign-in where nobody is', async () => {
    open('same');
    const desktop = await rowOf('desktop');
    expect(desktop.getByText('與 CLI 同帳號')).toBeVisible();
    expect(desktop.queryByRole('button')).toBeNull();
    dispose?.();
    open('nobody');
    expect((await rowOf('cli')).getByRole('button', { name: '登入 CLI' })).toBeVisible();
    expect((await rowOf('desktop')).getByRole('button', { name: '開桌面版登入' })).toBeVisible();
    expect(screen.getByText('還沒有能用的登入')).toBeVisible();
  });

  it('says what is known of a Claude Desktop that named nobody, not that it is signed out', async () => {
    open('desktopApi');
    const api = await rowOf('desktop');
    expect(api.getByText('用 API 登入')).toBeVisible();
    expect(api.getByText('對話用不了桌面版的 API 登入，要另外登入 Claude 帳號。')).toBeVisible();
    expect(api.getByRole('button', { name: '開啟桌面版' })).toBeVisible();
    expect(api.queryByText('未登入')).toBeNull();
    expect((await rowOf('cli')).getByText('未登入')).toBeVisible();
    dispose?.();
    open('desktopUnsure');
    const unsure = await rowOf('desktop');
    expect(unsure.getByText('不確定是否登入')).toBeVisible();
    expect(unsure.getByText(/^在桌面版的 Code 分頁開始一段對話後/)).toBeVisible();
    expect(unsure.getByRole('button', { name: '開啟桌面版' })).toBeVisible();
  });

  it('names whom it was authorized for before Claude Desktop changed its account', async () => {
    open('changed');
    const desktop = await rowOf('desktop');
    expect(desktop.getByText('授權過 someone@example.org')).toBeVisible();
    expect(desktop.getByRole('button', { name: '授權' })).toBeVisible();
  });
});

describe('authorizing from the settings', () => {
  it('opens the page, takes its code, and is authorized', async () => {
    pretendPlatform('windows');
    const { user, call } = open('desktopOnly');
    const row = await rowOf('desktop');
    await user.click(row.getByRole('button', { name: '授權' }));
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: ids.personal,
      engine: 'desktop',
    });
    const code = await row.findByRole('textbox', { name: '驗證碼' });
    await user.click(row.getByRole('button', { name: '再開一次' }));
    expect(call).toHaveBeenCalledWith('engine.openPage', { id: expect.any(String) });
    await user.click(row.getByRole('button', { name: '送出' }));
    expect(row.getByText('先貼上驗證碼。')).toBeVisible();
    await user.type(code, '  the-code#state  {Enter}');
    expect(call).toHaveBeenCalledWith('engine.submitCode', {
      id: expect.any(String),
      code: 'the-code#state',
    });
    expect(await row.findByText('已授權')).toBeVisible();
    expect(row.queryByRole('textbox')).toBeNull();
  });

  it('asks for the code again when the page’s was not right', async () => {
    pretendPlatform('windows');
    const { user } = open('desktopOnly', ({ scenarios }) =>
      scenarios.authorizationEnds('codeRefused'),
    );
    const row = await rowOf('desktop');
    await user.click(row.getByRole('button', { name: '授權' }));
    await user.type(await row.findByRole('textbox', { name: '驗證碼' }), 'wrong{Enter}');
    expect(await row.findByText('驗證碼不對，請從頁面再複製一次。')).toBeVisible();
    const code = row.getByRole('textbox', { name: '驗證碼' });
    expect(code).toHaveValue('');
    await user.type(code, 'right{Enter}');
    expect(await row.findByText('已授權')).toBeVisible();
  });

  it('says which other account agreed, and authorizes again', async () => {
    const { user, connection } = open('desktopOnly', ({ scenarios }) =>
      scenarios.authorizationEnds('wrongAccount'),
    );
    const row = await rowOf('desktop');
    await user.click(row.getByRole('button', { name: '授權' }));
    await user.type(await row.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
    expect(await row.findByText('同意的是另一個帳號')).toBeVisible();
    expect(row.getByText(/someone@example\.org，桌面版登入的是 studio@example\.com/)).toBeVisible();
    expect(row.getByText('要授權一次')).toBeVisible();
    connection.scenarios.authorizationEnds('done');
    await user.click(row.getByRole('button', { name: '再授權一次' }));
    await user.type(await row.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
    expect(await row.findByText('已授權')).toBeVisible();
  });

  it('says why the account’s Chrome could not be installed, and authorizes again', async () => {
    const { user, connection } = open('desktopOnly', ({ scenarios }) =>
      scenarios.authorizationEnds('installFails'),
    );
    const row = await rowOf('desktop');
    await user.click(row.getByRole('button', { name: '授權' }));
    // Chrome, not Claude Desktop, whose errors it shares.
    expect(await row.findByText(/^無法在沙箱裡安裝 Chrome。/)).toBeVisible();
    expect(row.getByText('沒能完成授權')).toBeVisible();
    connection.scenarios.authorizationEnds('installs');
    await user.click(row.getByRole('button', { name: '再授權一次' }));
    await user.type(await row.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
    expect(await row.findByText('已授權')).toBeVisible();
  });

  it('is given up with 取消, and says nothing more of it', async () => {
    pretendPlatform('windows');
    const { user, call } = open('desktopOnly');
    const row = await rowOf('desktop');
    await user.click(row.getByRole('button', { name: '授權' }));
    await row.findByRole('textbox', { name: '驗證碼' });
    await user.click(row.getByRole('button', { name: '取消' }));
    expect(call).toHaveBeenCalledWith('engine.cancel', { id: expect.any(String) });
    expect(await row.findByRole('button', { name: '授權' })).toBeVisible();
    expect(row.queryByRole('textbox')).toBeNull();
  });

  it('is taken back only while the account runs, which Claude Code does in Linux', async () => {
    const { user, connection } = open('both');
    const row = await rowOf('desktop');
    await connection.client.call('instance.stop', { instance: ids.personal, force: true });
    await waitFor(async () =>
      expect(
        (await connection.client.call('instance.get', { instance: ids.personal })).status.state
          .kind,
      ).toBe('stopped'),
    );
    await user.click(row.getByRole('button', { name: '桌面版的更多動作' }));
    const leave = await screen.findByRole('menuitem', { name: /^取消授權/ });
    expect(leave).toHaveAttribute('aria-disabled', 'true');
    expect(leave).toHaveTextContent('帳號執行中才能做');
  });

  it('takes an authorization back once asked', async () => {
    const { user, call } = open('both');
    const row = await rowOf('desktop');
    await user.click(row.getByRole('button', { name: '桌面版的更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '取消授權' }));
    const ask = await screen.findByRole('alertdialog', {
      name: '取消 studio@example.com 的授權？',
    });
    await user.click(within(ask).getByRole('button', { name: '取消授權' }));
    expect(call).toHaveBeenCalledWith('engine.signOut', {
      instance: ids.personal,
      engine: 'desktop',
    });
    await waitFor(async () =>
      expect((await rowOf('desktop')).getByText('要授權一次')).toBeVisible(),
    );
  });
});
