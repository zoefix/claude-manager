import { act, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHostRecovery, ErrorCode } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { createDaemonChat } from '../viewer/daemonState';
import { feedViewer, putDaemonChat } from '../viewer/daemonStore';
import { chatRef, DaemonLog } from '../viewer/fixtures/daemonLog';
import { userBody } from '../viewer/fixtures/messages';
import { focusStoppedBar, StoppedBar } from './StoppedBar';

const TAB = 'tab';
const STOPPED = '已停止';
const recovery: ChatHostRecovery = {
  state: 'stopped',
  cause: 'claudeEnded',
  attempt: 3,
  at: '2026-11-21T08:00:00Z',
};
const waiting = (id: string) => ({ id, text: id, images: [], state: 'waiting' as const });

const ended = (patch: Partial<TerminalTab> = {}): TerminalTab => ({
  id: TAB,
  slot: 1,
  kind: 'claude',
  cwd: '/work',
  chat: true,
  title: 'app',
  phase: 'exited',
  exitCode: 0,
  endedByStop: false,
  error: null,
  ...patch,
});

async function bar(
  tab: TerminalTab,
  more: Partial<Parameters<typeof StoppedBar>[0]> = {},
  before = <h1>分頁</h1>,
) {
  const onReopen = vi.fn();
  const onClose = vi.fn();
  const rendered = renderWithProviders(
    <>
      {before}
      <StoppedBar tab={tab} onReopen={onReopen} onClose={onClose} {...more} />
    </>,
  );
  const element = await screen.findByRole('region');
  return { ...rendered, onReopen, onClose, element, words: within(element).getByRole('status') };
}

const linesOf = (words: HTMLElement) => [...words.children].map((line) => line.textContent);

afterEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  useTerminalStore.setState({ tabs: {} });
});

