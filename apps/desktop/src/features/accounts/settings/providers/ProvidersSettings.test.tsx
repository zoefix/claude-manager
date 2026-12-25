import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { getUiPreferences, rememberSettingsProvider, setUiPreferences } from '@/app/uiPreferences';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { useInstanceById } from '@/ipc/queries';
import type { ChatHelloReply, InstanceId } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Button } from '@/ui/Button';
import type { AccountSettingsField } from '../../accountSettingsSections';
import { GeneralSection } from '../GeneralSection';

function General({ id }: { id: InstanceId }) {
  const view = useInstanceById(id);
  return view ? <GeneralSection view={view} /> : null;
}

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  setUiPreferences({ settingsProvider: {} });
});

interface Scene {
  codex?: MockCodexCase;
  engines?: MockEngineCase;
  prepare?: (connection: MockConnection) => void;
}

function connect({ codex = 'none', engines, prepare }: Scene): MockConnection {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(2, codex);
  if (engines) connection.scenarios.engines(2, engines);
  prepare?.(connection);
  return connection;
}

/** The general settings of an account whose agents stand as `scene` says. */
function open(scene: Scene) {
  const connection = connect(scene);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<General id={ids.personal} />, { connection });
  dispose = view.unmount;
  return { ...view, call };
}

/** The settings of an account with Codex alone. */
async function openCodexAlone(which: MockCodexCase) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { instance } = await connection.client.call('instance.create', {
    name: 'Alone',
    timezone: 'UTC',
    hasClaude: false,
    hasCodex: true,
  });
  await connection.client.call('instance.start', { instance: instance.id, wait: true });
  connection.scenarios.codex.play(instance.slot, which);
  const view = renderWithProviders(<General id={instance.id} />, { connection });
  dispose = view.unmount;
  return view;
}

/** The whole window of settings, opened the way the rest of the app does. */
function openWindow(scene: Scene, field?: AccountSettingsField) {
  function Open() {
    const dialogs = useDialogs();
    return (
      <Button
        onPress={() =>
          dialogs.open({
            kind: 'accountSettings',
            instanceId: ids.personal,
            section: 'general',
            field,
          })
        }
      >
        settings
      </Button>
    );
  }
  const view = renderWithProviders(<Open />, { connection: connect(scene) });
  dispose = view.unmount;
  return {
    ...view,
    press: async () => view.user.click(await screen.findByRole('button', { name: 'settings' })),
  };
}

const agents = async () => within(await screen.findByRole('tablist', { name: '程式助手' }));
const tabs = async () => (await agents()).getAllByRole('tab');
const chosen = async () =>
  (await agents()).getByRole('tab', { selected: true }).getAttribute('aria-label');
const settingsOf = async (name: string) =>
  screen.findByRole('tabpanel', { name: new RegExp(`^${name}，`) });
const titles = (card: HTMLElement) =>
  within(card)
    .getAllByRole('heading')
    .map((heading) => `${heading.tagName} ${heading.textContent}`);

