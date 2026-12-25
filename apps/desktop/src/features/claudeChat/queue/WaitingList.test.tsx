import { act, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem, QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import { patchChat, showChat } from '../chatTestKit';
import type { PendingImage } from '../composerFiles';
import { trackTakeBack } from './takenBack';
import { WaitingList } from './WaitingList';

const mocks = vi.hoisted(() => ({
  announce: vi.fn(),
  onTakeBack: vi.fn(),
  onDiscard: vi.fn(),
  onSendNow: vi.fn(),
  onEmptied: vi.fn(),
}));

vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));

const TAB = 'tab';

const photo = (id: string): PendingImage => ({
  id,
  ext: 'png',
  preview: `blob:${id}`,
  file: new File(['x'], `${id}.png`, { type: 'image/png' }),
});

const entry = (id: string, text: string, change: Partial<QueuedPrompt> = {}): QueuedPrompt => ({
  id,
  text,
  images: [],
  state: 'waiting',
  ...change,
});

type Card = Extract<ChatItem, { kind: 'request' }>;

const card = (request: Card['request'], change: Partial<Card> = {}): Card => ({
  kind: 'request',
  id: 'card',
  request,
  tool: 'Bash',
  input: {},
  canRemember: false,
  state: 'pending',
  summary: '',
  suggestions: [],
  ...change,
});

const setWaiting = (waiting: readonly QueuedPrompt[]) => act(() => patchChat(TAB, { waiting }));

async function list(waiting: readonly QueuedPrompt[]) {
  setWaiting(waiting);
  const rendered = renderWithProviders(
    <WaitingList
      tabId={TAB}
      onTakeBack={mocks.onTakeBack}
      onDiscard={mocks.onDiscard}
      onSendNow={mocks.onSendNow}
      onEmptied={mocks.onEmptied}
    />,
  );
  const region = await screen.findByRole('region', { name: '等待中的訊息' });
  return { ...rendered, region };
}

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB);
});

