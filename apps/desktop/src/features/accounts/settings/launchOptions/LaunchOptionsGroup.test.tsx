import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { MOCK_LAUNCH_OPTIONS } from '@/ipc/mock/claudeOptions';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeLaunchOption } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GeneralSection } from '../GeneralSection';
import { LaunchOptionsGroup } from './LaunchOptionsGroup';

const CODE_MODE_VARIABLE = 'CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1';

/** A catalog entry a newer daemon might send, which this version has no words for. */
function option(fields: Pick<ClaudeLaunchOption, 'id'> & Partial<ClaudeLaunchOption>) {
  return {
    flags: [],
    env: [],
    decidedBy: [],
    isForPrintMode: false,
    isForApp: true,
    isRisky: false,
    isExperimental: false,
    ...fields,
  } satisfies ClaudeLaunchOption;
}

function General({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? <GeneralSection view={view} /> : null;
}

function quiet(options: { latency?: number } = {}) {
  return createMockConnection({ live: false, latency: 0, ...options });
}

/** Answers `method` with `answer` instead of the mock's own handler. */
function stub(connection: MockConnection, method: string, answer: () => Promise<unknown>) {
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (name: string, params: unknown) =>
    name === method ? answer() : call(name as never, params as never)) as typeof call;
}

async function press(control: HTMLElement, user: { keyboard: (keys: string) => Promise<void> }) {
  control.focus();
  await user.keyboard(' ');
}

/** What is worth knowing of an option, behind its ⓘ. */
async function about(user: ReturnType<typeof renderWithProviders>['user'], name: string) {
  await user.click(screen.getByRole('button', { name }));
  return screen.findByRole('dialog', { name });
}

