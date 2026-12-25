// A conversation with Codex that nobody has open, opened to be read: what was said in it, or what
// keeps that away, over the one bar that has the way on.
import { act, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ErrorCode } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from './ChatView';
import { useChatStore } from './chatStore';
import { ChatFindBar } from './find/ChatFindBar';
import { StoppedBar } from './stopped/StoppedBar';
import { createDaemonChat } from './viewer/daemonState';
import { feedViewer, putDaemonChat } from './viewer/daemonStore';
import { showEarlier } from './viewer/daemonWatch';
import { chatRef, DaemonLog, SESSION } from './viewer/fixtures/daemonLog';
import { userBody } from './viewer/fixtures/messages';
import type { ViewerInput } from './viewer/viewerTypes';
import { endView, INITIAL_VIEW } from './viewer/viewState';

const TAB = 'tab';
const OLDER = 'hb.user-1';
const EARLIER = { name: '顯示更早的內容' };
const READING = '正在讀先前的內容';
const KEPT = { until: '2026-11-21T08:00:00Z' };
const STOPPED = 'research';
const RUNNING = 'work';

const opened = (more = {}): ViewerInput => {
  const log = new DaemonLog();
  log.add('user-1', userBody('the latest words'));
  return { kind: 'opened', opened: { ...log.opened(200, OLDER), ...more } };
};
const unopened = (code: ErrorCode): ViewerInput => ({ kind: 'unopened', code });

const feed = (...inputs: ViewerInput[]) =>
  act(() => {
    for (const input of inputs) feedViewer(TAB, input);
  });

/** The person asks for what came before, which fails with `code`. */
const missEarlier = (code: ErrorCode) => {
  act(() => showEarlier(TAB));
  feed({ kind: 'earlierFailed', cursor: OLDER, code, isOver: true });
};

function Shown({ hasFind = false }: { hasFind?: boolean }) {
  const tab = useTerminalStore((state) => state.tabs[TAB]);
  if (!tab) return null;
  return (
    <>
      <ChatView
        tabId={TAB}
        folder="app"
        stopped={<StoppedBar tab={tab} onReopen={() => {}} onClose={() => {}} />}
      />
      {hasFind && <ChatFindBar tabId={TAB} onClose={() => {}} />}
    </>
  );
}

/** The tab opened to read the conversation, in an account that runs or one that is stopped. */
async function read(account: typeof STOPPED | typeof RUNNING, hasFind = false) {
  const tab: TerminalTab = {
    id: TAB,
    slot: sampleInstance(account).instance.slot,
    kind: 'claude',
    provider: 'codex',
    cwd: '/work',
    chat: true,
    title: 'app',
    resume: SESSION,
    phase: 'exited',
    isPast: true,
    exitCode: null,
    endedByStop: false,
    error: null,
  };
  useTerminalStore.setState({ tabs: { [TAB]: tab } });
  const view = endView({ ...INITIAL_VIEW, pane: 'chat' }, 'bridge_ended');
  putDaemonChat(TAB, createDaemonChat(chatRef(), view));
  feedViewer(TAB, { kind: 'opening' });
  const { user } = renderWithProviders(<Shown hasFind={hasFind} />);
  return { user, chat: within(await screen.findByRole('region', { name: 'Codex 對話' })) };
}

