import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { i18n } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { leaveHandover, peekHandover } from './branch/handover';
import { ChatView } from './ChatView';
import { type ChatPhase, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { showChat } from './chatTestKit';
import { savedImage } from './history/useSavedImages';
import { StoppedBar } from './stopped/StoppedBar';
import type { BackgroundTask } from './tasks/taskModel';
import { updateTasksPanel, useTasksPanelStore } from './tasks/tasksPanelStore';

/** What the view asks of the message box, in place of the box itself. */
const box = vi.hoisted(() => ({
  fill: vi.fn(),
  attach: vi.fn(),
  attachFiles: vi.fn(),
  read: vi.fn(() => ({ text: '', images: [], files: [] })),
  focus: vi.fn(),
  sendDraft: vi.fn(async () => {}),
}));

vi.mock('./Composer', async () => {
  const { useImperativeHandle } = await import('react');
  return {
    Composer: ({ ref }: { ref?: React.Ref<typeof box> }) => {
      useImperativeHandle(ref, () => box);
      return <textarea aria-label="訊息" />;
    },
  };
});

vi.mock('./history/useSavedImages', async (original) => ({
  ...(await original<typeof import('./history/useSavedImages')>()),
  savedImage: vi.fn(async () => null),
}));

const TAB = 'tab';
const OPEN: TerminalTab = {
  id: TAB,
  slot: 1,
  kind: 'claude',
  cwd: '/work',
  chat: true,
  title: 'app',
  phase: 'ready',
  exitCode: null,
  endedByStop: false,
  error: null,
};
const image = new Blob(['png'], { type: 'image/png' });
const file = { id: 'f-1', name: 'notes.pdf', file: new Blob(['pdf']) };

async function view(phase: ChatPhase = 'active') {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase, pane: 'chat' } } });
  const rendered = renderWithProviders(<ChatView tabId={TAB} folder="app" />);
  await screen.findByRole('region', { name: 'Claude 對話' });
  return rendered;
}

beforeEach(() => {
  for (const call of Object.values(box)) call.mockClear();
  vi.mocked(savedImage).mockReset();
});
afterEach(() => {
  useChatStore.setState({ chats: {} });
  useTasksPanelStore.setState({ tabs: {} });
  useTerminalStore.setState({ tabs: {} });
  toastQueue.clear();
});

const toasts = () => toastQueue.visibleToasts.map(({ content }) => content);