describe('the agents of an account that has several', () => {
  it('are tabs, which say how each stands, who is signed in, and which of how many it is', async () => {
    open({ codex: 'signedOut' });
    const [claude, codex, ...more] = await tabs();
    expect(more).toEqual([]);
    expect(claude).toHaveAccessibleName('Claude，已登入');
    expect(claude).toHaveAccessibleDescription('hello@example.net · CLI');
    expect(claude).toHaveAttribute('aria-posinset', '1');
    expect(claude).toHaveAttribute('aria-setsize', '2');
    expect(codex).toHaveAccessibleName('Codex，還沒登入');
    expect(codex).toHaveAccessibleDescription('OpenAI 的程式助手');
    expect(codex).toHaveAttribute('aria-posinset', '2');
    expect(codex).toHaveAttribute('aria-setsize', '2');
  });

  it('are gone through with the arrow keys, and each shows its own settings alone', async () => {
    const { user } = open({ codex: 'signedIn' });
    const [claude, codex] = await tabs();
    claude?.focus();
    expect(await settingsOf('Claude')).toBeVisible();
    await user.keyboard('{ArrowRight}');
    expect(codex).toHaveFocus();
    expect(codex).toHaveAttribute('aria-selected', 'true');
    expect(await settingsOf('Codex')).toBeVisible();
    expect(screen.queryByRole('tabpanel', { name: /^Claude/ })).toBeNull();
    expect(screen.queryByRole('group', { name: '啟動參數' })).toBeNull();
    await user.keyboard('{ArrowRight}');
    expect(claude).toHaveFocus();
    await user.keyboard('{End}');
    expect(codex).toHaveFocus();
    await user.keyboard('{Home}');
    expect(claude).toHaveFocus();
    expect(await settingsOf('Claude')).toBeVisible();
  });

  it('have the same parts, under the same names and in the same order', async () => {
    const { user } = open({ codex: 'signedIn' });
    const [claude, codex] = await tabs();
    await user.click(claude as HTMLElement);
    expect(titles(await settingsOf('Claude'))).toEqual([
      'H2 Claude',
      'H3 登入',
      'H3 開啟方式',
      'H3 啟動參數',
      'H3 版本',
    ]);
    await user.click(codex as HTMLElement);
    expect(titles(await settingsOf('Codex'))).toEqual(['H2 Codex', 'H3 登入', 'H3 版本']);
  });

  it('go without a part they have nothing for', async () => {
    // Nobody knows yet which version it is, and there is nothing to install.
    open({
      codex: 'unknown',
      prepare: () => rememberSettingsProvider(ids.personal, 'codex'),
    });
    expect(titles(await settingsOf('Codex'))).toEqual(['H2 Codex', 'H3 登入']);
  });

  it.each<[string, Scene, string]>([
    ['the first there is something to see to with', { codex: 'signedOut' }, 'Codex，還沒登入'],
    [
      'the first of two like that',
      { codex: 'signedOut', engines: 'cliEnded' },
      'Claude，需要重新登入',
    ],
    ['else simply the first', { codex: 'signedIn' }, 'Claude，已登入'],
  ])('show at first %s', async (_, scene, name) => {
    open(scene);
    expect(await chosen()).toBe(name);
  });

  it('stay with the one on screen whatever happens meanwhile', async () => {
    const { connection } = open({ codex: 'signedOut' });
    expect(await chosen()).toBe('Codex，還沒登入');
    connection.scenarios.codex.play(2, 'signedIn');
    connection.scenarios.engines(2, 'cliEnded');
    await waitFor(async () => expect(await chosen()).toBe('Codex，已登入'));
    // Its settings say it as well, for whoever does not see the tab change.
    expect(within(await settingsOf('Codex')).getByRole('status')).toHaveTextContent(
      'Codex，已登入',
    );
  });

  it('show the one chosen last the next time, for this account', async () => {
    const { user } = open({ codex: 'signedOut' });
    await user.click((await tabs())[0] as HTMLElement);
    expect(getUiPreferences().settingsProvider).toMatchObject({ [ids.personal]: 'claude' });
    dispose?.();
    open({ codex: 'signedOut' });
    expect(await chosen()).toBe('Claude，已登入');
  });

  it('do not trip over one remembered that is not there any more', async () => {
    rememberSettingsProvider(ids.personal, 'another');
    open({ codex: 'signedIn' });
    expect(await chosen()).toBe('Claude，已登入');
  });

  it('are counted together for the tasks at once, by name', async () => {
    open({ codex: 'signedIn' });
    expect(
      await screen.findByText(
        'Claude 和 Codex 自己開的子對話、正在跑的協作任務，合起來同時最多幾個；你手動開的對話不受限制。',
      ),
    ).toBeVisible();
  });
});

