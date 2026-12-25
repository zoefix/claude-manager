import { act, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { CLEAR } from './model/pile';
import stackCss from './stack/NoticeStack.module.css?raw';
import { approval, chat, finished, noticeOf, question, single } from './testing/notices';
import {
  button,
  field,
  hasButton,
  onCards,
  open,
  pass,
  press,
  settle,
  show,
  type,
} from './testing/page';

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.documentElement.removeAttribute('data-theme');
});

describe('several cards', () => {
  it('show one in full, and any other in one line until it is pressed', async () => {
    await open([approval('a'), approval('b')]);
    expect(screen.getAllByRole('button', { name: '允許' })).toHaveLength(1);
    const line = button('Work：brief of b');
    expect(line).toHaveAttribute('aria-expanded', 'false');
    type('拒絕的理由', 'half a word');
    await settle();
    await press('Work：brief of b');
    await settle();
    expect(button(/Work：brief of a/)).toHaveAttribute('aria-expanded', 'false');
    expect(field('拒絕的理由')).toHaveValue('');
    await press(/Work：brief of a/);
    await settle();
    expect(field('拒絕的理由')).toHaveValue('half a word');
  });

  it('are three at most, the rest a press away', async () => {
    const { shell } = await open(['a', 'b', 'c', 'd', 'e'].map((id) => approval(id)));
    expect(screen.getAllByRole('article')).toHaveLength(3);
    await press('還有 2 則');
    await settle();
    expect(screen.getAllByRole('article')).toHaveLength(5);
    expect(shell.boxes.at(-1)).toHaveLength(2);
    await press('收起');
    await settle();
    expect(screen.getAllByRole('article')).toHaveLength(3);
    // Left alone, the list folds by itself.
    await press('還有 2 則');
    await pass(10_000);
    expect(screen.getAllByRole('article')).toHaveLength(3);
  });

  it('are scrolled clear of where the list fades when one up there is opened', async () => {
    const { shell } = await open(Array.from({ length: 16 }, (_, index) => approval(`n${index}`)));
    await press('還有 13 則');
    act(() => shell.say({ kind: 'pointer', isInside: true }));
    await settle();
    const list = { top: 0, bottom: 730 };
    let card = { top: 0, bottom: 0 };
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: HTMLElement,
    ) {
      return (this.hasAttribute('data-listing') ? list : card) as DOMRect;
    });
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {});
    const scrollsFor = async (id: string, top: number) => {
      card = { top, bottom: top + 130 };
      scroll.mockClear();
      await press(`Work：brief of ${id}`);
      await settle();
      return scroll.mock.calls.length;
    };
    // Within the list, but who asks can't be read there.
    expect(await scrollsFor('n12', 20)).toBe(1);
    expect(await scrollsFor('n11', CLEAR)).toBe(0);
    expect(await scrollsFor('n2', list.bottom - 130)).toBe(1);
    // And it stops where it can.
    const { style } = screen.getByRole('region', { name: '通知' });
    expect(style.getPropertyValue('--clear')).toBe(`${CLEAR}px`);
    expect(stackCss).toMatch(/\[data-scrolls\] \{[^}]*scroll-padding-block: var\(--clear\)/);
  });

  it('are all put away at once, but for one with words in it', async () => {
    const { shell } = await open([approval('a'), approval('b'), finished('f'), approval('c')]);
    type('拒絕的理由', 'wait');
    await settle();
    await press('還有 1 則');
    await settle();
    await press('全部收掉');
    await settle();
    expect(screen.getAllByRole('article')).toHaveLength(1);
    expect(field('拒絕的理由')).toHaveValue('wait');
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([
      { ids: ['b', 'c'] },
      { ids: ['f'], isSeen: true },
    ]);
  });
});

