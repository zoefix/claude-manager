import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { type ChatItem, type ChatState, INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { rewind } from '../rewind/rewindActions';
import type { BackgroundTask } from '../tasks/taskModel';
import { branch } from './branchActions';
import { type ActionTarget, BranchContext, MessageActions } from './MessageActions';

vi.mock('./branchActions', async (original) => ({
  ...(await original<typeof import('./branchActions')>()),
  branch: vi.fn(async () => 'done'),
}));
vi.mock('../rewind/rewindActions', async (original) => ({
  ...(await original<typeof import('../rewind/rewindActions')>()),
  rewind: vi.fn(async () => 'done'),
}));

const TAB = 'tab';
const REF = '33333333-2222-4333-8444-555555555555';
const DRAFT = { text: 'also this', images: [], files: [] };
const LIVE = { readDraft: () => DRAFT };

/** `null`: the first prompt is not in the session file yet. */
const items = (ref: string | null): ChatItem[] => [
  { kind: 'user', id: 'p1', text: 'fix the login', images: [], ref: ref ?? undefined },
  { kind: 'assistant', id: 'a1', text: 'Done.' },
  { kind: 'user', id: 'p2', text: 'now the tests', images: [], ref: 'r2' },
  { kind: 'assistant', id: 'a2', text: 'Done too.' },
];

function seed(over: Partial<ChatState> = {}, ref: string | null = REF) {
  useChatStore.setState({
    chats: {
      [TAB]: {
        ...INITIAL_CHAT,
        phase: 'active',
        pane: 'chat',
        cli: '2.1.325',
        sessionId: '11111111-2222-4333-8444-555555555555',
        items: items(ref),
        ...over,
      },
    },
  });
}

function actions(target: ActionTarget, isLive = true) {
  const row = <MessageActions tabId={TAB} text="fix it" target={target} onCopy={() => {}} />;
  return renderWithProviders(
    isLive ? <BranchContext.Provider value={LIVE}>{row}</BranchContext.Provider> : row,
  );
}

const prompt = (ref: string | null = REF, isLive = true) =>
  actions({ kind: 'prompt', id: 'p1', ref: ref ?? undefined }, isLive);

const names = () =>
  screen.getAllByRole('button').map((button) => button.getAttribute('aria-label'));

async function openRewind(user: ReturnType<typeof prompt>['user']) {
  await user.click(await screen.findByRole('button', { name: '倒回到這裡' }));
  return screen.findByRole('menu', { name: '倒回到這裡' });
}

beforeEach(() => {
  vi.mocked(branch).mockClear();
  vi.mocked(rewind).mockClear();
});
afterEach(() => toastQueue.clear());

describe('under a prompt', () => {
  it('offers copy, edit and resend, and fork, in that order', async () => {
    seed();
    prompt();
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '編輯後重送', '從這裡分出新對話']);
  });

  it('no longer offers the rewind menu, which stays on the line under each turn', async () => {
    seed();
    prompt();
    await screen.findByRole('button', { name: '複製' });
    expect(screen.queryByRole('button', { name: '倒回到這裡' })).toBeNull();
  });

  it('only copies a conversation being read from the history', async () => {
    seed();
    prompt(REF, false);
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製']);
  });

  it('only copies while a turn runs or a prompt waits for its turn', async () => {
    for (const over of [{ isRunning: true }, { awaitingTurn: true }]) {
      seed(over);
      const { unmount } = prompt();
      await screen.findByRole('button', { name: '複製' });
      expect(names()).toEqual(['複製']);
      unmount();
    }
  });

  it('only copies where this CLI’s conversation cannot be copied', async () => {
    for (const over of [{ cli: '2.1.317' }, { sessionId: null }]) {
      seed(over);
      const { unmount } = prompt();
      await screen.findByRole('button', { name: '複製' });
      expect(names()).toEqual(['複製']);
      unmount();
    }
  });

  it('on the daemon’s engine, offers going back once the daemon named the CLI, as before', async () => {
    const daemonTab = (cli: string | null) => {
      seed({ cli });
      useChatStore.setState({ viewers: { [TAB]: {} as never } });
    };
    daemonTab(null);
    const { unmount } = prompt();
    const waiting = await screen.findAllByRole('button', { name: '編輯後重送' });
    expect(waiting.every((button) => button.hasAttribute('disabled'))).toBe(true);
    unmount();
    daemonTab('2.1.330');
    const { user } = prompt();
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '編輯後重送', '從這裡分出新對話']);
    await user.click(screen.getByRole('button', { name: '編輯後重送' }));
    expect(rewind).toHaveBeenCalledExactlyOnceWith(
      TAB,
      { promptId: 'p1', ref: REF, text: 'fix the login' },
      'conversation',
      DRAFT,
      'edit',
    );
    useChatStore.setState({ viewers: {} });
  });

  it('keeps edit and resend disabled until the prompt is in the session file', async () => {
    seed({}, null);
    prompt(null);
    const edit = await screen.findByRole('button', { name: '編輯後重送' });
    expect(edit).toBeDisabled();
    expect(names()).toEqual(['複製', '編輯後重送']);
  });

  it('says before the click that the original conversation stays in the list', async () => {
    seed();
    const { user } = prompt();
    await screen.findByRole('button', { name: '編輯後重送' });
    await user.tab();
    await user.tab();
    expect(screen.getByRole('button', { name: '編輯後重送' })).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(
      '檔案不會還原，原本的對話會留在列表上。',
    );
  });

  it('goes back to just before the prompt with the box’s draft, without asking', async () => {
    seed();
    const { user } = prompt();
    await user.click(await screen.findByRole('button', { name: '編輯後重送' }));
    expect(rewind).toHaveBeenCalledExactlyOnceWith(
      TAB,
      { promptId: 'p1', ref: REF, text: 'fix the login' },
      'conversation',
      DRAFT,
      'edit',
    );
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('asks first when background tasks would stop, and does nothing on cancel', async () => {
    seed({ tasks: [{ id: 't', state: 'running' } as BackgroundTask] });
    const { user } = prompt();
    await user.click(await screen.findByRole('button', { name: '編輯後重送' }));
    const dialog = await screen.findByRole('alertdialog', { name: '倒回到這則訊息？' });
    expect(dialog).toHaveTextContent('1 個背景任務會停止');
    expect(screen.getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(rewind).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '編輯後重送' }));
    await user.click(await screen.findByRole('button', { name: '倒回' }));
    expect(rewind).toHaveBeenCalledWith(
      TAB,
      expect.objectContaining({ promptId: 'p1' }),
      'conversation',
      DRAFT,
      'edit',
    );
  });

  it('says so when the conversation could not go back', async () => {
    vi.mocked(rewind).mockResolvedValueOnce('failed');
    seed();
    const { user } = prompt();
    await user.click(await screen.findByRole('button', { name: '編輯後重送' }));
    expect(await screen.findByText('沒辦法從這則訊息分出對話')).toBeInTheDocument();
  });

  it('still forks as before', async () => {
    seed();
    const { user } = prompt();
    await user.click(await screen.findByRole('button', { name: '從這裡分出新對話' }));
    expect(branch).toHaveBeenCalledWith(TAB, { at: REF, mode: 'before' }, 'fork', 'prompt', null);
  });
});