describe('an account’s Claude launch options', () => {
  it('shows one switch per catalog entry, with its flags and what it does', async () => {
    const connection = quiet();
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const chrome = await screen.findByRole('switch', { name: 'Claude in Chrome' });
    const skip = screen.getByRole('switch', { name: '略過權限確認' });
    expect(chrome).toBeChecked();
    expect(skip).not.toBeChecked();
    expect(chrome).toHaveAccessibleDescription(expect.stringContaining('用這個帳號的瀏覽器開網頁'));
    expect(chrome).toHaveAccessibleDescription(expect.stringContaining('--chrome'));
    expect(screen.getByText('--dangerously-skip-permissions')).toBeVisible();
    const group = screen.getByRole('group', { name: '啟動參數' });
    expect(within(group).getAllByRole('switch')).toHaveLength(MOCK_LAUNCH_OPTIONS.length);
    expect(group).toHaveTextContent('已在執行的工作階段維持原本的參數');
    unmount();
    connection.dispose();
  });

  it('turns an option on and off with the whole set, and the next session gets it', async () => {
    const connection = quiet();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const codeMode = await screen.findByRole('switch', { name: 'Code Mode' });
    expect(codeMode).not.toBeChecked();

    await press(codeMode, user);
    await waitFor(() => expect(codeMode).toBeChecked());
    expect(codeMode).toHaveFocus();
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { claudeOptions: ['code-mode'] },
    });
    const research = () => connection.client.call('instance.get', { instance: ids.research });
    await waitFor(async () =>
      expect((await research()).instance.claudeOptions).toEqual(['code-mode']),
    );

    await press(codeMode, user);
    await waitFor(() => expect(codeMode).not.toBeChecked());
    expect(call).toHaveBeenLastCalledWith('instance.update', {
      id: ids.research,
      patch: { claudeOptions: [] },
    });
    unmount();
    connection.dispose();
  });

  it('offers Claude in Chrome only while it is on, so that it can be turned off', async () => {
    const connection = quiet();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const chrome = await screen.findByRole('switch', { name: 'Claude in Chrome' });
    expect(chrome).toBeChecked();

    await press(chrome, user);
    await waitFor(() =>
      expect(screen.queryByRole('switch', { name: 'Claude in Chrome' })).not.toBeInTheDocument(),
    );
    expect(screen.getByRole('switch', { name: 'Code Mode' })).toBeVisible();
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.work,
      patch: { claudeOptions: [] },
    });
    unmount();
    connection.dispose();
  });

  it('keeps ids a newer version turned on when it changes the set', async () => {
    const view = sampleInstance('research');
    view.instance.claudeOptions = ['from-a-newer-version'];
    const onChange = vi.fn();
    const { user, unmount } = renderWithProviders(
      <LaunchOptionsGroup view={view} onChange={onChange} />,
    );
    await press(await screen.findByRole('switch', { name: 'Code Mode' }), user);
    expect(onChange).toHaveBeenCalledWith(['code-mode', 'from-a-newer-version']);
    unmount();
  });

  it('names an option it has no words for by its flags', async () => {
    const connection = quiet();
    stub(connection, 'claude.launchOptions', async () => [
      ...MOCK_LAUNCH_OPTIONS,
      option({ id: 'turbo', flags: ['--turbo'] }),
    ]);
    const { unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const turbo = await screen.findByRole('switch', { name: '--turbo' });
    expect(turbo).not.toHaveAccessibleDescription();
    expect(screen.getAllByText('--turbo')).toHaveLength(1);
    unmount();
    connection.dispose();
  });

  it('names an option it has no words for by the variables it sets', async () => {
    const connection = quiet();
    stub(connection, 'claude.launchOptions', async () => [
      ...MOCK_LAUNCH_OPTIONS,
      option({ id: 'turbo', env: [{ name: 'CLAUDE_CODE_TURBO', value: '1' }] }),
      option({ id: 'warp', flags: ['--warp'], env: [{ name: 'WARP', value: 'on' }] }),
    ]);
    const { unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const turbo = await screen.findByRole('switch', { name: 'CLAUDE_CODE_TURBO=1' });
    expect(turbo).not.toHaveAccessibleDescription();
    expect(screen.getAllByText('CLAUDE_CODE_TURBO=1')).toHaveLength(1);
    expect(
      screen.getByRole('switch', { name: 'WARP=on --warp' }),
    ).not.toHaveAccessibleDescription();
    unmount();
    connection.dispose();
  });

  it('marks Code Mode experimental, with the variable it sets and what to know first', async () => {
    const connection = quiet();
    const { user, unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const codeMode = await screen.findByRole('switch', { name: 'Code Mode' });
    expect(codeMode).not.toBeChecked();
    expect(screen.getByText('實驗性')).toBeVisible();
    expect(screen.getByText(CODE_MODE_VARIABLE)).toBeVisible();
    for (const part of ['實驗性', '執行較久的指令時也能繼續回覆你', CODE_MODE_VARIABLE]) {
      expect(codeMode).toHaveAccessibleDescription(expect.stringContaining(part));
    }
    const note = await about(user, '關於 Code Mode');
    expect(within(note).getByText('第一次使用時，Claude Code 會在終端機請你確認。')).toBeVisible();
    for (const part of [
      '以 claude\u00a0-p 執行的不會使用',
      '只能在 Code Mode 開啟時接續',
      '並改用一般模式繼續',
    ]) {
      expect(note.textContent).toContain(part);
    }
    await user.keyboard('{Escape}');
    // Only experimental options carry the mark.
    expect(screen.getAllByText('實驗性')).toHaveLength(1);
    for (const name of ['略過權限確認', '全螢幕介面']) {
      expect(screen.getByRole('switch', { name })).not.toHaveAccessibleDescription(
        expect.stringContaining('實驗性'),
      );
    }
    unmount();
    connection.dispose();
  });

  it('turns Code Mode on right away, without asking first', async () => {
    const connection = quiet();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const codeMode = await screen.findByRole('switch', { name: 'Code Mode' });

    await press(codeMode, user);
    await waitFor(() => expect(codeMode).toBeChecked());
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { claudeOptions: ['code-mode'] },
    });
    unmount();
    connection.dispose();
  });

  it('offers the fullscreen interface for claudeN, with how it changes the terminal', async () => {
    const view = sampleInstance('research');
    view.instance.claudeOptions = ['chrome', 'fullscreen'];
    const onChange = vi.fn();
    const { user, unmount } = renderWithProviders(
      <LaunchOptionsGroup view={view} onChange={onChange} />,
    );
    const fullscreen = await screen.findByRole('switch', { name: '全螢幕介面' });
    expect(fullscreen).toBeChecked();
    expect(screen.getByText('CLAUDE_CODE_NO_FLICKER=1')).toBeVisible();
    expect(fullscreen).toHaveAccessibleDescription(expect.stringContaining('佔滿整個視窗'));
    const note = await about(user, '關於全螢幕介面');
    for (const part of [
      'App 裡的終端機與對話分頁維持原本的畫面',
      '按 Ctrl+O 再按 /',
      'tmux\u00a0-CC',
      'CLAUDE_CODE_NO_FLICKER=0',
    ]) {
      expect(note.textContent).toContain(part);
    }
    await user.keyboard('{Escape}');
    expect(fullscreen).not.toHaveAccessibleDescription(expect.stringContaining('實驗性'));

    await press(fullscreen, user);
    expect(onChange).toHaveBeenCalledWith(['chrome']);
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    unmount();
  });

  it('tells Windows about SSH instead of the Mac’s keys and tmux', async () => {
    const agent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0');
    const view = sampleInstance('research');
    view.instance.claudeOptions = ['fullscreen'];
    const { user, unmount } = renderWithProviders(
      <LaunchOptionsGroup view={view} onChange={vi.fn()} />,
    );
    const fullscreen = await screen.findByRole('switch', { name: '全螢幕介面' });
    const note = await about(user, '關於全螢幕介面');
    expect(note.textContent).toContain('經 SSH 連進這台電腦時');
    expect(note.textContent).not.toMatch(/Mac|tmux/);
    expect(fullscreen).not.toHaveAccessibleDescription(expect.stringContaining('Mac'));
    expect(fullscreen).not.toHaveAccessibleDescription(expect.stringContaining('tmux'));
    unmount();
    agent.mockRestore();
  });

  it('keeps Code Mode in order with the account’s other options', async () => {
    const view = sampleInstance('research');
    view.instance.claudeOptions = ['chrome', 'skip-permissions'];
    const onChange = vi.fn();
    const { user, unmount } = renderWithProviders(
      <LaunchOptionsGroup view={view} onChange={onChange} />,
    );
    await press(await screen.findByRole('switch', { name: 'Code Mode' }), user);
    expect(onChange).toHaveBeenCalledWith(['chrome', 'code-mode', 'skip-permissions']);
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    unmount();
  });

  it('asks before skipping permission prompts, and changes nothing when cancelled', async () => {
    const connection = quiet();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const skip = await screen.findByRole('switch', { name: '略過權限確認' });

    await press(skip, user);
    const dialog = await screen.findByRole('alertdialog', { name: '要略過權限確認嗎？' });
    expect(dialog).toHaveTextContent('包括這個帳號可寫入的共用資料夾');
    await waitFor(() => expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus());
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(skip).not.toBeChecked();
    expect(call).not.toHaveBeenCalledWith('instance.update', expect.anything());

    await press(skip, user);
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: '開啟' }),
    );
    await waitFor(() => expect(skip).toBeChecked());
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { claudeOptions: ['skip-permissions'] },
    });

    // Turning it off again needs no question.
    await press(skip, user);
    await waitFor(() => expect(skip).not.toBeChecked());
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(call).toHaveBeenLastCalledWith('instance.update', {
      id: ids.research,
      patch: { claudeOptions: [] },
    });
    unmount();
    connection.dispose();
  });

  it('asks in general words before a risky option it has no words for', async () => {
    const connection = quiet();
    stub(connection, 'claude.launchOptions', async () => [
      option({ id: 'yolo', flags: ['--yolo'], isRisky: true }),
    ]);
    const { user, unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    await press(await screen.findByRole('switch', { name: '--yolo' }), user);
    expect(await screen.findByRole('alertdialog', { name: '要開啟「--yolo」嗎？' })).toBeVisible();
    unmount();
    connection.dispose();
  });

  it('lets a change settle before the next one, keeping the switch in reach', async () => {
    const connection = quiet({ latency: 300 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<General id={ids.research} />, { connection });
    const codeMode = await screen.findByRole('switch', { name: 'Code Mode' }, { timeout: 3000 });
    await press(codeMode, user);
    expect(codeMode).toBeChecked();
    await user.keyboard(' ');
    expect(codeMode).toBeChecked();
    expect(codeMode).toHaveFocus();
    await waitFor(
      async () =>
        expect(
          (await connection.client.call('instance.get', { instance: ids.research })).instance
            .claudeOptions,
        ).toEqual(['code-mode']),
      { timeout: 3000 },
    );
    expect(call.mock.calls.filter(([method]) => method === 'instance.update')).toHaveLength(1);
    unmount();
    connection.dispose();
  });
});