afterEach(() => {
  useTerminalStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a conversation with Codex opened to be read', () => {
  it('says that it is being read, then shows it with nothing to write in', async () => {
    const { chat } = await read(RUNNING);
    expect(chat.getByText(READING)).toBeInTheDocument();
    feed(opened());
    expect(chat.queryByText(READING)).toBeNull();
    expect(chat.getByText('the latest words')).toBeInTheDocument();
    expect(chat.getByRole('region', { name: '這段對話沒有在進行' })).toBeInTheDocument();
    expect(chat.getByRole('button', EARLIER)).toBeInTheDocument();
    expect(chat.queryByRole('textbox')).toBeNull();
    expect(chat.queryByRole('button', { name: /倒回|分出/ })).toBeNull();
  });

  it.each<[ErrorCode, string, string, string, string | null]>([
    [
      'instance_not_running',
      '先前的內容還在沙箱裡',
      '啟動帳號後就看得到。',
      '這段對話沒有在進行',
      '繼續',
    ],
    [
      'codex_conversation_archived',
      '這裡沒有可以看的內容',
      '拿回來之後就看得到。',
      '這段對話已經從列表拿掉',
      '拿回來',
    ],
    [
      'codex_conversation_missing',
      '這裡沒有可以看的內容',
      '這台電腦上沒有留下這段對話的內容。',
      'Codex 那邊已經沒有這段對話的紀錄',
      null,
    ],
  ])('says after %s what there is to do, and where', async (code, title, detail, bar, way) => {
    const { chat } = await read(STOPPED);
    feed(unopened(code));
    expect(chat.getByRole('heading', { name: title })).toBeInTheDocument();
    expect(chat.getByText(detail)).toBeInTheDocument();
    // Those of the closed panel beside the conversation are out of reach.
    const reached = chat.getAllByRole('button').filter((button) => !button.closest('[inert]'));
    // Asking again would change nothing, and there is no terminal to see it in.
    expect(reached.map((button) => button.textContent)).toEqual(way ? ['關閉', way] : ['關閉']);
    expect(chat.getByRole('region', { name: bar })).toBeInTheDocument();
  });

  it.each<[ErrorCode, string, string]>([
    ['guest_unreachable', '正在等這個帳號的沙箱', '先前的內容在沙箱裡，連上後會直接顯示在這裡。'],
    ['not_found', '沒有讀到先前的對話', '這裡顯示不出先前的內容，請再試一次。'],
  ])('can be asked for again after %s', async (code, title, detail) => {
    const { chat } = await read(RUNNING);
    feed(unopened(code));
    expect(chat.getByRole('heading', { name: title })).toBeInTheDocument();
    expect(chat.getByText(detail)).toBeInTheDocument();
    expect(chat.getByRole('button', { name: '再試' })).toBeInTheDocument();
    expect(chat.queryByRole('button', { name: /終端機/ })).toBeNull();
  });
});

describe('what came before the words held', () => {
  it.each<[string, typeof STOPPED | typeof RUNNING, object, ErrorCode, string]>([
    [
      'was not kept on this computer',
      STOPPED,
      { kept: { ...KEPT, isCut: true } },
      'instance_not_running',
      '更早的沒有留在這台電腦上，啟動帳號後能看',
    ],
    ['is in a sandbox that stopped', STOPPED, {}, 'instance_not_running', '啟動帳號後能看更早的'],
    [
      'comes with the conversation brought back',
      RUNNING,
      {},
      'codex_conversation_archived',
      '拿回來後能看更早的',
    ],
    ['is gone', RUNNING, { kept: KEPT }, 'codex_conversation_missing', '更早的沒有留下來'],
  ])('is said to be out of reach when it %s', async (_why, account, more, code, words) => {
    const { chat } = await read(account);
    feed(opened(more));
    missEarlier(code);
    expect(await chat.findByText(words)).toBeInTheDocument();
    expect(chat.queryByRole('button', EARLIER)).toBeNull();
    expect(chat.getByText('the latest words')).toBeInTheDocument();
  });

  it('is said so where it was not looked through either', async () => {
    const { user } = await read(STOPPED, true);
    feed(opened({ kept: { ...KEPT, isCut: true } }));
    missEarlier('instance_not_running');
    await user.type(screen.getByRole('textbox', { name: '在對話中尋找' }), 'needle');
    const words = '更早的沒有留在這台電腦上，啟動帳號後能看';
    await vi.waitFor(() => expect(screen.getAllByText(words)).toHaveLength(2));
  });
});