describe('under a turn', () => {
  it('rewinds a reply to before the next prompt, and the last turn not at all', async () => {
    seed();
    const { user, unmount } = actions({ kind: 'reply', itemId: 'a1' });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '倒回到這裡', '從這裡分出新對話']);
    const menu = await openRewind(user);
    await user.click(within(menu).getByRole('menuitem', { name: /^只有對話/ }));
    expect(rewind).toHaveBeenCalledWith(
      TAB,
      { promptId: 'p2', ref: 'r2', text: 'now the tests' },
      'conversation',
      DRAFT,
    );
    unmount();

    actions({ kind: 'reply', itemId: 'a2' });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '從這裡分出新對話']);
  });

  it('keeps rewinding files where the conversation cannot be copied', async () => {
    seed({ cli: '2.1.317' });
    const { user } = actions({ kind: 'reply', itemId: 'a1' });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '倒回到這裡']);
    const menu = await openRewind(user);
    const [both, conversation, files] = within(menu).getAllByRole('menuitem');
    expect(both).toHaveAttribute('aria-disabled', 'true');
    expect(conversation).toHaveAttribute('aria-disabled', 'true');
    expect(files).not.toHaveAttribute('aria-disabled');
  });

  it('offers no edit and resend: that belongs to a prompt', async () => {
    seed();
    actions({ kind: 'reply', itemId: 'a1' });
    await screen.findByRole('button', { name: '複製' });
    expect(screen.queryByRole('button', { name: '編輯後重送' })).toBeNull();
  });
});

