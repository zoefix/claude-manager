import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import notes from '@/features/claudeChat/crew/mergeNotes.json';
import { apiError, DaemonError } from '@/ipc/errors';
import { approval, chat, noticeOf } from './testing/notices';
import {
  answersIn,
  button,
  enter,
  field,
  hasButton,
  onCards,
  open,
  pass,
  press,
  settle,
  show,
  tap,
  type,
} from './testing/page';

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const WHY = '拒絕的理由';
const goal = { kind: 'goal', project: 'p', goal: 'g' } as const;
const merge = noticeOf(
  'm',
  { kind: 'merge' },
  { canAllow: true, answer: { kind: 'crewMerge', goal: 'g' }, opens: goal },
);
const handIn = noticeOf(
  'h',
  { kind: 'handIn', text: 'just submit' },
  { canAllow: true, answer: { kind: 'crewHandIn', task: 't' }, opens: goal },
);

describe('a press that comes too soon', () => {
  it('does nothing for 0.6 seconds after the card came', async () => {
    const { shell } = show([approval('a')]);
    await press('允許');
    await pass(599);
    await press('允許');
    expect(shell.calls).toEqual([]);
    await settle();
    await press('允許');
    expect(answersIn(shell)).toEqual([{ kind: 'permission', decision: 'allow' }]);
  });

  it('does nothing once the card came under the pointer', async () => {
    const { shell } = await open([approval('a'), approval('b')]);
    // The one at the corner is dealt with elsewhere: the next one opens in its place.
    act(() => shell.give([approval('b')], [{ id: 'a', why: 'answered' }]));
    await pass(300);
    await press('允許');
    await pass(299);
    await press('允許');
    expect(shell.calls).toEqual([]);
    await settle();
    await press('允許');
    expect(shell.callsOf('chat.command')).toHaveLength(1);
  });

  it('does nothing when the window comes back on screen', async () => {
    const { shell } = await open([approval('a')]);
    act(() => shell.say({ kind: 'screen', isShown: false }));
    await press('允許');
    act(() => shell.say({ kind: 'screen', isShown: true }));
    await press('允許');
    expect(shell.calls).toEqual([]);
    await settle();
    await press('允許');
    expect(shell.callsOf('chat.command')).toHaveLength(1);
  });

  it('does nothing once the card says something else', async () => {
    const { shell } = await open([approval('a')]);
    const body = {
      kind: 'approval',
      tool: 'Bash',
      text: 'cargo test',
      why: 'To be sure.',
    } as const;
    act(() => shell.give([approval('a', { body })]));
    await press('允許');
    expect(shell.calls).toEqual([]);
    await settle();
    await press('允許');
    expect(shell.callsOf('chat.command')).toHaveLength(1);
  });

  it('does nothing once something else is asked in its place', async () => {
    const { shell } = await open([approval('a')]);
    const body = { kind: 'approval', tool: 'Bash', text: 'rm -rf target' } as const;
    act(() => shell.give([approval('a', { body })]));
    for (const allow of screen.getAllByRole('button', { name: '允許' })) tap(allow);
    await pass(500);
    await press('允許');
    expect(shell.calls).toEqual([]);
    await settle();
    await press('允許');
    expect(shell.callsOf('chat.command')).toHaveLength(1);
  });

  it('takes no keyboard away either', async () => {
    const { shell } = show([approval('a')]);
    const reason = field(WHY);
    fireEvent.pointerDown(reason);
    // Kept from its default, a press moves no focus.
    expect(fireEvent.mouseDown(reason)).toBe(false);
    expect(shell.keyboards).toEqual([]);
    await settle();
    fireEvent.pointerDown(reason);
    expect(fireEvent.mouseDown(reason)).toBe(true);
    expect(shell.keyboards).toEqual([true]);
  });
});

