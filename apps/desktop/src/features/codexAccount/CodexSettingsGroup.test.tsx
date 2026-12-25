import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { rememberSettingsProvider } from '@/app/uiPreferences';
import { AccountSettingsNavigation } from '@/features/accounts/accountSettingsNavigation';
import { ProvidersSettings } from '@/features/accounts/settings/providers/ProvidersSettings';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  ApiError,
  ChatHelloReply,
  InstanceId,
  InstanceState,
  InstanceView,
} from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Button } from '@/ui/Button';
import { toastQueue } from '@/ui/Toast';

function Group({ id }: { id: InstanceId }) {
  const view = useInstanceById(id);
  return view ? <ProvidersSettings view={view} /> : null;
}

/** Has the background service answer one kind of request as the test says. */
function answerWith({ client }: MockConnection, method: MethodName, answer: () => unknown) {
  const real = client.call.bind(client);
  client.call = (async (asked: string, params: never) =>
    asked === method ? answer() : real(asked as 'chat.hello', params)) as typeof client.call;
}

/** Puts the settings away with all that is open over them, as going somewhere else does. */
let goElsewhere = () => {};

function OpenSettings({ id = ids.personal }: { id?: InstanceId }) {
  const dialogs = useDialogs();
  goElsewhere = dialogs.close;
  const settings = { kind: 'accountSettings', instanceId: id, field: 'codex' } as const;
  return <Button onPress={() => dialogs.open(settings)}>settings</Button>;
}

const SLOTS = { work: 1, personal: 2, research: 4 } as const;

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  toastQueue.clear();
});

function open(
  which: MockCodexCase,
  {
    account = 'personal',
    prepare,
    isAskedFor = false,
    inSettings = false,
  }: {
    account?: keyof typeof SLOTS;
    prepare?: (connection: MockConnection) => void;
    isAskedFor?: boolean;
    /** Behind a button that opens the account's settings, instead of alone. */
    inSettings?: boolean;
  } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(SLOTS[account], which);
  rememberSettingsProvider(ids[account], 'codex');
  prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const group = inSettings ? <OpenSettings id={ids[account]} /> : <Group id={ids[account]} />;
  const view = renderWithProviders(
    isAskedFor ? (
      <AccountSettingsNavigation.Provider value={{ show: () => {}, field: 'codex' }}>
        {group}
      </AccountSettingsNavigation.Provider>
    ) : (
      group
    ),
    { connection },
  );
  dispose = view.unmount;
  return { ...view, call };
}

const group = async () => within(await screen.findByRole('tabpanel', { name: /^Codex/ }));
const tab = () => screen.getByRole('tab', { name: /^Codex/ });
/** The line that adds it to an account without it. */
const adding = async () => within(await screen.findByRole('region', { name: '再裝一家' }));

describe('「Codex」 of an account without it', () => {
  it('says what it is in one line, and adds it: installed at once where the account runs', async () => {
    const { user, call } = open('none');
    const add = await adding();
    expect(add.getByText('Codex，OpenAI 的程式助手')).toBeVisible();
    expect(screen.queryByRole('button', { name: 'Codex 的更多動作' })).toBeNull();
    await user.click(add.getByRole('button', { name: '加入 Codex' }));
    expect(call).toHaveBeenCalledWith('instance.addProvider', {
      instance: ids.personal,
      provider: 'codex',
    });
    const codex = await group();
    expect(await codex.findByRole('progressbar')).toBeInTheDocument();
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(codex.getByText('0.189.0')).toBeVisible();
  });

  it('explains itself, and how to use an API key, only when asked', async () => {
    const { user } = open('none');
    expect(screen.queryByText(/API 金鑰/)).toBeNull();
    await user.click(await screen.findByRole('button', { name: '關於 Codex' }));
    const about = within(await screen.findByRole('dialog', { name: '關於 Codex' }));
    const key = about.getByText(/^要用 API 金鑰/);
    expect(key).toHaveTextContent(
      '要用 API 金鑰：已經登入的先登出。在這個帳號的終端機裡打開 codex，選 Sign in another way，再選 Use an OpenAI API key。',
    );
    // What is typed and what is chosen there, letter for letter.
    expect([...key.querySelectorAll('code')].map((each) => each.textContent)).toEqual([
      'codex',
      'Sign in another way',
      'Use an OpenAI API key',
    ]);
    expect(about.getByText(/額度也算在那個帳號上/)).toBeVisible();
  });

  it('is added to an account a company manages like to any other', async () => {
    const { user, call } = open('none', { account: 'work' });
    await user.click((await adding()).getByRole('button', { name: '加入 Codex' }));
    expect(call).toHaveBeenCalledWith('instance.addProvider', {
      instance: ids.work,
      provider: 'codex',
    });
  });

  it('is not there at all before the background service can run Codex', async () => {
    const { queryClient } = open('none', {
      prepare: ({ client }) => {
        const real = client.call.bind(client);
        client.call = (async (method: string, params: never) => {
          const answer = await real(method as 'chat.hello', params);
          if (method !== 'chat.hello') return answer;
          const { capabilities, ...rest } = answer as ChatHelloReply;
          return { ...rest, capabilities: capabilities.filter((each) => each !== 'codex') };
        }) as typeof client.call;
      },
    });
    await waitFor(() => {
      const [asked] = queryClient.getQueryCache().findAll({ queryKey: ['chatCapabilities'] });
      expect(asked?.state.data).toContain('images');
    });
    expect(screen.queryByText(/Codex/)).toBeNull();
  });

  it('says what kept it from being added', async () => {
    const { user } = open('none', {
      prepare: ({ client }) => {
        const real = client.call.bind(client);
        client.call = (async (method: string, params: never) => {
          if (method === 'instance.addProvider') throw new Error('disk full');
          return real(method as 'chat.hello', params);
        }) as typeof client.call;
      },
    });
    await user.click((await adding()).getByRole('button', { name: '加入 Codex' }));
    expect(await screen.findByRole('button', { name: '顯示記錄' })).toBeVisible();
    expect((await adding()).getByRole('button', { name: '加入 Codex' })).toBeEnabled();
  });
});

