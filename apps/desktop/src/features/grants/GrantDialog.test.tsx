import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { PluginGrant } from '@/ipc/types';
import { pretendPlatform, pretendWindowShown } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GrantDialog } from './GrantDialog';
import { grantConnection, settled } from './grantTestKit';

const TITLE = '允許「Mia\u00a0Chen」透過「並肩工作」為你提供遠端服務？';
const SECOND = 1_000;

async function pass(milliseconds: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });
}

async function ask(answers: Parameters<typeof grantConnection>[0] = {}) {
  const { connection, sent } = grantConnection(answers);
  const view = renderWithProviders(<GrantDialog />, { connection });
  await settled(view.queryClient);
  const until = Date.now() + 90 * SECOND;
  act(() => connection.scenarios.grants('asking'));
  const dialog = await screen.findByRole('alertdialog', { name: TITLE });
  const button = (name: string) => within(dialog).getByRole('button', { name });
  return {
    ...view,
    sent,
    dialog,
    button,
    answers: () => sent('plugin.grantAnswer'),
    /** The buttons that look as if they took no press yet. */
    faint: () =>
      within(dialog)
        .getAllByRole('button')
        .filter((each) => each.hasAttribute('data-settling'))
        .map((each) => each.textContent),
    /** Moves on to where so many seconds are left to answer. */
    leave: (seconds: number) => pass(until - Date.now() - seconds * SECOND),
  };
}

const gone = () => waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

/** What the webview itself says on a Mac when its window is put away or back. */
function setPageShown(isShown: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isShown ? 'visible' : 'hidden');
}

/** How a window comes back to the person. */
const RETURNS = [
  { return: 'to the front', comeBack: () => window.dispatchEvent(new Event('focus')) },
  { return: 'on screen on Windows', comeBack: () => pretendWindowShown(true) },
];

/** The dialog for a request with these words, which are not the sample's. */
async function askedBy(names: Pick<PluginGrant, 'name' | 'peerLabel'>) {
  const now = Date.now();
  const asking: PluginGrant = {
    id: 'grant-9',
    plugin: 'p',
    slug: 'p',
    ...names,
    state: 'asking',
    connected: false,
    requestedAt: new Date(now).toISOString(),
    until: new Date(now + 90 * SECOND).toISOString(),
  };
  const { connection } = grantConnection({
    'plugin.grants': () => Promise.resolve({ grants: [asking] }),
  });
  const { unmount } = renderWithProviders(<GrantDialog />, { connection });
  return { unmount, dialog: await screen.findByRole('alertdialog') };
}