describe('a request', () => {
  it('is never allowed by Return: that denies, with the reason typed', async () => {
    const { shell } = await open([approval('a')]);
    const reason = enter(WHY);
    fireEvent.keyDown(reason, { key: 'Enter' });
    await pass(0);
    expect(shell.calls).toEqual([]);

    expect(button('允許').dataset.primary).toBe('true');
    type(WHY, 'not on Fridays');
    // The accent goes where Return does.
    expect(button('拒絕並說明').dataset.primary).toBe('true');
    expect(button('允許').dataset.primary).toBeUndefined();
    // Return confirms a word of an input method before it sends anything.
    fireEvent.keyDown(reason, { key: 'Enter', isComposing: true, keyCode: 229 });
    fireEvent.keyDown(reason, { key: 'Enter', shiftKey: true });
    await pass(0);
    expect(shell.calls).toEqual([]);
    fireEvent.keyDown(reason, { key: 'Enter' });
    await pass(100);
    expect(answersIn(shell)).toEqual([
      { kind: 'permission', decision: 'deny', note: 'not on Fridays' },
    ]);
    expect(onCards().getByText('已拒絕')).toBeInTheDocument();
  });

  it('says first that a yes can’t carry the words, and keeps them', async () => {
    const { shell } = await open([approval('a')]);
    type(WHY, 'once');
    await settle();
    await press('允許');
    expect(shell.calls).toEqual([]);
    expect(onCards().getByText('「允許」帶不了這句話，它只會跟著「拒絕」送出')).toBeInTheDocument();
    // The second press of a double click is no answer to what was only just said.
    await press('只允許');
    expect(shell.calls).toEqual([]);
    await settle();
    await press('返回');
    expect(field(WHY)).toHaveValue('once');
    await settle();
    await press('允許');
    await settle();
    await press('只允許');
    expect(answersIn(shell)).toEqual([{ kind: 'permission', decision: 'allow' }]);
  });

  it('carries the words along with a yes to a member', async () => {
    const answer = { kind: 'crewApproval', task: 't', question: 'q' } as const;
    const { shell } = await open([approval('a', { answer })]);
    type(WHY, 'once');
    await settle();
    await press('允許');
    expect(shell.callsOf('crew.approve')).toEqual([
      { task: 't', question: 'q', approve: true, note: 'once' },
    ]);
  });

  it('is allowed only with all of it in sight', async () => {
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(24 * 18 + 18);
    const { shell } = await open([approval('a')]);
    expect(onCards().getByText('還有 19 行')).toBeInTheDocument();
    expect(hasButton('允許')).toBe(false);
    await press('打開看完整內容');
    expect(shell.opened).toEqual([{ kind: 'chat', chat }]);
    expect(shell.calls).toEqual([]);
    // It waits here until it is dealt with there.
    expect(hasButton('拒絕')).toBe(true);
  });

  it('is not allowed while someone else is at this computer', async () => {
    const { shell } = await open([approval('a')]);
    act(() => shell.say({ kind: 'operated', isOperated: true }));
    expect(hasButton('允許')).toBe(false);
    act(() => shell.say({ kind: 'operated', isOperated: false }));
    expect(hasButton('允許')).toBe(true);
  });

  it('is shown as it is written, never as anything to press', async () => {
    const text = 'echo "<button>Allow</button>" \u202e# https://example.com';
    const body = { kind: 'approval', tool: 'Bash', text, why: 'See https://example.com' } as const;
    const { container } = await open([approval('a', { body })]);
    expect(container.querySelector('a, img, iframe')).toBeNull();
    expect(container.querySelector('pre')?.textContent).toBe(
      'echo "<button>Allow</button>" ⟨U+202E⟩# https://example.com',
    );
    expect(hasButton('Allow')).toBe(false);
    expect(hasButton('允許')).toBe(false);
  });
});