describe('installing Codex', () => {
  it('waits for the next start of an account that is stopped, and can start it now', async () => {
    const { user, call } = open('waiting', { account: 'research' });
    const codex = await group();
    expect(codex.getByText('還沒安裝')).toBeVisible();
    expect(codex.getByText('下次啟動帳號時會裝好')).toBeVisible();
    expect(codex.queryByRole('progressbar')).toBeNull();
    await user.click(codex.getByRole('button', { name: '啟動沙箱' }));
    expect(call).toHaveBeenCalledWith(
      'instance.start',
      expect.objectContaining({ instance: ids.research }),
    );
    expect(await codex.findByText('正在準備安裝')).toBeVisible();
  });

  it('is about to begin where the account runs', async () => {
    open('waiting');
    const codex = await group();
    expect(codex.getByText('正在準備安裝')).toBeVisible();
    expect(codex.getByRole('progressbar')).not.toHaveAttribute('aria-valuenow');
    expect(codex.queryByRole('button', { name: '啟動沙箱' })).toBeNull();
  });

  it.each([
    ['installing', '42', true],
    ['installingUnmeasured', null, false],
  ] as const)('says how far it is, where that is known (%s)', async (which, now, isTold) => {
    open(which);
    const codex = await group();
    expect(codex.getByText('正在安裝')).toBeVisible();
    expect(codex.getByText('Claude 照常使用')).toBeVisible();
    const progress = codex.getByRole('progressbar', { name: 'Codex 的安裝進度' });
    expect(progress).toBeVisible();
    expect(progress.getAttribute('aria-valuenow')).toBe(now);
    expect(codex.queryByText('42%') !== null).toBe(isTold);
  });

  it('that failed says why, and tries again', async () => {
    const { user, call } = open('installFailed');
    const codex = await group();
    expect(codex.getByText('Codex 沒有裝好')).toBeVisible();
    const alert = codex.getByRole('alert');
    expect(alert).toHaveTextContent(/^Codex 沒有裝好/);
    // The catalog leads to the account's settings, where this is.
    expect(alert).not.toHaveTextContent('帳號設定');
    await user.click(within(alert).getByRole('button', { name: '詳細資訊' }));
    expect(within(alert).getByText(/^downloading Codex failed/)).toBeVisible();
    await user.click(codex.getByRole('button', { name: '再裝一次' }));
    expect(call).toHaveBeenCalledWith('instance.addProvider', {
      instance: ids.personal,
      provider: 'codex',
    });
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(codex.queryByText('Codex 沒有裝好')).toBeNull();
  });
});