describe('what only tells', () => {
  it('leaves after eight seconds, but not under the pointer', async () => {
    const { shell } = show([finished('f')]);
    await pass(7000);
    act(() => shell.say({ kind: 'pointer', isInside: true }));
    await pass(60_000);
    expect(screen.getByRole('article')).toBeInTheDocument();
    act(() => shell.say({ kind: 'pointer', isInside: false }));
    await pass(2900);
    expect(screen.getByRole('article')).toBeInTheDocument();
    await pass(1000);
    expect(screen.queryByRole('article')).toBeNull();
    // Nobody looked at it, so it still counts.
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([{ ids: ['f'] }]);
  });

  it('is all one button that leads there', async () => {
    const opens = { kind: 'account', instance: 'x' } as const;
    const body = { kind: 'quotaRestored', window: 'five_hour' } as const;
    const { shell } = await open([
      noticeOf('q', body, { group: 'computer', answer: undefined, staysSecs: 8, opens }),
    ]);
    await press('在 App 裡打開「Fix login」');
    expect(shell.opened).toEqual([opens]);
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([{ ids: ['q'], isSeen: true }]);
  });

  it('stays while messages wait that a limit kept, and leads to their conversation', async () => {
    const opens = { kind: 'chat', chat } as const;
    const body = { kind: 'quotaRestored', window: 'five_hour', waiting: 2 } as const;
    const { shell } = await open([
      noticeOf('q', body, { group: 'computer', answer: undefined, opens }),
      finished('f'),
    ]);
    await pass(60_000);
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([{ ids: ['f'] }]);
    expect(screen.getAllByRole('article')).toHaveLength(1);
    expect(onCards().getByText('有 2 則訊息先留著，還沒送出')).toBeInTheDocument();
    await press('在 App 裡打開「Fix login」');
    expect(shell.opened).toEqual([opens]);
    expect(shell.callsOf('deskNotice.dismiss').at(-1)).toEqual({ ids: ['q'], isSeen: true });
  });

  it('shows which sign-in is meant in a part of its own, which nothing cuts', async () => {
    const name = 'A name that is long (Claude Desktop)';
    const nearly = { kind: 'quotaNearlyFull', window: 'seven_day', percent: 95 } as const;
    const body = { ...nearly, name, holds: true };
    await open([noticeOf('q', body, { group: 'computer', answer: undefined }), finished('f')]);
    expect(hasButton('Work：brief of f')).toBe(true);
    expect(onCards().getByText('(Claude Desktop)')).toBeInTheDocument();
    await press('Work：brief of f');
    const folded = button(`${name}：brief of q`);
    expect(within(folded).getByText('(Claude Desktop)')).toBeInTheDocument();
  });

  it('shows when a used-up limit is back in a part of its own, which nothing cuts', async () => {
    const until = new Date(Date.now() + 90 * 60_000).toISOString();
    const body = { kind: 'quotaReached', provider: 'codex', window: 'five_hour', until } as const;
    await open([noticeOf('q', body, { group: 'computer', answer: undefined }), finished('f')]);
    expect(onCards().getByText('Codex 的 5 小時額度用完了')).toBeInTheDocument();
    await press('Work：brief of f');
    const folded = button(/^Work：Codex 5 小時額度已滿，.*\d:\d\d 恢復$/);
    expect(within(folded).getByText('Codex 5 小時額度已滿，')).toBeInTheDocument();
    expect(within(folded).getByText(/^[^，]*\d:\d\d 恢復$/)).toBeInTheDocument();
  });

  it('can be written back to', async () => {
    const { shell } = await open([finished('f')]);
    type('回覆', 'and the list page');
    fireEvent.keyDown(field('回覆'), { key: 'Enter' });
    await pass(0);
    expect(shell.callsOf('chat.command')).toMatchObject([
      { chat, action: { kind: 'send', text: 'and the list page' } },
    ]);
    expect(onCards().getByText('已送出')).toBeInTheDocument();
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([{ ids: ['f'], isSeen: true }]);
  });

  it('brings the card back when the daemon did not hear of it', async () => {
    const { shell } = await open([finished('f')]);
    shell.answer('deskNotice.dismiss', () => {
      throw new DaemonError(apiError('disconnected', 'gone'));
    });
    await press('關閉');
    await settle();
    expect(screen.getByRole('article')).toBeInTheDocument();
  });
});

describe('signing out', () => {
  const WHY = '拒絕的理由';

  it('takes every card along: words half written, and what was about to go out', async () => {
    const { shell } = await open([approval('a'), question('q', single)]);
    type(WHY, 'half a word');
    await press('Work：brief of q');
    await settle();
    await press(/SQLite/);
    expect(onCards().getByText('3 秒後送出')).toBeInTheDocument();
    act(() => shell.signOut());
    await pass(60_000);
    expect(screen.queryByRole('article')).toBeNull();
    expect(shell.boxes.at(-1)).toEqual([]);
    expect(shell.calls).toEqual([]);

    // What still waits comes back with whoever signs in, and nothing on it.
    act(() => shell.give([approval('a')]));
    await settle();
    expect(field(WHY)).toHaveValue('');
  });

  it('takes the words along that were left as the notices went quiet', async () => {
    const { shell } = await open([approval('a')]);
    type(WHY, 'half a word');
    act(() => shell.give([], [{ id: 'a', why: 'putAway' }]));
    await settle();
    expect(field('沒送出的字')).toHaveValue('half a word');
    act(() => shell.signOut());
    await settle();
    expect(screen.queryByRole('article')).toBeNull();
  });
});

describe('the window', () => {
  it('is read out once for each notice', async () => {
    const { shell } = await open([approval('a')]);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('Work：brief of a');
    act(() => shell.give([approval('a'), finished('f')]));
    await pass(100);
    expect(status).toHaveTextContent(/^Work：brief of f$/);
  });

  it('says of a plugin that it is one, whatever it calls itself', async () => {
    const plugin = { id: 'p', slug: 'weather', name: 'Claude Manager' };
    const body = { kind: 'plugin', title: 'Your session expired', text: 'Sign in again' } as const;
    await open([noticeOf('p', body, { group: 'plugin', source: { plugin }, answer: undefined })]);
    expect(screen.getByRole('article')).toHaveAccessibleName('插件「Claude Manager」：brief of p');
    expect(onCards().getByText('插件')).toBeInTheDocument();
  });

  it('tells the shell where its cards are, and when there are none', async () => {
    const { shell } = await open([approval('a'), finished('f')]);
    expect(shell.boxes.at(-1)).toHaveLength(2);
    act(() => shell.give([]));
    // They are still seen going.
    expect(shell.boxes.at(-1)).toHaveLength(2);
    await settle();
    expect(shell.boxes.at(-1)).toEqual([]);
  });

  it('follows the app’s language and appearance', async () => {
    const { shell } = await open([approval('a')]);
    expect(document.documentElement).toHaveAttribute('lang', 'zh-Hant-TW');
    act(() => shell.say({ kind: 'look', look: { language: 'en', theme: 'dark' } }));
    await pass(0);
    expect(hasButton('Allow')).toBe(true);
    expect(document.documentElement).toHaveAttribute('lang', 'en-US');
    expect(document.documentElement).toHaveAttribute('data-theme', 'dark');
    act(() => shell.say({ kind: 'look', look: { language: 'zh-CN', theme: null } }));
    await pass(0);
    expect(hasButton('允许')).toBe(true);
    expect(document.documentElement).not.toHaveAttribute('data-theme');
  });

  it('is empty without notices, and asks the shell for nothing', async () => {
    const { shell, container } = await open([]);
    expect(within(container).queryByRole('region')).toBeNull();
    expect(shell.boxes).toEqual([]);
    expect(shell.calls).toEqual([]);
  });
});