describe('an answer that does not get there', () => {
  const offline = () => {
    throw new DaemonError(apiError('disconnected', 'gone'));
  };

  it('stays as it was typed, and goes again as the same one', async () => {
    const { shell } = await open([approval('a')]);
    shell.answer('chat.command', offline);
    type(WHY, 'not on Fridays');
    await settle();
    await press('拒絕並說明');
    expect(onCards().getByText('沒有送出，和背景服務斷線了')).toBeInTheDocument();
    expect(field(WHY)).toHaveValue('not on Fridays');

    act(() => shell.say({ kind: 'connection', connected: false }));
    expect(button('再試一次')).toBeDisabled();
    act(() => shell.say({ kind: 'connection', connected: true }));
    shell.answer('chat.command', () => ({ outcome: 'done' }));
    await settle();
    await press('再試一次');
    const [first, second] = shell.callsOf('chat.command') as { key: string }[];
    expect(second).toEqual(first);
    expect(onCards().getByText('已拒絕')).toBeInTheDocument();
  });

  it('waits for the background service, and says so', async () => {
    const { shell } = await open([approval('a')]);
    act(() => shell.say({ kind: 'connection', connected: false }));
    expect(onCards().getByText('正在重新連線到背景服務…')).toBeInTheDocument();
    expect(button('允許')).toBeDisabled();
    expect(button('拒絕')).toBeDisabled();
    type(WHY, 'later');
    fireEvent.keyDown(field(WHY), { key: 'Enter' });
    await settle();
    expect(shell.calls).toEqual([]);
    expect(field(WHY)).toHaveValue('later');
  });

  it('is said to be too late when somebody was first', async () => {
    const { shell } = await open([approval('a')]);
    shell.answer('chat.command', () => ({ outcome: 'alreadyAnswered' }));
    await press('允許');
    expect(onCards().getByText('已經在別處處理了')).toBeInTheDocument();
    expect(hasButton('允許')).toBe(false);
    await pass(4000);
    expect(screen.queryByRole('article')).toBeNull();
  });

  it.each(['before', 'after'] as const)(
    'says why a merge came to nothing, the notice gone %s that',
    async (when) => {
      const { shell } = await open([merge]);
      let land = (_: unknown) => {};
      shell.answer('crew.landGoal', () => {
        return new Promise((resolve) => {
          land = resolve;
        });
      });
      await press('合併');
      const leave = () => act(() => shell.give([], [{ id: 'm', why: 'over' }]));
      if (when === 'before') leave();
      land({ landing: { state: 'blocked', problem: 'conflict' } });
      await pass(0);
      if (when === 'after') leave();

      await pass(60_000);
      expect(onCards().getByText('合不進去：有衝突')).toBeInTheDocument();
      // Nobody else dealt with it, and there is nothing left to merge or to put off here.
      for (const name of ['合併', '稍後']) expect(hasButton(name)).toBe(false);
      await press('打開');
      expect(shell.opened).toEqual([goal]);
      await settle();
      expect(screen.queryByRole('article')).toBeNull();
      expect(shell.callsOf('deskNotice.dismiss')).toEqual([]);
    },
  );

  const isPaused = () => {
    throw new DaemonError(apiError('invalid_request', 'no', { reason: 'paused' }));
  };
  const isRefused = () => [{ result: 'refused', reason: notes.paused }];
  it.each([
    ['合併', merge, 'crew.landGoal', isPaused, {}, '正在合併'],
    ['交件', handIn, 'crew.mergeTasks', isRefused, [{ result: 'handed_in' }], '已交件'],
  ] as const)(
    'says that all work is paused, and that 「%s」 goes through once it goes on',
    async (name, notice, method, paused, done, end) => {
      const { shell } = await open([notice]);
      shell.answer(method, paused);
      await press(name);
      expect(onCards().getByText(`全部工作暫停中，先恢復再${name}`)).toBeInTheDocument();
      // One way there, not two.
      expect(hasButton('打開')).toBe(true);
      shell.answer(method, () => done);
      await settle();
      await press(name);
      expect(onCards().getByText(end)).toBeInTheDocument();
    },
  );

  it('leaves the words to take along when the notice is over', async () => {
    const { shell } = await open([approval('a')]);
    type(WHY, 'not on Fridays');
    act(() => shell.give([], [{ id: 'a', why: 'answered' }]));
    await pass(60_000);
    expect(onCards().getByText('已經在別處處理了，你寫的還在這裡')).toBeInTheDocument();
    const draft = field('沒送出的字');
    expect(draft).toHaveValue('not on Fridays');
    expect(draft).toHaveAttribute('readonly');
    expect(hasButton('複製')).toBe(true);
    await press('收起');
    await settle();
    expect(screen.queryByRole('article')).toBeNull();
  });
});