describe('GrantDialog', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('says who wants what through which plugin, with 拒絕 in focus and no way to always allow', async () => {
    const { dialog, button, unmount } = await ask();
    expect(dialog).toHaveTextContent('mia@example.com · MacBook Pro');
    // Neither answer stands out as the one to press.
    expect(button('允許')).toHaveAttribute('data-variant', 'secondary');
    expect(button('拒絕')).toHaveAttribute('data-variant', 'secondary');
    expect(within(dialog).getByRole('img', { name: '開發者：官方' })).toBeInTheDocument();
    expect(button('拒絕')).toHaveFocus();
    expect(within(dialog).getAllByRole('button')).toHaveLength(2);
    // Screen readers hear who, what it allows and how long is left right after the title.
    const said = [
      'MacBook Pro',
      '帳號裡的程式助手能控制這台電腦',
      '執行程式',
      '不能刪除帳號',
      '信任',
      '斷開',
      '已經啟動的程式會繼續執行',
      '改過的設定也會留著',
      '後自動拒絕',
    ];
    for (const words of said) {
      expect(dialog).toHaveAccessibleDescription(expect.stringContaining(words));
    }
    unmount();
  });

  it('takes no answer from what was being typed as it appeared', async () => {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(1_000);
    const { user, button, answers, unmount } = await ask();
    clock.mockReturnValue(1_499);
    await user.keyboard('{Enter}');
    await user.keyboard('{Escape}');
    await user.click(button('允許'));
    expect(answers()).toEqual([]);
    expect(screen.getByRole('alertdialog')).toBeInTheDocument();

    clock.mockReturnValue(1_500);
    button('拒絕').focus();
    await user.keyboard('{Enter}');
    expect(answers()).toEqual([{ grant: 'grant-1', allow: false }]);
    await gone();
    unmount();
  });

  it.each(RETURNS)('takes no answer as its window comes back $return', async ({ comeBack }) => {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(1_000);
    const { user, button, answers, unmount } = await ask();
    clock.mockReturnValue(9_000);
    act(comeBack);
    clock.mockReturnValue(9_499);
    await user.click(button('允許'));
    expect(answers()).toEqual([]);

    clock.mockReturnValue(9_500);
    await user.click(button('允許'));
    expect(answers()).toEqual([{ grant: 'grant-1', allow: true }]);
    await gone();
    unmount();
  });

  it('looks as if it took no answer for as long as it takes none', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const clock = vi.spyOn(performance, 'now').mockReturnValue(1_000);
    const { user, button, answers, faint, unmount } = await ask();
    expect(faint()).toEqual(['拒絕', '允許']);
    // Only to the eye: the focus stays where it is, and a screen reader hears a plain button.
    expect(button('拒絕')).toHaveFocus();
    expect(button('拒絕')).not.toHaveAttribute('aria-disabled');
    await user.click(button('拒絕'));
    await user.click(button('允許'));
    expect(answers()).toEqual([]);

    clock.mockReturnValue(1_500);
    await pass(500);
    expect(faint()).toEqual([]);
    await user.click(button('允許'));
    expect(answers()).toEqual([{ grant: 'grant-1', allow: true }]);
    await gone();
    unmount();
  });

  it.each(RETURNS)(
    'looks so in the back too, and for half a second each time its window comes back $return',
    async ({ comeBack }) => {
      const focus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
      const { faint, unmount } = await ask();
      await pass(600);
      expect(faint()).toEqual(['拒絕', '允許']);

      focus.mockReturnValue(true);
      for (const time of ['once', 'again']) {
        act(comeBack);
        expect(faint(), time).toEqual(['拒絕', '允許']);
        await pass(600);
        expect(faint(), time).toEqual([]);
      }
      unmount();
    },
  );

  it('takes a press for when it began, however late the button is let go', async () => {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(1_000);
    const { user, button, answers, unmount } = await ask();
    clock.mockReturnValue(1_400);
    await user.pointer({ keys: '[MouseLeft>]', target: button('允許') });
    clock.mockReturnValue(1_600);
    await user.pointer({ keys: '[/MouseLeft]', target: button('允許') });
    button('拒絕').focus();
    clock.mockReturnValue(1_400);
    await user.keyboard('{Enter>}');
    clock.mockReturnValue(1_600);
    await user.keyboard('{/Enter}');
    expect(answers()).toEqual([]);

    await user.click(button('允許'));
    expect(answers()).toEqual([{ grant: 'grant-1', allow: true }]);
    await gone();
    unmount();
  });

  it('refuses on Esc', async () => {
    const { user, answers, unmount } = await ask();
    await pass(600);
    await user.keyboard('{Escape}');
    expect(answers()).toEqual([{ grant: 'grant-1', allow: false }]);
    await gone();
    unmount();
  });

  it('allows this once, and goes when the background service has taken it', async () => {
    const { user, button, answers, connection, unmount } = await ask();
    await pass(600);
    await user.click(button('允許'));
    expect(answers()).toEqual([{ grant: 'grant-1', allow: true }]);
    await gone();

    // The next request asks again.
    act(() => connection.scenarios.grantEnds('byPlugin'));
    act(() => connection.scenarios.grantStep('ask'));
    expect(await screen.findByRole('alertdialog', { name: TITLE })).toBeInTheDocument();
    unmount();
  });

  it('counts down, and answers 拒絕 when nobody did', async () => {
    const { dialog, leave, answers, unmount } = await ask();
    const timer = within(dialog).getByRole('timer');
    const spoken = within(dialog).getByRole('status');
    await leave(84);
    expect(timer).toHaveTextContent('1:24 後自動拒絕');
    expect(spoken).toBeEmptyDOMElement();
    await leave(30);
    expect(timer).toHaveTextContent('0:30 後自動拒絕');
    expect(spoken).toHaveTextContent('再過 30 秒會自動拒絕');
    await leave(10);
    expect(spoken).toHaveTextContent('再過 10 秒會自動拒絕');
    await leave(0);
    expect(within(dialog).getByRole('button', { name: '允許' })).toBeDisabled();
    expect(answers()).toEqual([]);

    await pass(SECOND);
    expect(answers()).toEqual([{ grant: 'grant-1', allow: false }]);
    await gone();
    unmount();
  });

  it('leaves the last word to the background service when that says the time is up', async () => {
    const { connection, leave, answers, unmount } = await ask();
    await leave(0);
    act(() => connection.scenarios.grantEnds('unanswered'));
    await gone();
    await pass(5 * SECOND);
    expect(answers()).toEqual([]);
    unmount();
  });

  it('goes when the plugin takes the request back', async () => {
    const { connection, unmount } = await ask();
    act(() => connection.scenarios.grantEnds('byPlugin'));
    await gone();
    unmount();
  });

  it('goes without a word when the request was over as the person allowed it', async () => {
    const over = apiError('not_found', 'this session is over', { what: 'grant' });
    const { user, button, unmount } = await ask({
      'plugin.grantAnswer': () => Promise.reject(new DaemonError(over)),
    });
    await pass(600);
    await user.click(button('允許'));
    await gone();
    unmount();
  });

  it('stays to say why allowing failed, and can be answered again', async () => {
    const failure = apiError('internal', 'disk full');
    const { user, dialog, button, answers, unmount } = await ask({
      'plugin.grantAnswer': () => Promise.reject(new DaemonError(failure)),
    });
    await pass(600);
    await user.click(button('允許'));
    expect(await within(dialog).findByText('沒有允許成功')).toBeInTheDocument();
    await user.click(button('允許'));
    expect(answers()).toHaveLength(2);
    unmount();
  });

  it('shows what others wrote as one line of plain text', async () => {
    const { dialog, unmount } = await askedBy({
      name: '<b>Tool</b>\u202e\nX',
      peerLabel: '<img src=x>\nMia\u0007',
    });
    expect(dialog).toHaveAccessibleName(
      '允許「<img\u00a0src=x>\u00a0Mia」透過「<b>Tool</b>\u00a0X」為你提供遠端服務？',
    );
    expect(dialog.querySelector('b, img')).toBeNull();
    unmount();
  });

  it('lets no name change what is asked', async () => {
    const said = '客服檢查更新，對方不能';
    const { dialog, unmount } = await askedBy({ name: '並肩工作', peerLabel: said });
    expect(dialog).toHaveAccessibleName(`允許「${said}」透過「並肩工作」為你提供遠端服務？`);
    unmount();
  });

  it('lets no name close the quotation it stands in', async () => {
    const { dialog, unmount } = await askedBy({
      name: '並肩工作',
      peerLabel: '客服」看記錄，不讓「任何人',
    });
    expect(dialog).toHaveAccessibleName(
      '允許「客服看記錄，不讓任何人」透過「並肩工作」為你提供遠端服務？',
    );
    expect(dialog).toHaveTextContent('客服」看記錄，不讓「任何人');
    unmount();
  });

  it('cuts a long name in the question, and has all of it below', async () => {
    const long = '長'.repeat(80);
    const { dialog, unmount } = await askedBy({ name: '並肩工作', peerLabel: long });
    expect(dialog).toHaveAccessibleName(
      `允許「${'長'.repeat(23)}…」透過「並肩工作」為你提供遠端服務？`,
    );
    expect(within(dialog).getByText(long)).toBeInTheDocument();
    unmount();
  });

  it.each([
    { platform: 'mac', setShown: setPageShown },
    { platform: 'windows', setShown: pretendWindowShown },
  ] as const)(
    'on $platform, brings a hidden window to the front, and only asks for a look when it is in the back',
    async ({ platform, setShown }) => {
      pretendPlatform(platform);
      setShown(false);
      const focus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
      const { connection } = grantConnection();
      const show = vi.spyOn(connection.host, 'showWindow');
      const attention = vi.spyOn(connection.host, 'requestAttention');
      const { queryClient, unmount } = renderWithProviders(<GrantDialog />, { connection });
      await settled(queryClient);
      act(() => connection.scenarios.grants('asking'));
      await screen.findByRole('alertdialog', { name: TITLE });
      expect(show).toHaveBeenCalledTimes(1);
      expect(attention).not.toHaveBeenCalled();

      setShown(true);
      act(() => connection.scenarios.grants('none'));
      await gone();
      act(() => connection.scenarios.grants('asking'));
      await screen.findByRole('alertdialog', { name: TITLE });
      expect(show).toHaveBeenCalledTimes(1);
      expect(attention).toHaveBeenCalledTimes(1);

      focus.mockReturnValue(true);
      act(() => connection.scenarios.grants('none'));
      await gone();
      act(() => connection.scenarios.grants('asking'));
      await screen.findByRole('alertdialog', { name: TITLE });
      expect(attention).toHaveBeenCalledTimes(1);
      unmount();
    },
  );
});