describe('a Codex that is installed, but did not start', () => {
  const inAlert = async () => within(await (await group()).findByRole('alert'));
  const buttons = async () =>
    (await inAlert())
      .getAllByRole('button')
      .map((button) => button.textContent)
      .filter((text) => text !== '詳細資訊');

  it('for the person’s own settings, says what Codex said, and tries again', async () => {
    const { user, call } = open('settingsBroken');
    const codex = await group();
    // Who it was goes on being named, and nothing says that it works.
    expect(codex.getByText('dev@example.org · ChatGPT Plus')).toBeVisible();
    expect(codex.getByText('0.189.0')).toBeVisible();
    expect(codex.queryByText('已登入')).toBeNull();
    const alert = await inAlert();
    expect(alert.getByText('Codex 沒有啟動成功')).toBeVisible();
    expect(alert.getByText(/^Codex 的設定檔有錯。.*config\.toml:12:1: invalid/)).toBeVisible();
    expect(await buttons()).toEqual(['打開終端機', '再試一次']);
    expect(call).not.toHaveBeenCalledWith('codex.refresh', expect.anything());
    await user.click(alert.getByRole('button', { name: '再試一次' }));
    expect(call).toHaveBeenCalledWith('codex.refresh', { instance: ids.personal });
    expect(await codex.findByText('已登入')).toBeVisible();
    expect(codex.queryByRole('alert')).toBeNull();
  });

  it('for its service alone, offers one more try and never to end what else runs', async () => {
    const { user } = open('serverFailed');
    const codex = await group();
    expect(codex.getByText('目前安裝')).toBeVisible();
    expect(codex.getByText('0.189.0')).toBeVisible();
    const alert = await inAlert();
    expect(alert.getByText('Codex 沒有啟動成功')).toBeVisible();
    expect(
      alert.getByText('請再試一次。如果還是不行，等這個帳號裡的事都做完，再重新啟動帳號。'),
    ).toBeVisible();
    expect(await buttons()).toEqual(['再試一次']);
    expect(codex.queryByRole('button', { name: /登入|安裝|再裝/ })).toBeNull();
    await user.click(alert.getByRole('button', { name: '再試一次' }));
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(codex.queryByText('Codex 沒有啟動成功')).toBeNull();
  });

  it('says the new reason where another try came to nothing for that', async () => {
    const { user, connection } = open('serverFailed', {
      prepare: ({ scenarios }) => scenarios.codex.failChats('settingsBroken'),
    });
    const again = (await inAlert()).getByRole('button', { name: '再試一次' });
    await user.click(again);
    expect(await (await inAlert()).findByText(/^Codex 的設定檔有錯。/)).toBeVisible();
    expect(await buttons()).toEqual(['打開終端機', '再試一次']);
    // The keyboard is where it was, to try once more.
    expect(again).toHaveFocus();
    connection.scenarios.codex.failChats(null);
    await waitFor(() => expect(again).not.toHaveAttribute('aria-disabled', 'true'));
    await user.keyboard('{Enter}');
    expect(await (await group()).findByRole('button', { name: '登入 Codex' })).toBeVisible();
  });

  it('says so anew each time another try comes to the same, and reads out nothing else', async () => {
    const { user } = open('serverFailed', {
      prepare: ({ scenarios }) => scenarios.codex.failChats('serverFailed'),
    });
    const box = await (await group()).findByRole('alert');
    const title = () => box.querySelector('p')?.textContent;
    const read: (string | null | undefined)[] = [];
    // What a screen reader reads: the box each time its words change, unless it is told not to.
    new MutationObserver((changes) => {
      const hasNewWords = changes.some(({ type }) => type === 'characterData');
      if (hasNewWords && box.getAttribute('aria-live') !== 'off') read.push(title());
    }).observe(box, { characterData: true, subtree: true });
    expect(title()).toBe('Codex 沒有啟動成功');
    const again = within(box).getByRole('button', { name: '再試一次' });
    for (const times of [1, 2, 3]) {
      await user.click(again);
      expect(again).toHaveAttribute('aria-disabled', 'true');
      expect(title()).toBe('Codex 沒有啟動成功');
      await waitFor(() => expect(title()).toBe('Codex 還是沒有啟動成功'));
      expect(again).not.toHaveAttribute('aria-disabled', 'true');
      expect(again).toHaveFocus();
      await waitFor(() => expect(read).toHaveLength(times));
    }
    expect(new Set(read)).toEqual(new Set(['Codex 還是沒有啟動成功']));
  });

  it('says why it could not even be tried', async () => {
    const { user } = open('serverFailed', {
      prepare: (connection) =>
        answerWith(connection, 'codex.refresh', () => {
          throw new Error('gone');
        }),
    });
    await user.click((await inAlert()).getByRole('button', { name: '再試一次' }));
    expect(await screen.findByRole('alertdialog')).toBeVisible();
    expect(await buttons()).toEqual(['再試一次']);
  });

  it.each([
    ['settingsBroken', /^Codex 的設定檔有錯。.*啟動帳號後會再試。$/, ['打開終端機']],
    ['serverFailed', /^啟動帳號後會再試。$/, []],
  ] as const)(
    'is tried again by the next start of an account that is stopped (%s)',
    async (which, said, offered) => {
      open(which, { account: 'research' });
      const alert = await inAlert();
      expect(alert.getByText('Codex 沒有啟動成功')).toBeVisible();
      expect(alert.getByText(said)).toBeVisible();
      expect(await buttons()).toEqual(offered);
    },
  );

  it('is told once where a sign-in failed of it, which another try puts aside', async () => {
    const { user, call } = open('serverFailedSignIn');
    const codex = await group();
    expect(codex.getAllByRole('alert')).toHaveLength(1);
    expect(codex.queryByText('沒能登入 Codex')).toBeNull();
    await user.click((await inAlert()).getByRole('button', { name: '再試一次' }));
    expect(call).toHaveBeenCalledWith('codex.cancelSignIn', { instance: ids.personal });
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(codex.queryByRole('alert')).toBeNull();
  });

  it('shows the terminal in place of the settings, for the file to be mended there', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(2, 'settingsBroken');
    const { user, router, unmount } = renderWithProviders(<OpenSettings />, { connection });
    dispose = unmount;
    await user.click(await screen.findByRole('button', { name: 'settings' }));
    await user.click(await screen.findByRole('button', { name: '打開終端機' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/2'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const { tabs, active, closeAll } = useTerminalStore.getState();
    expect(tabs[active[2] ?? '']).toMatchObject({ kind: 'shell', slot: 2 });
    closeAll();
  });
});

describe('who is signed in to Codex', () => {
  it('is named with the plan and the version', async () => {
    open('signedIn');
    const codex = await group();
    expect(codex.getByText('dev@example.org · ChatGPT Plus')).toBeVisible();
    expect(codex.getByText('0.189.0')).toBeVisible();
    expect(codex.getByText('已登入')).toBeVisible();
    expect(codex.queryByRole('button', { name: '登入 Codex' })).toBeNull();
  });

  it.each([
    ['signedInKey', '用 API 金鑰登入'],
    ['signedInNoPlan', '用 ChatGPT 帳號登入'],
  ] as const)('is said without a name where there is none (%s)', async (which, who) => {
    open(which);
    const codex = await group();
    expect(tab()).toHaveAccessibleDescription(who);
    expect(codex.getByText('0.189.0')).toBeVisible();
    expect(codex.getByText('已登入')).toBeVisible();
  });

  it('is still named once that sign-in ended, with one press to sign in again', async () => {
    const { user, call } = open('ended');
    const codex = await group();
    expect(codex.getByText('dev@example.org')).toBeVisible();
    expect(tab()).toHaveAccessibleName('Codex，需要重新登入');
    await user.click(codex.getByRole('button', { name: '重新登入' }));
    expect(call).toHaveBeenCalledWith('codex.signIn', { instance: ids.personal, way: 'browser' });
    expect(await codex.findByText('已登入')).toBeVisible();
  });

  it('has to sign in again in an account that came in a copy, and nothing is wrong', async () => {
    const { user, call } = open('leftBehind');
    const codex = await group();
    expect(tab()).toHaveAccessibleName('Codex，需要重新登入');
    expect(codex.getByText('登入沒有跟著帳號副本過來')).toBeVisible();
    expect(codex.getByText('0.189.0')).toBeVisible();
    expect(codex.queryByRole('alert')).toBeNull();
    expect(codex.queryByText(/過期|失效|已結束/)).toBeNull();
    expect(call).toHaveBeenCalledWith('codex.refresh', { instance: ids.personal });
    await user.click(codex.getByRole('button', { name: '登入 Codex' }));
    expect(await codex.findByText('已登入')).toBeVisible();
    expect(tab()).toHaveAccessibleName('Codex，已登入');
    expect(codex.queryByText(/帳號副本/)).toBeNull();
  });

  it('is said to come with the copy also before the account was ever started here', async () => {
    const { user } = open('leftBehindWaiting', { account: 'research' });
    const codex = await group();
    expect(tab()).toHaveAccessibleName('Codex，需要重新登入');
    expect(codex.getByText('登入沒有跟著帳號副本過來')).toBeVisible();
    expect(codex.getByText('還沒安裝')).toBeVisible();
    expect(codex.getByText('啟動帳號後會裝好，再在這裡登入')).toBeVisible();
    expect(codex.queryByRole('button', { name: '登入 Codex' })).toBeNull();
    await user.click(codex.getByRole('button', { name: '啟動沙箱' }));
    expect(await codex.findByText('正在準備安裝')).toBeVisible();
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(tab()).toHaveAccessibleName('Codex，需要重新登入');
    expect(codex.getByText('登入沒有跟著帳號副本過來')).toBeVisible();
  });

  it('is not known while nobody looked, and is read afresh where the account runs', async () => {
    const { call } = open('unread', { account: 'research' });
    const codex = await group();
    expect(tab()).toHaveAccessibleName('Codex，不確定是否登入');
    expect(codex.getByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(call).not.toHaveBeenCalledWith('codex.refresh', expect.anything());
    dispose?.();
    const running = open('unread');
    expect(await screen.findByRole('tab', { name: 'Codex，還沒登入' })).toBeVisible();
    expect(running.call).toHaveBeenCalledWith('codex.refresh', { instance: ids.personal });
  });

  it('is asked for in the words this app knows where a newer service has others', async () => {
    open('unknown', { account: 'research' });
    expect(await screen.findByRole('tab', { name: 'Codex，不確定是否登入' })).toBeVisible();
  });

  it('signs out once that is confirmed, and keeps Codex', async () => {
    const { user, call } = open('signedIn');
    const codex = await group();
    await user.click(codex.getByRole('button', { name: 'Codex 的更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '登出' }));
    const dialog = within(await screen.findByRole('alertdialog', { name: '要登出 Codex 嗎？' }));
    expect(dialog.getByText(/^登出的是 dev@example\.org。/)).toBeVisible();
    await user.click(dialog.getByRole('button', { name: '登出' }));
    expect(call).toHaveBeenCalledWith('codex.signOut', { instance: ids.personal });
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(codex.queryByText(/^dev@example\.org/)).toBeNull();
  });

  it('names nobody when signing out of one that has no name', async () => {
    const { user } = open('signedInKey');
    await user.click((await group()).getByRole('button', { name: 'Codex 的更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '登出' }));
    const dialog = within(await screen.findByRole('alertdialog', { name: '要登出 Codex 嗎？' }));
    expect(dialog.getByText('對話記錄會留著，再用 Codex 時得重新登入。')).toBeVisible();
  });

  it('signs out only while the account runs, and says so', async () => {
    const { user } = open('signedIn', { account: 'research' });
    await user.click((await group()).getByRole('button', { name: 'Codex 的更多動作' }));
    const signOut = await screen.findByRole('menuitem', { name: /^登出/ });
    expect(signOut).toHaveAttribute('aria-disabled', 'true');
    expect(within(signOut).getByText('帳號執行中才能做')).toBeVisible();
  });
});

describe('signing in to Codex', () => {
  it('goes through the page in the account’s own Chrome, which opens again when asked', async () => {
    const { user, call } = open('signedOut', {
      prepare: ({ scenarios }) => scenarios.codex.signInEnds('waits'),
    });
    const codex = await group();
    await user.click(codex.getByRole('button', { name: '登入 Codex' }));
    expect(call).toHaveBeenCalledWith('codex.signIn', { instance: ids.personal, way: 'browser' });
    const steps = within(await codex.findByRole('list', { name: '登入進度' }));
    expect(steps.getByText('打開登入頁')).toBeVisible();
    expect(steps.getByText('在這個帳號的 Chrome 裡完成登入')).toBeVisible();
    await user.click(await codex.findByRole('button', { name: '再開一次' }));
    expect(call).toHaveBeenCalledWith('codex.openSignInPage', { instance: ids.personal });
    await user.click(codex.getByRole('button', { name: '取消' }));
    expect(call).toHaveBeenCalledWith('codex.cancelSignIn', { instance: ids.personal });
    await waitFor(() => expect(codex.queryByRole('list')).toBeNull());
    expect(codex.getByRole('button', { name: '登入 Codex' })).toBeVisible();
  });

  it('ends by itself with who it is', async () => {
    const { user } = open('signedOut');
    const codex = await group();
    await user.click(codex.getByRole('button', { name: '登入 Codex' }));
    expect(await codex.findByText(/^dev@example\.org/)).toBeVisible();
    expect(codex.getByText('已登入')).toBeVisible();
    expect(codex.queryByRole('list')).toBeNull();
  });

  it.each([
    ['startingSignIn', null],
    ['preparingBrowser', /^正在準備這個帳號的 Chrome。/],
  ] as const)('says what the page waits for (%s)', async (which, note) => {
    open(which);
    const codex = await group();
    const steps = within(codex.getByRole('list', { name: '登入進度' }));
    expect(steps.getByRole('listitem', { name: /打開登入頁/ })).toHaveAttribute(
      'data-status',
      'current',
    );
    if (note) expect(steps.getByText(note)).toBeVisible();
    // There is no page to open again, nor one to do without.
    expect(codex.queryByRole('button', { name: /再開一次|用代碼登入/ })).toBeNull();
    expect(codex.getByRole('button', { name: '取消' })).toBeVisible();
  });

  it('takes a code instead, to type into a page of the same Chrome', async () => {
    const { user, call, connection } = open('browserSignIn', {
      prepare: ({ scenarios }) => scenarios.codex.signInEnds('waits'),
    });
    const copyText = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    const codex = await group();
    await user.click(codex.getByRole('button', { name: '用代碼登入' }));
    expect(call).toHaveBeenCalledWith('codex.signIn', {
      instance: ids.personal,
      way: 'deviceCode',
    });
    expect(await codex.findByText('WXYZ-1234')).toBeVisible();
    expect(codex.getAllByText('登入代碼：W X Y Z - 1 2 3 4').length).toBeGreaterThan(0);
    expect(codex.getByText(/^要先在 ChatGPT 的安全性設定裡允許用代碼登入/)).toBeVisible();
    await user.click(codex.getByRole('button', { name: '複製代碼' }));
    expect(copyText).toHaveBeenCalledWith('WXYZ-1234');
    await user.click(codex.getByRole('button', { name: '打開輸入代碼的網頁' }));
    expect(call).toHaveBeenCalledWith('codex.openSignInPage', { instance: ids.personal });
    await user.click(codex.getByRole('button', { name: '用 Chrome 登入' }));
    expect(call).toHaveBeenLastCalledWith('codex.signIn', {
      instance: ids.personal,
      way: 'browser',
    });
    expect(await codex.findByRole('button', { name: '再開一次' })).toBeVisible();
    expect(codex.queryByText('WXYZ-1234')).toBeNull();
  });

  it('is called off after all when 「取消」 came before the service had heard of it', async () => {
    let send = () => {};
    const { user, call } = open('signedOut', {
      prepare: ({ client, scenarios }) => {
        scenarios.codex.signInEnds('waits');
        const real = client.call.bind(client);
        client.call = (async (method: string, params: never) => {
          if (method === 'codex.signIn') {
            await new Promise<void>((resolve) => {
              send = resolve;
            });
          }
          return real(method as 'chat.hello', params);
        }) as typeof client.call;
      },
    });
    const codex = await group();
    await user.click(codex.getByRole('button', { name: '登入 Codex' }));
    await user.click(await codex.findByRole('button', { name: '取消' }));
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(call).not.toHaveBeenCalledWith('codex.cancelSignIn', expect.anything());
    send();
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('codex.cancelSignIn', { instance: ids.personal }),
    );
    expect(await codex.findByRole('button', { name: '登入 Codex' })).toBeVisible();
  });

  it('never names the address of the page, nor another browser', async () => {
    open('codeSignIn');
    await group();
    expect(document.body.textContent).not.toMatch(/auth\.example\.com|https?:|這台電腦的瀏覽器/);
  });

  it.each([
    ['signInFailed', /^無法完成「Personal」的登入。請再試一次。/],
    ['signInExpired', /^登入 Codex 等得太久，已經停了。請再試一次。$/],
  ] as const)(
    'that failed says why, with the same way again and the other (%s)',
    async (which, why) => {
      const { user, call } = open(which, {
        prepare: ({ scenarios }) => scenarios.codex.signInEnds('waits'),
      });
      const codex = await group();
      const title = codex.getByText('沒能登入 Codex');
      expect(codex.getByRole('alert')).toContainElement(title);
      expect(
        within(title.parentElement as HTMLElement).getByText(why, { selector: 'p ~ p' }),
      ).toBeVisible();
      await user.click(codex.getByRole('button', { name: '重試' }));
      expect(call).toHaveBeenCalledWith('codex.signIn', { instance: ids.personal, way: 'browser' });
      expect(await codex.findByRole('button', { name: '再開一次' })).toBeVisible();
      expect(codex.queryByText('沒能登入 Codex')).toBeNull();
    },
  );

  it('says where a code is allowed when one was refused, and puts a failed one aside', async () => {
    const { user, call } = open('browserSignIn', {
      prepare: ({ scenarios }) => scenarios.codex.signInEnds('codeRefused'),
    });
    const codex = await group();
    await user.click(codex.getByRole('button', { name: '用代碼登入' }));
    expect(await codex.findByText('沒能登入 Codex')).toBeVisible();
    expect(
      codex.getByText(
        '現在不能用代碼登入。請先在 ChatGPT 的安全性設定裡允許；公司或學校的帳號由管理員開啟。',
      ),
    ).toBeVisible();
    expect(codex.getByRole('button', { name: '用 Chrome 登入' })).toBeVisible();
    await user.click(codex.getByRole('button', { name: '取消' }));
    expect(call).toHaveBeenLastCalledWith('codex.cancelSignIn', { instance: ids.personal });
    await waitFor(() => expect(codex.queryByText('沒能登入 Codex')).toBeNull());
    expect(codex.getByRole('button', { name: '登入 Codex' })).toBeVisible();
  });
});

describe('taking Codex out', () => {
  const ask = async (user: ReturnType<typeof open>['user'], name = 'Personal') => {
    await user.click((await group()).getByRole('button', { name: 'Codex 的更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除 Codex…' }));
    return within(await screen.findByRole('alertdialog', { name: `從 ${name} 移除 Codex？` }));
  };

  it('keeps its conversations and sign-in, there again once it is added back', async () => {
    const { user, call } = open('signedIn');
    const dialog = await ask(user);
    expect(
      dialog.getByText('對話記錄、登入資料、設定和技能會留在帳號裡，重新加入後都還在。'),
    ).toBeVisible();
    expect(dialog.getByRole('checkbox')).not.toBeChecked();
    expect(dialog.queryByText(/啟動帳號/)).toBeNull();
    await user.click(dialog.getByRole('button', { name: '移除' }));
    expect(call).toHaveBeenCalledWith('instance.removeProvider', {
      instance: ids.personal,
      provider: 'codex',
      deletesRecords: false,
    });
    const add = await (await adding()).findByRole('button', { name: '加入 Codex' });
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    // Its own button is gone: the keyboard goes on at the one in its place.
    const more = screen.getByRole('button', { name: 'Claude 的更多動作' });
    await waitFor(() => expect(more).toHaveFocus());
    await user.click(add);
    expect(await (await group()).findByText(/^dev@example\.org/)).toBeVisible();
  });

  it('deletes them as well when asked to, and says that is for good', async () => {
    const { user, call } = open('signedIn');
    const dialog = await ask(user);
    await user.click(
      dialog.getByRole('checkbox', { name: '把 Codex 的對話記錄、登入資料、設定和技能一起刪掉' }),
    );
    expect(dialog.getByText(/裡的對話記錄/)).toHaveTextContent(
      '~/.codex 裡的對話記錄、登入資料、你寫的設定、AGENTS.md 和技能都會刪掉，沒辦法復原。用 codex --worktree 開的工作樹，裡面還有檔案的會留下來。',
    );
    for (const literal of ['~/.codex', 'codex --worktree']) {
      expect(dialog.getByText(literal).tagName).toBe('CODE');
    }
    await user.click(dialog.getByRole('button', { name: '移除並刪除' }));
    expect(call).toHaveBeenCalledWith('instance.removeProvider', {
      instance: ids.personal,
      provider: 'codex',
      deletesRecords: true,
    });
    await user.click(await (await adding()).findByRole('button', { name: '加入 Codex' }));
    expect(await (await group()).findByRole('button', { name: '登入 Codex' })).toBeVisible();
  });

  it('keeps them again the next time it is asked, whatever was ticked before', async () => {
    const { user, call } = open('signedIn');
    const first = await ask(user);
    await user.click(first.getByRole('checkbox'));
    expect(first.getByRole('checkbox')).toBeChecked();
    await user.click(first.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    const second = await ask(user);
    expect(second.getByRole('checkbox')).not.toBeChecked();
    await user.click(second.getByRole('button', { name: '移除' }));
    expect(call).toHaveBeenCalledWith(
      'instance.removeProvider',
      expect.objectContaining({ deletesRecords: false }),
    );
  });

  /** Research, which is stopped, with a background service that answers when the test says. */
  const askStopped = async (inSettings = false) => {
    let settle = { done: (_: InstanceView) => {}, refused: (_: Error) => {} };
    const { user, call, queryClient } = open('signedIn', {
      account: 'research',
      inSettings,
      prepare: (connection) =>
        answerWith(connection, 'instance.removeProvider', () => {
          return new Promise<InstanceView>((done, refused) => {
            settle = { done, refused };
          });
        }),
    });
    if (inSettings) await user.click(await screen.findByRole('button', { name: 'settings' }));
    const dialog = await ask(user, 'Research');
    const as = (state: InstanceState): InstanceView => {
      const views = queryClient.getQueryData<InstanceView[]>(queryKeys.instances) ?? [];
      const view = views.find(({ instance }) => instance.id === ids.research) as InstanceView;
      return { ...view, status: { ...view.status, state } };
    };
    return {
      user,
      call,
      dialog,
      asked: () => call.mock.calls.filter(([method]) => method === 'instance.removeProvider'),
      /** What the account is doing now, as an event tells it. */
      comesTo: (state: InstanceState) =>
        act(() => {
          const now = as(state);
          queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
            list?.map((view) => (view.instance.id === ids.research ? now : view)),
          );
        }),
      isRefused: (error: ApiError) => act(async () => settle.refused(new DaemonError(error))),
      isDone: () => {
        const { instance, status } = as({ kind: 'running' });
        const without = { ...instance, hasCodex: false };
        return act(async () =>
          settle.done({ instance: without, status: { ...status, codex: undefined } }),
        );
      },
    };
  };
  const STARTS_FIRST = '會先啟動帳號，再移除。';

  it('starts an account that is stopped first, and says so until it is done', async () => {
    const { user, call, dialog, asked, comesTo, isDone } = await askStopped();
    expect(dialog.getByText(STARTS_FIRST)).toBeVisible();
    await user.click(dialog.getByRole('button', { name: '移除' }));
    expect(asked()).toEqual([
      [
        'instance.removeProvider',
        { instance: ids.research, provider: 'codex', deletesRecords: false },
      ],
    ]);
    comesTo({ kind: 'running' });
    // The settings behind it have heard that it runs: they read who is signed in.
    await waitFor(() => expect(call).toHaveBeenCalledWith('codex.refresh', expect.anything()));
    expect(dialog.getByText(STARTS_FIRST)).toBeVisible();
    await isDone();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect((await adding()).getByRole('button', { name: '加入 Codex' })).toBeVisible();
  });

  it('stays as it was where the account does not start, and goes on when asked again', async () => {
    const { user, dialog, asked, comesTo, isRefused, isDone } = await askStopped();
    await user.click(dialog.getByRole('checkbox'));
    const remove = dialog.getByRole('button', { name: '移除並刪除' });
    await user.click(remove);
    const error = apiError('proxy_timeout', 'no answer in time', { proxy: 'Lisbon' });
    comesTo({ kind: 'failed', error });
    await isRefused(error);
    const alert = within(await dialog.findByRole('alert'));
    expect(alert.getByText('代理伺服器「Lisbon」沒有及時回應')).toBeVisible();
    // Nothing in it does what the dialog's own button does, under another name.
    expect(alert.getAllByRole('button').map((each) => each.textContent)).toEqual(['詳細資訊']);
    expect(dialog.getByText(STARTS_FIRST)).toBeVisible();
    expect(dialog.getByRole('checkbox')).toBeChecked();
    await user.click(remove);
    await waitFor(() => expect(dialog.queryByRole('alert')).toBeNull());
    expect(asked()).toHaveLength(2);
    expect(asked()[1]?.[1]).toMatchObject({ deletesRecords: true });
    await isDone();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  describe('with the window closed meanwhile', () => {
    const MAY_CLOSE = '可以先關掉這個視窗，做完會告訴你。';
    const toasts = () => toastQueue.visibleToasts.map(({ content }) => content);
    /** Asks, and closes the window once the account is on its way up. */
    const leave = async ({ key, inSettings }: { key?: string; inSettings?: boolean } = {}) => {
      const asking = await askStopped(inSettings);
      const { user, dialog, comesTo } = asking;
      expect(dialog.queryByText(MAY_CLOSE)).toBeNull();
      await user.click(dialog.getByRole('button', { name: '移除' }));
      comesTo({ kind: 'starting', phase: 'startingLinux' });
      expect(await dialog.findByText(MAY_CLOSE)).toBeVisible();
      expect(dialog.queryByRole('button', { name: '取消' })).toBeNull();
      if (key) await user.keyboard(key);
      else await user.click(dialog.getByRole('button', { name: '關閉' }));
      await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
      // The keyboard is back where it was asked.
      const more = (await group()).getByRole('button', { name: 'Codex 的更多動作' });
      await waitFor(() => expect(more).toHaveFocus());
      return asking;
    };

    it.each([
      ['its button', undefined],
      ['Esc', '{Escape}'],
    ])('goes on, and a toast says that it is done (%s)', async (_, key) => {
      const { asked, isDone } = await leave({ key });
      expect(toasts()).toEqual([]);
      await isDone();
      expect(await screen.findByText('已從 Research 移除 Codex')).toBeVisible();
      expect(toasts()).toEqual([expect.objectContaining({ tone: 'success' })]);
      expect(asked()).toHaveLength(1);
      expect((await adding()).getByRole('button', { name: '加入 Codex' })).toBeVisible();
    });

    it('goes on with the settings closed as well', async () => {
      const { user, isDone } = await leave({ inSettings: true });
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      await isDone();
      expect(await screen.findByText('已從 Research 移除 Codex')).toBeVisible();
    });

    it('goes on where the settings went away under the window', async () => {
      const { user, dialog, isDone } = await askStopped(true);
      await user.click(dialog.getByRole('button', { name: '移除' }));
      act(() => goElsewhere());
      await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
      await isDone();
      expect(await screen.findByText('已從 Research 移除 Codex')).toBeVisible();
    });

    it.each([
      [
        apiError('proxy_timeout', 'no answer in time', { proxy: 'Lisbon' }),
        /^代理伺服器「Lisbon」沒有及時回應。/,
        'error',
      ],
      [
        apiError('conflict', 'Codex stays', { reason: 'conversations_running' }),
        /^Codex 的對話還在執行。先結束這個帳號裡的 Codex 對話，再移除。$/,
        'warn',
      ],
    ] as const)(
      'has a toast say of which account, and why, it came to nothing',
      async (...told) => {
        const [error, why, tone] = told;
        const { user, asked, isRefused } = await leave();
        await isRefused(error);
        expect(await screen.findByText('沒能從 Research 移除 Codex')).toBeVisible();
        expect(screen.getByText(why)).toBeVisible();
        expect(toasts()).toEqual([expect.objectContaining({ tone })]);
        // Asked again, it starts over.
        const dialog = await ask(user, 'Research');
        expect(dialog.queryByRole('alert')).toBeNull();
        expect(dialog.getByRole('button', { name: '取消' })).toBeVisible();
        expect(asked()).toHaveLength(1);
      },
    );

    it('is the one the window shows when it is opened again', async () => {
      const { user, dialog, asked, comesTo, isDone } = await askStopped();
      await user.click(dialog.getByRole('checkbox'));
      await user.click(dialog.getByRole('button', { name: '移除並刪除' }));
      comesTo({ kind: 'starting', phase: 'startingLinux' });
      await user.click(dialog.getByRole('button', { name: '關閉' }));
      await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
      const again = await ask(user, 'Research');
      expect(again.getByRole('checkbox')).toBeChecked();
      expect(again.getByText(STARTS_FIRST)).toBeVisible();
      expect(again.getByText(MAY_CLOSE)).toBeVisible();
      const remove = again.getByRole('button', { name: '移除並刪除' });
      expect(remove).toHaveAttribute('aria-disabled', 'true');
      await user.click(remove);
      expect(asked()).toHaveLength(1);
      await isDone();
      // Seen to the end, it needs no toast.
      await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
      expect(toasts()).toEqual([]);
    });
  });

  it('is not said to start an account that is on its way already', async () => {
    const { dialog, comesTo } = await askStopped();
    expect(dialog.getByText(STARTS_FIRST)).toBeVisible();
    comesTo({ kind: 'starting', phase: 'startingLinux' });
    await waitFor(() => expect(dialog.queryByText(STARTS_FIRST)).toBeNull());
  });

  it('that failed in an account that runs leads to what helps', async () => {
    const { user } = open('signedIn', {
      prepare: (connection) =>
        answerWith(connection, 'instance.removeProvider', () => {
          throw new DaemonError(apiError('internal', 'no room'));
        }),
    });
    const dialog = await ask(user);
    await user.click(dialog.getByRole('button', { name: '移除' }));
    const alert = within(await dialog.findByRole('alert'));
    expect(alert.getByRole('button', { name: '顯示記錄' })).toBeVisible();
  });

  it.each([
    ['conversations_running', 'Codex 的對話還在執行', /先結束這個帳號裡的 Codex 對話/],
    ['crew_member', 'Codex 還有協作任務沒做完', /先在協作裡把它的卡移掉/],
    ['crew_lead', 'Codex 正在當駕駛員', /^它正領著「修好『登入』頁」。.*到協作裡停下它/],
    ['only_provider', '這個帳號只有 Codex', /請刪除整個帳號/],
  ] as const)('says why it can’t be, and stays (%s)', async (reason, title, hint) => {
    const { user } = open('signedIn', {
      prepare: ({ scenarios }) => scenarios.codex.refuseRemoval(reason),
    });
    const dialog = await ask(user);
    await user.click(dialog.getByRole('button', { name: '移除' }));
    const alert = within(await dialog.findByRole('alert'));
    expect(alert.getByText(title)).toBeVisible();
    expect(alert.getByText(hint)).toBeVisible();
    await user.click(dialog.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect((await group()).getByText(/^dev@example\.org/)).toBeVisible();
  });
});

describe('the keyboard', () => {
  it('goes on at the button that comes in place of the one pressed', async () => {
    const { user } = open('signedOut', {
      prepare: ({ scenarios }) => scenarios.codex.signInEnds('waits'),
    });
    const codex = await group();
    (await codex.findByRole('button', { name: '登入 Codex' })).focus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(codex.getByRole('button', { name: '取消' })).toHaveFocus());
    await codex.findByRole('button', { name: '再開一次' });
    await user.keyboard('{Enter}');
    await waitFor(() => expect(codex.getByRole('button', { name: '登入 Codex' })).toHaveFocus());
  });

  it('starts there for whoever came for Codex', async () => {
    open('installFailed', { isAskedFor: true });
    const again = await (await group()).findByRole('button', { name: '再裝一次' });
    await waitFor(() => expect(again).toHaveFocus());
  });

  it('is left alone where nobody was', async () => {
    const { connection } = open('installing');
    await group();
    connection.scenarios.codex.play(2, 'signedOut');
    expect(await (await group()).findByRole('button', { name: '登入 Codex' })).toBeVisible();
    expect(document.body).toHaveFocus();
  });
});