describe('whoever comes for one agent', () => {
  it('sees that one, at what is to be done there, and is not taken there the next time', async () => {
    rememberSettingsProvider(ids.personal, 'claude');
    const { press, user } = openWindow({ codex: 'signedOut' }, 'codex');
    await press();
    const card = within(await settingsOf('Codex'));
    await waitFor(() => expect(card.getByRole('button', { name: '登入 Codex' })).toHaveFocus());
    expect(getUiPreferences().settingsProvider).toMatchObject({ [ids.personal]: 'claude' });
    // Looking at the other one meanwhile is the person's own choice.
    await user.click((await tabs())[0] as HTMLElement);
    expect(await chosen()).toBe('Claude，已登入');
  });

  it('for the version of Claude Code finds it among Claude’s settings', async () => {
    rememberSettingsProvider(ids.personal, 'codex');
    const { press } = openWindow({ codex: 'signedIn' }, 'claudeVersion');
    await press();
    const version = within(within(await settingsOf('Claude')).getByRole('group', { name: '版本' }));
    await waitFor(() =>
      expect(version.getByRole('button', { name: /Claude Code$/ })).toHaveFocus(),
    );
  });

  it('for signing in to Claude finds what helps', async () => {
    const { press } = openWindow({ codex: 'signedIn', engines: 'nobody' }, 'claude');
    await press();
    const card = within(await settingsOf('Claude'));
    await waitFor(() => expect(card.getByRole('button', { name: '登入 CLI' })).toHaveFocus());
  });
});