describe('WaitingList', () => {
  it('is not there while nothing waits', async () => {
    renderWithProviders(
      <>
        <button type="button">ready</button>
        <WaitingList
          tabId={TAB}
          onTakeBack={mocks.onTakeBack}
          onDiscard={mocks.onDiscard}
          onSendNow={mocks.onSendNow}
          onEmptied={mocks.onEmptied}
        />
      </>,
    );
    await screen.findByRole('button', { name: 'ready' });
    expect(screen.queryByRole('region', { name: '等待中的訊息' })).toBeNull();
  });

  it('says how many wait and when they go, one line each, in order', async () => {
    const long = 'line one\nline two\nline three\nline four';
    const { region } = await list([
      entry('a', long),
      entry('b', '', { images: [photo('p1'), photo('p2')] }),
    ]);
    expect(within(region).getByText('2 則等待中 · 這一輪結束後送出')).toBeInTheDocument();
    const rows = within(region).getAllByRole('listitem');
    expect(rows).toHaveLength(2);
    // One line on screen; the whole text stays at hand.
    const first = rows[0] as HTMLElement;
    expect(
      within(first)
        .getByText(/line one/)
        .closest('[title]'),
    ).toHaveAttribute('title', long);
    expect(within(rows[1] as HTMLElement).getByText('2 張相片')).toBeInTheDocument();
  });

  it.each(['permission', 'question', 'plan', 'session'] as const)(
    'says a waiting %s card is to be answered first, until it is',
    async (request) => {
      act(() => patchChat(TAB, { items: [card(request)] }));
      const { region } = await list([entry('a', 'first'), entry('b', 'second')]);
      const asking = '2 則等待中 · 回答上面的問題後送出';
      expect(within(region).getByText(asking)).toBeInTheDocument();
      // Answered here, or settled: the turn goes on, and its end sends the list.
      act(() => patchChat(TAB, { items: [card(request, { isAnswering: true })] }));
      expect(within(region).queryByText(asking)).toBeNull();
      act(() => patchChat(TAB, { items: [card(request, { state: 'allowed' })] }));
      expect(within(region).getByText('2 則等待中 · 這一輪結束後送出')).toBeInTheDocument();
    },
  );

  it.each([
    ['Is this a project you created or one you trust?', '2 則等待中 · 在終端機裡選好後送出'],
    ['', '2 則等待中 · Claude Code 開始後送出'],
  ])(
    'says that they go once the terminal is done asking, and offers nothing sooner: %j',
    async (title, words) => {
      act(() => patchChat(TAB, { startPrompt: { title } }));
      const { region } = await list([entry('a', 'first'), entry('b', 'second')]);
      expect(within(region).getByText(words)).toBeInTheDocument();
      expect(within(region).queryByRole('button', { name: '立即送出' })).toBeNull();
      expect(within(region).getAllByRole('button', { name: '收回' })).toHaveLength(2);
      act(() => patchChat(TAB, { startPrompt: null }));
      expect(within(region).getByText('2 則等待中 · 這一輪結束後送出')).toBeInTheDocument();
      expect(within(region).getByRole('button', { name: '立即送出' })).toBeInTheDocument();
    },
  );

  it('goes when the turn ends, whatever was asked in passing', async () => {
    act(() => patchChat(TAB, { items: [card('question', { isInPassing: true })] }));
    const { region } = await list([entry('a', 'first')]);
    expect(within(region).getByText('1 則等待中 · 這一輪結束後送出')).toBeInTheDocument();
  });

  it('counts a message’s files instead of showing their paths', async () => {
    const path = `/home/leah/.cache/cm/attachments/${'a'.repeat(32)}/report.pdf`;
    const { region } = await list([entry('a', `read it\n- ${path}`)]);
    const row = within(region).getByRole('listitem');
    expect(within(row).getByText('1 個檔案')).toBeInTheDocument();
    expect(within(row).getByText('read it').closest('[title]')).toHaveAttribute(
      'title',
      'read it\nreport.pdf',
    );
    expect(row).not.toHaveTextContent('/home/leah');
  });

  it('takes one entry back, or deletes it, by its own named buttons', async () => {
    const { user, region } = await list([entry('a', 'first'), entry('b', 'second')]);
    const takeBack = within(region).getAllByRole('button', { name: '收回' });
    expect(takeBack).toHaveLength(2);
    expect(takeBack[1]).toHaveAttribute('aria-label', '收回');
    await user.click(takeBack[1] as HTMLElement);
    expect(mocks.onTakeBack).toHaveBeenCalledWith('b');
    const remove = within(region).getAllByRole('button', { name: '刪除' });
    expect(remove).toHaveLength(2);
    await user.click(remove[0] as HTMLElement);
    expect(mocks.onDiscard).toHaveBeenCalledWith('a');
  });

  it('sends now from its head', async () => {
    const { user, region } = await list([entry('a', 'first')]);
    await user.click(within(region).getByRole('button', { name: '立即送出' }));
    expect(mocks.onSendNow).toHaveBeenCalledTimes(1);
  });

  it('marks a message that was not sent with words and a mark, and offers to send it again', async () => {
    const { user, region } = await list([
      entry('a', 'look at this', { images: [photo('p1')], state: 'failed' }),
      entry('b', 'and this'),
    ]);
    expect(within(region).queryByText(/則等待中/)).toBeNull();
    const failed = within(region).getAllByText('沒有送出');
    // The head line, and the entry itself: never colour alone.
    expect(failed).toHaveLength(2);
    const row = within(region).getAllByRole('listitem')[0] as HTMLElement;
    expect(row).toHaveAttribute('data-state', 'failed');
    expect(row.querySelector('svg')).not.toBeNull();
    await user.click(within(region).getByRole('button', { name: '再送一次' }));
    expect(mocks.onSendNow).toHaveBeenCalledTimes(1);
  });

  it('says so too with a command before it, which goes by itself', async () => {
    const { region } = await list([
      entry('c', '/context'),
      entry('a', 'look at this', { state: 'failed' }),
    ]);
    expect(within(region).queryByText(/則等待中/)).toBeNull();
    expect(within(region).getByRole('button', { name: '再送一次' })).toBeInTheDocument();
    const rows = within(region).getAllByRole('listitem');
    expect(rows.map((row) => row.dataset.state)).toEqual(['waiting', 'failed']);
  });

  it('announces messages that went, and not those taken back', async () => {
    await list([entry('a', 'first'), entry('b', 'second'), entry('c', 'third')]);
    act(() => {
      trackTakeBack(TAB, () => {
        const waiting = useChatStore.getState().chats[TAB]?.waiting ?? [];
        patchChat(TAB, { waiting: waiting.filter((item) => item.id !== 'c') });
      });
    });
    expect(mocks.announce).not.toHaveBeenCalled();
    setWaiting([]);
    expect(mocks.announce).toHaveBeenCalledWith('等待中的訊息已送出');
    expect(mocks.announce).toHaveBeenCalledTimes(1);
  });

  it('tells how many entries a take back moved', async () => {
    await list([entry('a', 'first'), entry('b', 'second')]);
    let moved = 0;
    act(() => {
      ({ moved } = trackTakeBack(TAB, () => patchChat(TAB, { waiting: [] })));
    });
    expect(moved).toBe(2);
  });

  it('gives the keyboard back to the box when the list it was in goes', async () => {
    const { user, region } = await list([entry('a', 'first'), entry('b', 'second')]);
    const sendNow = within(region).getByRole('button', { name: '立即送出' });
    await user.click(within(region).getAllByRole('button', { name: '收回' })[0] as HTMLElement);
    // The entry whose button had the keyboard went: the head takes it.
    setWaiting([entry('b', 'second')]);
    expect(sendNow).toHaveFocus();
    expect(mocks.onEmptied).not.toHaveBeenCalled();
    setWaiting([]);
    expect(screen.queryByRole('region', { name: '等待中的訊息' })).toBeNull();
    expect(mocks.onEmptied).toHaveBeenCalledTimes(1);
  });

  it('gives it back too when the button that had it goes, as nothing can be sent yet', async () => {
    const { user, region } = await list([entry('a', 'first')]);
    await user.click(within(region).getByRole('button', { name: '立即送出' }));
    expect(mocks.onEmptied).not.toHaveBeenCalled();
    act(() => patchChat(TAB, { startPrompt: { title: '' } }));
    expect(mocks.onEmptied).toHaveBeenCalledTimes(1);
  });

  it('leaves the keyboard alone when it was elsewhere', async () => {
    await list([entry('a', 'first')]);
    act(() => patchChat(TAB, { startPrompt: { title: '' } }));
    setWaiting([]);
    expect(mocks.onEmptied).not.toHaveBeenCalled();
  });
});