describe('what a tab was opened with', () => {
  it('is sent by the message box when it came from a tab that started this one in a worktree', async () => {
    leaveHandover(TAB, {
      text: '修正登入逾時',
      saved: null,
      waiting: [image],
      files: [file],
      send: true,
    });
    await view();
    await waitFor(() => expect(box.sendDraft).toHaveBeenCalledTimes(1));
    expect(box.sendDraft).toHaveBeenCalledWith({
      text: '修正登入逾時',
      images: [image],
      files: [file],
    });
    // The box shows it and sends it itself: nothing is filled in beside that.
    expect(box.fill).not.toHaveBeenCalled();
    expect(box.attach).not.toHaveBeenCalled();
    expect(box.attachFiles).not.toHaveBeenCalled();
    expect(peekHandover(TAB)).toBeNull();
  });

  it('is only put in the box otherwise, for the person to send', async () => {
    leaveHandover(TAB, { text: '再試一次', saved: null, waiting: [image], files: [file] });
    await view();
    await waitFor(() => expect(box.attach).toHaveBeenCalledWith([image]));
    expect(box.attachFiles).toHaveBeenCalledExactlyOnceWith([file]);
    expect(box.fill).toHaveBeenCalledExactlyOnceWith('再試一次');
    expect(box.sendDraft).not.toHaveBeenCalled();
  });

  it('has the saved pictures of its message, each in its place, before what was waiting', async () => {
    const pictures = ['one', 'two'].map((name) => new Blob([name], { type: 'image/png' }));
    vi.mocked(savedImage).mockImplementation(
      async (_tab, _saved, index) => pictures[index] ?? null,
    );
    useTerminalStore.setState({ tabs: { [TAB]: OPEN } });
    const saved = { session: 'before', ref: 'turn-1', count: 2 };
    leaveHandover(TAB, { text: '看這兩張', saved, waiting: [image], files: [] });
    await view();
    await waitFor(() => expect(box.attach).toHaveBeenCalledWith([...pictures, image]));
    expect(vi.mocked(savedImage).mock.calls).toEqual([
      [TAB, saved, 0],
      [TAB, saved, 1],
    ]);
    expect(toasts()).toEqual([]);
  });

  it('says how many of them could not be had', async () => {
    const last = new Blob(['last'], { type: 'image/png' });
    vi.mocked(savedImage).mockImplementation(async (_tab, _saved, index) =>
      index === 2 ? last : null,
    );
    useTerminalStore.setState({ tabs: { [TAB]: OPEN } });
    const saved = { session: 'before', ref: 'turn-1', count: 3 };
    leaveHandover(TAB, { text: '看這三張', saved, waiting: [], files: [] });
    await view();
    await waitFor(() => expect(box.attach).toHaveBeenCalledWith([last]));
    expect(toasts()).toEqual([
      expect.objectContaining({ title: i18n.t('chat.queue.imagesLost', { count: 2 }) }),
    ]);
  });

  it('says nothing of them once it is closed', async () => {
    let answer: (picture: Blob | null) => void = () => {};
    vi.mocked(savedImage).mockImplementation(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    useTerminalStore.setState({ tabs: { [TAB]: OPEN } });
    const saved = { session: 'before', ref: 'turn-1', count: 1 };
    leaveHandover(TAB, { text: '看這張', saved, waiting: [], files: [] });
    await view();
    await waitFor(() => expect(savedImage).toHaveBeenCalled());
    useTerminalStore.setState({ tabs: {} });
    answer(null);
    await new Promise((resolve) => setTimeout(resolve));
    expect(toasts()).toEqual([]);
    expect(box.attach).not.toHaveBeenCalled();
  });

  it('waits for the tab’s chat to be up, and is handed over once', async () => {
    leaveHandover(TAB, { text: '修正登入逾時', saved: null, waiting: [], files: [], send: true });
    const { unmount } = await view('waiting');
    expect(box.sendDraft).not.toHaveBeenCalled();
    expect(peekHandover(TAB)).not.toBeNull();
    unmount();

    await view('active');
    await waitFor(() => expect(box.sendDraft).toHaveBeenCalledTimes(1));
    unmount();
    await view('active');
    expect(box.sendDraft).toHaveBeenCalledTimes(1);
  });
});

describe('the tasks panel of a conversation another window took over', () => {
  const TAKEN_OVER: TerminalTab = { ...OPEN, phase: 'exited', held: { kind: 'takenOver' } };
  /** Goes on in the other window, which this one still hears of. */
  const TESTS: BackgroundTask = {
    id: 'call-1',
    kind: 'shell',
    title: 'npm test',
    detail: '',
    command: 'npm test',
    state: 'running',
    isBackground: true,
    startedAt: 1000,
    endedAt: null,
    cliId: 'bash_7',
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
  };
  const STOP = { name: '停止「npm test」' };

  async function panel(isTakenOver: boolean) {
    showChat(TAB, {
      items: [{ kind: 'user', id: 'user-1', text: 'run the tests', images: [] }],
      tasks: [TESTS],
    });
    updateTasksPanel(TAB, (state) => ({ ...state, isOpen: true }));
    const bar = <StoppedBar tab={TAKEN_OVER} onReopen={() => {}} onClose={() => {}} />;
    const rendered = renderWithProviders(
      <ChatView tabId={TAB} folder="app" stopped={isTakenOver ? bar : null} />,
    );
    const tasks = within(await screen.findByRole('complementary', { name: '背景任務' }));
    return { ...rendered, tasks };
  }

  it('tells what runs without a way to stop it, which would reach the other window', async () => {
    const over = await panel(true);
    expect(over.tasks.getByRole('button', { name: /^進行中npm test/ })).toBeInTheDocument();
    expect(over.tasks.queryByRole('button', STOP)).toBeNull();
    over.unmount();

    const live = await panel(false);
    expect(live.tasks.getByRole('button', STOP)).toBeInTheDocument();
  });
});