describe('the only agent of an account', () => {
  it('has the same head, with its parts, and nothing to switch to', async () => {
    open({});
    const card = await screen.findByRole('region', { name: 'Claude，已登入' });
    expect(screen.queryByRole('tab')).toBeNull();
    await within(card).findByRole('group', { name: '啟動參數' });
    expect(titles(card)).toEqual(['H2 Claude', 'H3 登入', 'H3 開啟方式', 'H3 啟動參數', 'H3 版本']);
    const head = within(card).getByRole('heading', { level: 2 }).closest('header');
    expect(head).toHaveTextContent('hello@example.net · CLI');
    expect(within(card).getByRole('status')).toHaveTextContent('已登入');
  });

  it('can be Codex, whose settings are the same as beside another', async () => {
    await openCodexAlone('signedIn');
    const card = await screen.findByRole('region', { name: 'Codex，已登入' });
    expect(titles(card)).toEqual(['H2 Codex', 'H3 登入', 'H3 版本']);
    expect(within(card).getByText('dev@example.org · ChatGPT Plus')).toBeVisible();
    expect(screen.queryByText('Claude 照常使用')).toBeNull();
    expect(
      screen.getByText(/^Codex 自己開的子對話、正在跑的協作任務，合起來同時最多幾個/),
    ).toBeVisible();
  });

  it('leaves the others to one quiet line at the very end', async () => {
    open({});
    const add = await screen.findByRole('region', { name: '再裝一家' });
    expect(within(add).getByText('Codex，OpenAI 的程式助手')).toBeVisible();
    const tasks = screen.getByRole('region', { name: '同時進行的任務' });
    expect(tasks.compareDocumentPosition(add)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(add.nextElementSibling).toBeNull();
    dispose?.();
    open({ codex: 'signedIn' });
    await tabs();
    expect(screen.queryByRole('region', { name: '再裝一家' })).toBeNull();
  });

  it('is all that is ever named where the background service has no other', async () => {
    const { queryClient } = open({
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
    expect(screen.getByRole('region', { name: 'Claude，已登入' })).toBeVisible();
    expect(screen.queryByText(/Codex/)).toBeNull();
  });

  it('once joined by another, is one of two tabs, with the keyboard at the new one', async () => {
    const { user } = open({});
    await user.click(await screen.findByRole('button', { name: '加入 Codex' }));
    const codex = await screen.findByRole('tab', { name: /^Codex/, selected: true });
    await waitFor(() => expect(codex).toHaveFocus());
    expect(await settingsOf('Codex')).toBeVisible();
    expect(getUiPreferences().settingsProvider).toMatchObject({ [ids.personal]: 'codex' });
  });
});

describe('「⋯」 of an agent', () => {
  const items = () => screen.getAllByRole('menuitem').map((item) => item.textContent);

  it('has the same for each, in the same order', async () => {
    const { user } = open({ codex: 'signedIn' });
    await user.click(await screen.findByRole('button', { name: 'Claude 的更多動作' }));
    expect(items()).toEqual(['顯示記錄', '登出 CLI', '移除 Claude…']);
    await user.keyboard('{Escape}');
    await user.click((await tabs())[1] as HTMLElement);
    await user.click(await screen.findByRole('button', { name: 'Codex 的更多動作' }));
    expect(items()).toEqual(['顯示記錄', '登出', '移除 Codex…']);
  });

  it('shows the app’s log', async () => {
    const { user } = open({});
    await user.click(await screen.findByRole('button', { name: 'Claude 的更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '顯示記錄' }));
    expect(await screen.findByRole('dialog')).toHaveAccessibleName(/記錄/);
  });

  it.each<[MockEngineCase, string, string, string]>([
    ['both', '登出 CLI', 'hello@example.net', 'cli'],
    ['same', '登出 CLI', 'hello@example.net', 'cli'],
    ['desktopReady', '取消授權', 'studio@example.com', 'desktop'],
  ])(
    'signs out of the sign-in Claude’s conversations work with, once that is confirmed (%s)',
    async (which, label, email, engine) => {
      const { user, call } = open({ engines: which });
      await user.click(await screen.findByRole('button', { name: 'Claude 的更多動作' }));
      await user.click(await screen.findByRole('menuitem', { name: label }));
      const ask = await screen.findByRole('alertdialog', { name: new RegExp(email) });
      expect(call).not.toHaveBeenCalledWith('engine.signOut', expect.anything());
      await user.click(within(ask).getByRole('button', { name: label }));
      expect(call).toHaveBeenCalledWith('engine.signOut', { instance: ids.personal, engine });
    },
  );

  it.each<[MockEngineCase]>([['nobody'], ['desktopOnly']])(
    'has nobody to sign out where there is no sign-in that works (%s)',
    async (which) => {
      const { user } = open({ engines: which });
      await user.click(await screen.findByRole('button', { name: 'Claude 的更多動作' }));
      expect(items()).toEqual(['顯示記錄', '移除 Claude…這個帳號只有 Claude']);
    },
  );

  it.each([
    ['Codex', () => openCodexAlone('signedIn')],
    ['Claude', async () => open({})],
  ])('does not take the only one out, and says why (%s)', async (name, opened) => {
    const { user } = await opened();
    await user.click(await screen.findByRole('button', { name: `${name} 的更多動作` }));
    const remove = await screen.findByRole('menuitem', { name: new RegExp(`^移除 ${name}…`) });
    expect(remove).toHaveAttribute('aria-disabled', 'true');
    expect(remove).toHaveTextContent(`這個帳號只有 ${name}`);
  });

  it.each([
    ['Claude', 'Codex', 'claude'],
    ['Codex', 'Claude', 'codex'],
  ] as const)('takes %s out, which leaves %s, and has it back', async (name, other, provider) => {
    const { user, call } = open({ codex: 'signedIn' });
    await user.click((await agents()).getByRole('tab', { name: new RegExp(`^${name}`) }));
    await user.click(await screen.findByRole('button', { name: `${name} 的更多動作` }));
    await user.click(await screen.findByRole('menuitem', { name: `移除 ${name}…` }));
    const ask = await screen.findByRole('alertdialog', { name: `從 Personal 移除 ${name}？` });
    await user.click(within(ask).getByRole('button', { name: '移除' }));
    expect(call).toHaveBeenCalledWith('instance.removeProvider', {
      instance: ids.personal,
      provider,
      deletesRecords: false,
    });
    expect(await screen.findByRole('region', { name: `${other}，已登入` })).toBeVisible();
    expect(screen.queryByRole('tablist')).toBeNull();
    // The keyboard goes on where the other one is changed.
    const more = screen.getByRole('button', { name: `${other} 的更多動作` });
    await waitFor(() => expect(more).toHaveFocus());
    await user.click(await screen.findByRole('button', { name: `加入 ${name}` }));
    const back = await screen.findByRole('tab', { name: new RegExp(`^${name}，`) });
    expect(back).toHaveAttribute('aria-selected', 'true');
  });
});
