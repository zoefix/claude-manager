import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { SubSessionSwitch } from '@/gen/proto';
import { chatCalls } from '@/ipc/chat';
import { DaemonError } from '@/ipc/errors';
import type { ErrorCode, Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { announce } from '@/ui/LiveRegion';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { patchChat, setRunning, showChat, TEST_MODELS } from '../chatTestKit';
import { ModelPicker } from '../ModelPicker';
import { switchModel } from '../modelSwitch';
import { dropLink, putLink } from '../viewer/daemonLink';
import { createDaemonChat } from '../viewer/daemonState';
import { FakeChatClient } from '../viewer/daemonTestKit';
import { chatRef } from '../viewer/fixtures/daemonLog';
import { switchSubSessions } from './subSessionSwitch';

vi.mock('../modelSwitch', async (original) => ({
  ...(await original<typeof import('../modelSwitch')>()),
  switchModel: vi.fn(async () => ({ status: 'done' })),
}));
vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));

const TAB = 'tab-sub-sessions';
const ASK = 'chat.subSessionModels';
const SWITCH = 'chat.switchSubSessions';
const ROW = /^子對話也用這個/;
const DONE = '3 段子對話已換成 Opus 5.5 · High';

let daemon: FakeChatClient;

const has = (others: number) => daemon.answer(ASK, () => ({ open: 4, others }));

function rows(...outcomes: SubSessionSwitch['outcome'][]): SubSessionSwitch[] {
  return outcomes.map((outcome, index) => ({
    session: `sub-${index + 1}`,
    title: `Part ${index + 1}`,
    outcome,
  }));
}
const comesOut = (...outcomes: SubSessionSwitch['outcome'][]) =>
  daemon.answer(SWITCH, () => ({ sessions: rows(...outcomes) }));

/** An answer that comes when the test says so. */
function held<T>() {
  let give: (value: T) => void = () => {};
  const answer = new Promise<T>((resolve) => {
    give = resolve;
  });
  return { answer, give };
}

const pass = (ms: number) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));

beforeEach(() => {
  daemon = new FakeChatClient();
  vi.mocked(announce).mockClear();
  vi.mocked(switchModel).mockClear();
  toastQueue.clear();
  useChatStore.setState({ viewers: { [TAB]: createDaemonChat(chatRef()) } });
  showChat(TAB);
  putLink({
    tabId: TAB,
    calls: chatCalls(daemon as never),
    client: daemon as never,
    instance: chatRef().instance,
    host: 'h1',
    capabilities: [],
    chat: chatRef(),
  });
});

afterEach(() => {
  dropLink(TAB);
  useChatStore.setState({ chats: {}, viewers: {} });
});

function Picker() {
  const [isOpen, setIsOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setIsOpen(true)}>
        ⇧⌘I
      </button>
      <ModelPicker tabId={TAB} isOpen={isOpen} onOpenChange={setIsOpen} />
    </>
  );
}

const show = (language?: Language) => renderWithProviders(<Picker />, { language });
const button = () => screen.findByRole('button', { name: /Opus 5\.5/ });
/**
 * Opens the menu as its shortcut does: neither the pointer nor the focus came to the button. Found
 * by its role, as the button's tooltip says ⇧⌘I too, which it shows when it gets the focus back.
 */
const openByKeys = async () => fireEvent.click(await screen.findByRole('button', { name: '⇧⌘I' }));
/** A key goes where the focus is, and that comes into the menu a moment after it is drawn. */
const focusInMenu = () =>
  waitFor(() =>
    expect(screen.getByRole('menu')).toContainElement(document.activeElement as HTMLElement),
  );