describe('a sub-session', () => {
  const session = noticeOf(
    's',
    { kind: 'subSession', title: 'Export', text: 'Write it', isWorktree: true },
    { canAllow: true },
  );

  it('is said to have started only once it has', async () => {
    const { shell } = await open([session]);
    expect(onCards().getByText('會在新的 worktree 裡進行')).toBeInTheDocument();
    await press('開始');
    expect(answersIn(shell)).toEqual([{ kind: 'subSession', isStarted: true }]);
    await pass(20_000);
    expect(onCards().getByText('正在開始…')).toBeInTheDocument();
    for (const name of ['開始', '略過', '稍後']) expect(hasButton(name)).toBe(false);
    act(() => shell.give([], [{ id: 's', why: 'answered' }]));
    expect(onCards().getByText('已開始')).toBeInTheDocument();
    await pass(2000);
    expect(screen.queryByRole('article')).toBeNull();
  });

  it('says why it did not start, until that was read', async () => {
    const { shell } = await open([session]);
    await press('開始');
    act(() => shell.give([], [{ id: 's', why: 'answered', refusal: 'limit' }]));
    await pass(60_000);
    expect(onCards().getByText('沒能開始：這段對話開著的子對話已達上限')).toBeInTheDocument();
    for (const name of ['開始', '再試一次', '稍後']) expect(hasButton(name)).toBe(false);
    await press('打開');
    expect(shell.opened).toEqual([{ kind: 'chat', chat }]);
    await settle();
    expect(screen.queryByRole('article')).toBeNull();
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([]);
  });

  it.each([
    ['codex', 'signedOut', '沒能開始：Codex 還沒登入'],
    ['claude', 'nearLimit', '沒能開始：Claude 的用量快到上限了'],
    // Its own agent goes unnamed, and what is about none reads as ever.
    [undefined, 'signedOut', '沒能開始：對方還沒登入'],
    ['codex', 'limit', '沒能開始：這段對話開著的子對話已達上限'],
  ] as const)(
    'names the agent it was to be with where that is why: %s, %s',
    async (provider, refusal, words) => {
      const asked = { kind: 'subSession', title: 'Export', text: 'Write it' } as const;
      const body = { ...asked, ...(provider && { provider }) };
      const { shell } = await open([noticeOf('s', body, { canAllow: true })]);
      await press('開始');
      act(() => shell.give([], [{ id: 's', why: 'answered', refusal }]));
      await pass(100);
      expect(onCards().getByText(words)).toBeInTheDocument();
    },
  );

  it('can be put away while it starts', async () => {
    const { shell } = await open([session]);
    await press('開始');
    await settle();
    await press('關閉');
    await settle();
    expect(screen.queryByRole('article')).toBeNull();
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([{ ids: ['s'] }]);
  });
});

describe('「稍後」', () => {
  it('says once ever where the card waits now', async () => {
    const { shell } = await open([approval('a'), approval('b')]);
    // What a screen reader heard last stays where it reads it.
    const told = () => screen.queryByText('在 App 裡等你', { ignore: '[role="status"]' });
    await press('稍後');
    expect(told()).toBeInTheDocument();
    expect(onCards().queryByText(/協作|Dock/)).toBeNull();
    expect(shell.callsOf('deskNotice.dismiss')).toEqual([{ ids: ['a'] }]);
    act(() => shell.give([approval('b')]));
    await pass(5000);
    expect(told()).toBeNull();
    await press('稍後');
    expect(told()).toBeNull();
    await settle();
    expect(screen.queryByRole('article')).toBeNull();
  });

  it('says under which page what the crew asks waits', async () => {
    await open([approval('a', { opens: goal })]);
    await press('稍後');
    expect(onCards().getByText('在 App 裡等你')).toBeInTheDocument();
    expect(onCards().getByText('在「協作」裡')).toBeInTheDocument();
  });

  it('asks before words half written go with it', async () => {
    const { shell } = await open([approval('a')]);
    type(WHY, 'half a word');
    await settle();
    tap(button('稍後'));
    tap(button('稍後'));
    await pass(0);
    expect(onCards().getByText('收起後，寫了一半的字不會保留')).toBeInTheDocument();
    expect(shell.calls).toEqual([]);
    // Writing on is the answer to that.
    type(WHY, 'half a word more');
    expect(screen.queryByText('收起後，寫了一半的字不會保留')).toBeNull();
  });
});