describe('the bar in place of the message box', () => {
  it.each<[string, TerminalTab, Partial<Parameters<typeof StoppedBar>[0]>, string[], string]>([
    [
      'the account stopped',
      ended({ endedByStop: true }),
      {},
      [STOPPED, '帳號已停止，工作階段已結束'],
      '繼續',
    ],
    ['Claude Code ended by itself', ended(), {}, ['工作階段已結束'], '繼續'],
    [
      'it ended with a code',
      ended({ exitCode: 1 }),
      {},
      [STOPPED, '工作階段已結束，離開碼 1'],
      '繼續',
    ],
    [
      'the background service started again',
      ended({ held: { kind: 'ended', reason: 'daemon_restarted' } }),
      {},
      [STOPPED, '已中斷：背景服務重新啟動了'],
      '繼續',
    ],
    [
      'it broke too often',
      ended({ exitCode: 1 }),
      { recovery },
      [STOPPED, 'Claude Code 意外結束，對話接連中斷 3 次，已停止自動重新接上。'],
      '繼續',
    ],
    [
      'the daemon could not go on with it',
      ended({ exitCode: 1 }),
      { failure: '沙箱裡沒有 git' },
      [STOPPED, '沙箱裡沒有 git'],
      '繼續',
    ],
    [
      'another window has it',
      ended({ held: { kind: 'takenOver' } }),
      {},
      ['已由另一個視窗接手'],
      '接回',
    ],
  ])('says so when %s, and how to go on', async (_name, tab, more, lines, action) => {
    const { element, words, user, onReopen, onClose, unmount } = await bar(tab, more);
    expect(linesOf(words)).toEqual(lines);
    expect(element).toHaveAccessibleName(lines[0]);
    await user.click(within(element).getByRole('button', { name: action }));
    expect(onReopen).toHaveBeenCalledTimes(1);
    await user.click(within(element).getByRole('button', { name: '關閉' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('says what waits in line is sent as it goes on, unless another window has it', async () => {
    showChat(TAB, { waiting: [waiting('one'), waiting('two')] });
    const mine = await bar(ended({ endedByStop: true }));
    expect(mine.words).toHaveTextContent('還有 2 則排隊的訊息，繼續後會送出');
    mine.unmount();
    const theirs = await bar(ended({ held: { kind: 'takenOver' } }));
    expect(theirs.words).not.toHaveTextContent('排隊的訊息');
    theirs.unmount();
  });

  it.each([
    ['a used-up limit keeps', { window: 'five_hour', resetsAt: null }, '立即送出'],
    ['was not sent', null, '再送一次'],
  ])('says that what %s takes one press more', async (_name, usageLimit, button) => {
    showChat(TAB, {
      waiting: [{ ...waiting('one'), state: 'failed' }, waiting('two')],
      usageLimit,
    });
    const { words, unmount } = await bar(ended({ endedByStop: true }));
    expect(words).not.toHaveTextContent('繼續後會送出');
    expect(words).toHaveTextContent(`還有 2 則訊息先留著，繼續後按「${button}」才會送出`);
    unmount();
  });

  it('goes on only once the session has gone, and shows that it is on its way', async () => {
    const stopping = await bar(ended({ phase: 'ready', endedByStop: true }));
    const button = within(stopping.element).getByRole('button', { name: '繼續' });
    expect(button).toBeDisabled();
    await stopping.user.click(button);
    expect(stopping.onReopen).not.toHaveBeenCalled();
    stopping.unmount();
    const checking = await bar(ended(), { isChecking: true });
    const pending = within(checking.element).getByRole('button', { name: '繼續' });
    expect(pending).toHaveAttribute('data-pending');
    expect(pending.querySelector('.lucide')).toBeNull();
    await checking.user.click(pending);
    expect(checking.onReopen).not.toHaveBeenCalled();
    checking.unmount();
  });

  it('takes the keyboard the message box left, and no other', async () => {
    const alone = await bar(ended());
    expect(alone.element).toHaveFocus();
    // A stray Enter starts nothing.
    await alone.user.keyboard('{Enter}');
    expect(alone.onReopen).not.toHaveBeenCalled();
    alone.unmount();

    // biome-ignore lint/a11y/noAutofocus: someone is typing elsewhere as it comes.
    const typing = await bar(ended(), {}, <input autoFocus aria-label="別處" />);
    expect(screen.getByRole('textbox', { name: '別處' })).toHaveFocus();
    act(() => expect(focusStoppedBar(TAB)).toBe(true));
    expect(typing.element).toHaveFocus();
    typing.unmount();
    expect(focusStoppedBar(TAB)).toBe(false);
  });
});

describe('the bar of a conversation its agent keeps, or no longer does', () => {
  const PAST = '這段對話沒有在進行';
  const ARCHIVED = '這段對話已經從列表拿掉';
  const MISSING = 'Codex 那邊已經沒有這段對話的紀錄';
  const READ_ONLY = '只能看，不能接著聊';
  const kept = { until: '2026-11-21T08:00:00Z' };

  /** What was read of it: `words`, and why it cannot go on, if that is what `code` says. */
  function read(words: string | null, code: ErrorCode | null, more = {}): void {
    const log = new DaemonLog();
    if (words) log.add('user-1', userBody(words));
    putDaemonChat(TAB, createDaemonChat(chatRef()));
    feedViewer(TAB, { kind: 'opened', opened: { ...log.opened(), ...more } });
    if (code) feedViewer(TAB, { kind: 'refused', code });
  }
  const codex = (patch: Partial<TerminalTab> = {}): TerminalTab => {
    const tab = ended({ provider: 'codex', ...patch });
    useTerminalStore.setState({ tabs: { [TAB]: tab } });
    return tab;
  };
  const buttonsOf = (element: HTMLElement) =>
    within(element)
      .getAllByRole('button')
      .map((button) => button.textContent);

  it.each<[string, Partial<TerminalTab>, ErrorCode | null, string[], string | null]>([
    ['it was only opened to be read', { isPast: true }, null, [PAST], '繼續'],
    ['it was put away', { isPast: true }, 'codex_conversation_archived', [ARCHIVED], '拿回來'],
    [
      'it was put away after it ended here',
      { endedByStop: true },
      'codex_conversation_archived',
      [ARCHIVED],
      '拿回來',
    ],
    ['it is gone', { isPast: true }, 'codex_conversation_missing', [MISSING, READ_ONLY], null],
    [
      'another window has it, whatever was said of it before',
      { held: { kind: 'takenOver' } },
      'codex_conversation_archived',
      ['已由另一個視窗接手'],
      '接回',
    ],
  ])('says so when %s, with the one way on there is', async (_name, patch, code, lines, way) => {
    read('hello', code);
    const { element, words, user, onReopen, onClose, unmount } = await bar(codex(patch));
    expect(linesOf(words)).toEqual(lines);
    expect(element).toHaveAccessibleName(lines[0]);
    expect(buttonsOf(element)).toEqual(way === null ? ['關閉'] : ['關閉', way]);
    if (way !== null) {
      await user.click(within(element).getByRole('button', { name: way }));
      expect(onReopen).toHaveBeenCalledOnce();
    }
    await user.click(within(element).getByRole('button', { name: '關閉' }));
    expect(onClose).toHaveBeenCalledOnce();
    unmount();
  });

  it('says up to when it goes, where it is the copy on this computer', async () => {
    read('hello', null, { kept });
    const first = await bar(codex({ isPast: true }));
    const [title, upTo] = linesOf(first.words);
    expect(title).toBe(PAST);
    expect(upTo).toMatch(/^看到的是留在這台電腦上的內容，到 11月21日.+ 為止$/);
    first.unmount();
    read('hello', 'codex_conversation_missing', { kept });
    const gone = await bar(codex({ isPast: true }));
    expect(linesOf(gone.words)).toEqual([MISSING, READ_ONLY, upTo]);
    gone.unmount();
  });

  it('does not call it readable, nor say what is seen, where nothing is there', async () => {
    read(null, 'codex_conversation_missing', { kept });
    const { words } = await bar(codex({ isPast: true }));
    expect(linesOf(words)).toEqual([MISSING]);
  });

  it('promises to send nothing where there is no way on', async () => {
    read('hello', 'codex_conversation_missing');
    act(() =>
      useChatStore.setState(({ chats }) => {
        const chat = chats[TAB];
        return chat ? { chats: { ...chats, [TAB]: { ...chat, waiting: [waiting('one')] } } } : {};
      }),
    );
    const { words } = await bar(codex());
    expect(linesOf(words)).toEqual([MISSING, READ_ONLY]);
  });
});