/** What the menu listed each time that changed, from the moment it was drawn. */
function watchMenu() {
  const lists: string[][] = [];
  const look = () => {
    const menu = document.querySelector('[role="menu"]');
    if (!menu) return;
    const list = [...menu.querySelectorAll('[role^="menuitem"]')].map(
      (item) => item.textContent ?? '',
    );
    if (list.join('\n') !== lists.at(-1)?.join('\n')) lists.push(list);
  };
  const observer = new MutationObserver(look);
  observer.observe(document.body, { childList: true, subtree: true, characterData: true });
  return lists;
}
const isListed = (list: string[] | undefined) => list?.some((text) => ROW.test(text));

describe('the row for the open sub-sessions', () => {
  it('stands between the effort and fast mode, and says how many go on with what', async () => {
    has(3);
    const { user } = show();
    await user.click(await button());
    const menu = await screen.findByRole('menu');
    const row = within(menu).getByRole('menuitem', { name: ROW });
    // A screen reader hears the small print too.
    expect(row).toHaveAccessibleName(
      /把 3 段開著的換成 Opus\s5\.5\s·\sHigh，正忙的做完這一輪再換；新對話也會沿用$/,
    );
    const items = [...menu.querySelectorAll('[role^="menuitem"]')];
    const at = items.indexOf(row);
    expect(items[at - 1]).toHaveTextContent(/^思考強度/);
    expect(items[at + 1]).toHaveTextContent(/^快速模式/);
    const parts = [...menu.children].map((part) => part.getAttribute('role'));
    const section = [...menu.children].findIndex((part) => part.contains(row));
    expect(parts.slice(section - 1, section + 2)).toEqual(['separator', 'group', 'separator']);
    expect(daemon.sent(ASK)[0]).toEqual({ chat: chatRef() });
  });

  it('is not there while all of them run with the same', async () => {
    has(0);
    const { user } = show();
    await user.click(await button());
    const menu = await screen.findByRole('menu');
    expect(daemon.sent(ASK).length).toBeGreaterThan(0);
    expect(within(menu).queryByRole('menuitem', { name: ROW })).toBeNull();
    expect(within(menu).getAllByRole('separator')).toHaveLength(2);
  });

  it('is not asked for in a conversation the daemon’s engine does not run', async () => {
    has(3);
    useChatStore.setState({ viewers: {} });
    show();
    await openByKeys();
    // Nothing is waited for: the menu is there at once.
    expect(screen.getByRole('menu')).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: ROW })).toBeNull();
    expect(daemon.sent(ASK)).toEqual([]);
  });

  it('is left out without a word when nobody can say', async () => {
    const { user } = show();
    await user.click(await button());
    await screen.findByRole('menu');
    expect(daemon.sent(ASK).length).toBeGreaterThan(0);
    expect(screen.queryByRole('menuitem', { name: ROW })).toBeNull();
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('names the model alone where it takes no effort', async () => {
    has(1);
    const modelChoices = TEST_MODELS.map((row) =>
      row.value === 'haiku' ? { ...row, efforts: [] } : row,
    );
    showChat(TAB, { modelChoices, model: 'claude-haiku-5-5', effort: null, efforts: [] });
    show();
    await openByKeys();
    const row = await screen.findByRole('menuitem', { name: ROW });
    expect(row).toHaveTextContent('換成 Haiku 5.5，正忙的');
  });

  it.each<[Language, RegExp]>([
    ['zh-CN', /^子对话也用这个把 3 段开着的换成 Opus\s5\.5\s·\sHigh，/],
    ['zh-TW', /^子對話也用這個把 3 段開著的換成 Opus\s5\.5\s·\sHigh，/],
    ['en', /^Use for sub-sessions tooSwitches 3 open sub-sessions to Opus\s5\.5\s·\sHigh, /],
    ['ja', /^サブセッションにも適用開いている 3 件を Opus\s5\.5\s·\sHigh に切り替えます/],
  ])('has words of its own in %s', async (language, words) => {
    has(3);
    show(language);
    await openByKeys();
    await waitFor(() => expect(screen.getByRole('menu')).toBeInTheDocument());
    const texts = screen.getAllByRole('menuitem').map((item) => item.textContent);
    expect(texts).toContainEqual(expect.stringMatching(words));
  });
});