describe('with an agent that copies conversations itself', () => {
  let tab = '';

  function seedCodex(over: Partial<ChatState> = {}) {
    const store = useTerminalStore.getState();
    tab = store.openTab(1, 'claude', '/work', { chat: true, provider: 'codex' });
    seed({ cli: null, ...over });
    const { chats } = useChatStore.getState();
    // Its version is never said, on the daemon's engine either.
    useChatStore.setState({
      chats: { [tab]: chats[TAB] as ChatState },
      viewers: { [tab]: {} as never },
    });
  }

  const shown = (target: ActionTarget) =>
    renderWithProviders(
      <BranchContext.Provider value={LIVE}>
        <MessageActions tabId={tab} text="fix it" target={target} onCopy={() => {}} />
      </BranchContext.Provider>,
    );

  afterEach(() => {
    useTerminalStore.getState().closeAll();
    useChatStore.setState({ chats: {}, viewers: {} });
  });

  it('offers going back and forking without knowing its version', async () => {
    seedCodex();
    const { unmount } = shown({ kind: 'prompt', id: 'p1', ref: REF });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '編輯後重送', '從這裡分出新對話']);
    expect(screen.getByRole('button', { name: '編輯後重送' })).toBeEnabled();
    unmount();
    shown({ kind: 'reply', itemId: 'a1' });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '倒回到這裡', '從這裡分出新對話']);
  });

  it('only copies a message put into a turn that ran, and what was said before it in there', async () => {
    const [first, reply, ...later] = items(REF) as [ChatItem, ChatItem, ...ChatItem[]];
    seedCodex({
      items: [
        first,
        reply,
        { kind: 'user', id: 'put', text: 'the other page too', images: [] },
        { kind: 'assistant', id: 'a1b', text: 'That one as well.' },
        ...later,
      ],
    });
    const under = async (target: ActionTarget) => {
      const { unmount } = shown(target);
      await screen.findByRole('button', { name: '複製' });
      const found = names();
      unmount();
      return found;
    };
    expect(await under({ kind: 'prompt', id: 'put', ref: undefined })).toEqual(['複製']);
    expect(await under({ kind: 'reply', itemId: 'a1' })).toEqual(['複製']);
    // The turn’s own ends are places to go back to, as ever.
    expect(await under({ kind: 'prompt', id: 'p1', ref: REF })).toEqual([
      '複製',
      '編輯後重送',
      '從這裡分出新對話',
    ]);
    expect(await under({ kind: 'reply', itemId: 'a1b' })).toEqual([
      '複製',
      '倒回到這裡',
      '從這裡分出新對話',
    ]);
  });

  it('still forks before a message while a turn runs, but does not go back', async () => {
    seedCodex({ isRunning: true });
    const { user, unmount } = shown({ kind: 'prompt', id: 'p2', ref: 'r2' });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '從這裡分出新對話']);
    await user.click(screen.getByRole('button', { name: '從這裡分出新對話' }));
    expect(branch).toHaveBeenLastCalledWith(
      tab,
      { at: 'r2', mode: 'before' },
      'fork',
      'prompt',
      null,
    );
    unmount();
    const reply = shown({ kind: 'reply', itemId: 'a1' });
    await screen.findByRole('button', { name: '複製' });
    expect(names()).toEqual(['複製', '從這裡分出新對話']);
    await reply.user.click(screen.getByRole('button', { name: '從這裡分出新對話' }));
    expect(branch).toHaveBeenLastCalledWith(
      tab,
      { at: 'r2', mode: 'before' },
      'fork',
      'reply',
      null,
    );
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('asks before a fork of everything takes the turn that runs along', async () => {
    seedCodex({ isRunning: true });
    const { user } = shown({ kind: 'reply', itemId: 'a2' });
    await user.click(await screen.findByRole('button', { name: '從這裡分出新對話' }));
    const dialog = await screen.findByRole('alertdialog', { name: '把正在進行的這一輪也帶過去？' });
    expect(dialog).toHaveTextContent('新對話會帶上這一輪到目前為止的內容，然後停在那裡');
    expect(screen.getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(branch).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '從這裡分出新對話' }));
    await user.click(await screen.findByRole('button', { name: '分出新對話' }));
    expect(branch).toHaveBeenCalledExactlyOnceWith(
      tab,
      { at: null, mode: 'all' },
      'fork',
      'reply',
      null,
    );
  });

  it('forks everything at once while nothing runs', async () => {
    seedCodex();
    const { user } = shown({ kind: 'reply', itemId: 'a2' });
    await user.click(await screen.findByRole('button', { name: '從這裡分出新對話' }));
    expect(branch).toHaveBeenCalledExactlyOnceWith(
      tab,
      { at: null, mode: 'all' },
      'fork',
      'reply',
      null,
    );
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('says what would stop, and of no program that it starts again', async () => {
    seedCodex({ tasks: [{ id: 't', state: 'running' } as BackgroundTask] });
    const { user } = shown({ kind: 'prompt', id: 'p1', ref: REF });
    await user.click(await screen.findByRole('button', { name: '編輯後重送' }));
    const dialog = await screen.findByRole('alertdialog', { name: '倒回到這則訊息？' });
    expect(dialog).toHaveTextContent('進行中的 1 個背景任務會停止。原本的對話會留在列表上。');
    expect(dialog).not.toHaveTextContent('Claude');
  });
});