describe('an open menu stays as it was drawn', () => {
  it('asks once as the pointer comes to the button, and has the row from the start', async () => {
    has(3);
    const { user } = show();
    const lists = watchMenu();
    await user.hover(await button());
    expect(daemon.sent(ASK)).toHaveLength(1);
    await user.click(await button());
    await screen.findByRole('menu');
    await pass(150);
    expect(lists).toHaveLength(1);
    expect(isListed(lists[0])).toBe(true);
    expect(daemon.sent(ASK)).toHaveLength(1);
  });

  it('asks as the focus comes to the button too', async () => {
    has(3);
    show();
    const model = await button();
    act(() => model.focus());
    expect(daemon.sent(ASK)).toHaveLength(1);
  });

  it('waits a moment for the answer where nobody asked ahead', async () => {
    daemon.answer(ASK, async () => {
      await new Promise((resolve) => setTimeout(resolve, 25));
      return { open: 4, others: 3 };
    });
    show();
    await screen.findByText('⇧⌘I');
    const lists = watchMenu();
    await openByKeys();
    expect(screen.queryByRole('menu')).toBeNull();
    await screen.findByRole('menu');
    await pass(150);
    expect(lists).toHaveLength(1);
    expect(isListed(lists[0])).toBe(true);
  });

  it('opens without the row when the answer is late, and has it the next time', async () => {
    const { answer, give } = held<{ open: number; others: number }>();
    daemon.answer(ASK, () => answer);
    const { user } = show();
    await screen.findByText('⇧⌘I');
    const lists = watchMenu();
    await openByKeys();
    await screen.findByRole('menu');
    expect(lists).toHaveLength(1);
    expect(isListed(lists[0])).toBe(false);
    give({ open: 4, others: 3 });
    await pass(50);
    expect(lists).toHaveLength(1);

    // The next question takes long again: what the last one came to does.
    daemon.answer(ASK, () => new Promise(() => {}));
    await focusInMenu();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await openByKeys();
    await screen.findByRole('menu');
    expect(lists).toHaveLength(2);
    expect(isListed(lists[1])).toBe(true);
  });

  it('keeps the number it opened with', async () => {
    has(3);
    const { user } = show();
    const model = await button();
    await user.click(model);
    const row = await screen.findByRole('menuitem', { name: ROW });
    has(5);
    await pass(1050);
    await user.unhover(model);
    await user.hover(model);
    expect(daemon.sent(ASK)).toHaveLength(2);
    await pass(150);
    expect(row).toHaveTextContent('把 3 段');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await openByKeys();
    expect(await screen.findByRole('menuitem', { name: ROW })).toHaveTextContent('把 5 段');
  });

  it('asks anew once the conversation goes on with another model', async () => {
    has(0);
    const { user } = show();
    await user.click(await button());
    await screen.findByRole('menu');
    has(3);
    await user.click(screen.getByRole('menuitemradio', { name: /Sonnet 5\.5/ }));
    act(() => patchChat(TAB, { model: 'claude-sonnet-5-5' }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await user.click(await screen.findByRole('button', { name: /Sonnet 5\.5/ }));
    expect(await screen.findByRole('menuitem', { name: ROW })).toHaveTextContent('Sonnet 5.5');
  });
});

describe('a press on it', () => {
  const press = async (user: ReturnType<typeof show>['user']) => {
    await user.click(await button());
    await user.click(await screen.findByRole('menuitem', { name: ROW }));
  };

  it('closes the menu, has them switched, and says so once', async () => {
    has(3);
    comesOut('switched', 'switched', 'already', 'switched');
    const { user } = show();
    await press(user);
    const toast = await screen.findByRole('alert');
    expect(toast).toHaveTextContent(DONE);
    expect(screen.getAllByRole('alert')).toHaveLength(1);
    // The toast is read out by itself.
    expect(announce).not.toHaveBeenCalled();
    expect(daemon.sent(SWITCH)).toEqual([{ chat: chatRef() }]);
    expect(switchModel).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });

  it('works while the conversation itself is on a turn, unlike the models', async () => {
    has(3);
    comesOut('switched', 'waiting', 'switched');
    setRunning(TAB, true);
    const { user } = show();
    await user.click(await button());
    const row = await screen.findByRole('menuitem', { name: ROW });
    expect(row).not.toHaveAttribute('aria-disabled');
    expect(screen.getByRole('menuitemradio', { name: /Sonnet/ })).toHaveAttribute('aria-disabled');
    await user.click(row);
    const toast = await screen.findByRole('alert');
    expect(toast).toHaveTextContent('2 段子對話已換成 Opus 5.5 · High');
    expect(toast).toHaveTextContent('另外 1 段做完這一輪再換');
    expect(daemon.sent(SWITCH)).toHaveLength(1);
  });

  it('waits until the conversation’s own switch is over, and says why', async () => {
    has(3);
    patchChat(TAB, { switchingModel: 'sonnet' });
    show();
    await openByKeys();
    const row = await screen.findByRole('menuitem', { name: ROW });
    expect(row).toHaveTextContent('換成 Sonnet 5.5 · High');
    expect(row).toHaveAttribute('aria-disabled', 'true');
    expect(within(row).getByTitle('這段對話自己還在切換，請稍候再試')).toBeInTheDocument();
    fireEvent.click(row);
    expect(daemon.sent(SWITCH)).toEqual([]);

    act(() => patchChat(TAB, { switchingModel: null, model: 'claude-sonnet-5-5' }));
    expect(row).not.toHaveAttribute('aria-disabled');
    act(() => patchChat(TAB, { switchingEffort: 'max' }));
    expect(row).toHaveAttribute('aria-disabled', 'true');
    // Turned down: what it is on now is what they would get.
    act(() => patchChat(TAB, { switchingEffort: null }));
    expect(row).not.toHaveAttribute('aria-disabled');
    expect(row).toHaveTextContent('換成 Sonnet 5.5 · High');
  });

  it('asks for no second switch while one is under way', async () => {
    has(3);
    const { answer, give } = held<{ sessions: SubSessionSwitch[] }>();
    daemon.answer(SWITCH, () => answer);
    const { user } = show();
    await press(user);
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await user.click(await button());
    const row = await screen.findByRole('menuitem', { name: ROW });
    expect(row).toHaveAttribute('aria-disabled', 'true');
    expect(within(row).getByTitle('子對話正在切換，完成後會通知你')).toBeInTheDocument();
    await user.click(row);
    await switchSubSessions(TAB, { model: 'Opus 5.5', effort: null });
    expect(daemon.sent(SWITCH)).toHaveLength(1);
    expect(toastQueue.visibleToasts).toHaveLength(0);

    give({ sessions: rows('switched', 'switched', 'switched') });
    expect(await screen.findByRole('alert')).toHaveTextContent(DONE);
    expect(row).not.toHaveAttribute('aria-disabled');
  });

  it('says that they were not switched when it was turned down, and can be tried again', async () => {
    has(3);
    const { user } = show();
    await press(user);
    const toast = await screen.findByRole('alert');
    expect(toast).toHaveTextContent('沒能把子對話換成 Opus 5.5 · High');
    expect(toastQueue.visibleToasts[0]?.content).toMatchObject({ tone: 'warn' });
    expect(toastQueue.visibleToasts[0]?.content.description).toBeUndefined();
    comesOut('switched', 'switched', 'switched');
    await press(user);
    expect(await screen.findByText(DONE)).toBeInTheDocument();
  });

  /** What is said after a switch each of whose tries ends as listed: an error, or an answer. */
  async function saidAfter(...ends: (ErrorCode | 'answered')[]) {
    const tries = [...ends];
    daemon.answer(SWITCH, () => {
      const code = tries.shift() ?? 'answered';
      if (code !== 'answered') throw new DaemonError({ code, message: code });
      return { sessions: rows('switched', 'already', 'already') };
    });
    vi.useFakeTimers();
    try {
      const switching = switchSubSessions(TAB, { model: 'Opus 5.5', effort: 'High' });
      await vi.advanceTimersByTimeAsync(2000);
      await switching;
    } finally {
      vi.useRealTimers();
    }
    expect(daemon.sent(SWITCH)).toHaveLength(ends.length);
    expect(toastQueue.visibleToasts).toHaveLength(1);
    const { title, description } = toastQueue.visibleToasts[0]?.content ?? {};
    return [title, description].map((text) => text?.replaceAll('\u00a0', ' '));
  }

  it.each<[string, ErrorCode[]]>([
    ['the connection was lost', ['disconnected', 'disconnected']],
    ['the daemon that came back does not have it open yet', ['disconnected', 'not_found']],
    ['its answer could not be read', ['internal']],
  ])('never says that they were not switched when %s', async (_, ends) => {
    expect(await saidAfter(...ends)).toEqual([
      '沒等到子對話切換的結果',
      '有幾段可能已經換成 Opus 5.5 · High。再打開模型選單，就看得到還差幾段',
    ]);
  });

  it.each<ErrorCode>(['invalid_request', 'busy', 'not_found', 'incompatible_version'])(
    'says that they were not switched when nothing but a refusal came: %s',
    async (code) => {
      expect(await saidAfter(code)).toEqual(['沒能把子對話換成 Opus 5.5 · High', undefined]);
    },
  );

  it('says how they came out when the second try is answered', async () => {
    expect(await saidAfter('disconnected', 'answered')).toEqual([
      '1 段子對話已換成 Opus 5.5 · High',
      undefined,
    ]);
  });

  it('forgets how many there were, once they were switched', async () => {
    has(3);
    const { answer, give } = held<{ sessions: SubSessionSwitch[] }>();
    daemon.answer(SWITCH, () => answer);
    const { user } = show();
    await press(user);
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    daemon.answer(ASK, () => new Promise(() => {}));
    give({ sessions: rows('switched', 'switched', 'switched') });
    await screen.findByRole('alert');
    await openByKeys();
    await screen.findByRole('menu');
    expect(screen.queryByRole('menuitem', { name: ROW })).toBeNull();
  });
});

describe('the keyboard', () => {
  it('reaches it with the arrows, presses it with Enter and leaves with Escape', async () => {
    has(3);
    comesOut('switched', 'switched', 'switched');
    const { user } = show();
    const model = await button();
    act(() => model.focus());
    await user.keyboard('{Enter}');
    const row = await screen.findByRole('menuitem', { name: ROW });
    await focusInMenu();
    await user.keyboard('{ArrowDown}'.repeat(6));
    expect(row).toHaveFocus();
    await user.keyboard('{ArrowUp}{ArrowDown}{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    // The button has the focus back a frame later.
    await waitFor(() => expect(model).toHaveFocus());
    expect(daemon.sent(SWITCH)).toEqual([]);

    await user.keyboard('{Enter}');
    const again = await screen.findByRole('menuitem', { name: ROW });
    await focusInMenu();
    await user.keyboard('{ArrowDown}'.repeat(6));
    expect(again).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('alert')).toHaveTextContent(DONE);
    expect(daemon.sent(SWITCH)).toHaveLength(1);
  });

  it('keeps the numbers for the models', async () => {
    has(3);
    show();
    await openByKeys();
    await screen.findByRole('menuitem', { name: ROW });
    for (const key of ['5', '6', '7']) fireEvent.keyDown(screen.getByRole('menu'), { key });
    expect(switchModel).not.toHaveBeenCalled();
    fireEvent.keyDown(screen.getByRole('menu'), { key: '2' });
    expect(switchModel).toHaveBeenCalledWith(TAB, 'sonnet');
    expect(daemon.sent(SWITCH)).toEqual([]);
  });
});
