import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatImage, QueuedMessage, SendState } from '@/gen/proto';
import type { ChatHost } from '@/ipc/types';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { sendDraft, sendMessage } from '../composerSend';
import { addDraftImages, readDraft, setDraftText } from '../draft/draftStore';
import { discard, takeBack, takeBackAll } from '../queue/waitingQueue';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost } from './daemonTestKit';
import { chatRef, DaemonLog, IDLE, INSTANCE, SESSION, START_MS } from './fixtures/daemonLog';
import { userBody } from './fixtures/messages';
import { MAX_QUEUE_PREVIEW_CHARS } from './limits';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

type Command = { key: string; action: Record<string, unknown> };

const DROPPED = { code: 'disconnected', message: 'the connection was lost' };
const WORDS = 'fix the login';

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
let images = 0;
/** What each `chat.command` answers next, in order; `done` once they run out. */
let replies: unknown[] = [];

const chat = () => useChatStore.getState().chats[tabId];
const keys = () => (fake.sent('chat.command') as Command[]).map((command) => command.key);
const words = () => (fake.sent('chat.command') as Command[]).map((command) => command.action.text);
const notices = () =>
  chat()?.items.flatMap((item) => (item.kind === 'notice' ? [item.detail] : []));
const toasts = () => toastQueue.visibleToasts.map(({ content }) => content.title);

const SENT = '剛才那則訊息已經送到，不用再送一次。';
const SENT_WITHOUT_THE_REST = '剛才那則訊息已經送到。輸入框裡現在的內容還沒有送出。';
const WAITS = '剛才那則訊息已經在等待送出，不用再送一次。';
const WAITS_WITHOUT_THE_REST = '剛才那則訊息已經在等待送出。輸入框裡現在的內容還沒有送出。';

/** What the daemon says became of any message it is asked after. */
function knows(state: SendState, epoch = 'epoch1'): void {
  fake.answer('chat.sendState', () => ({ state, epoch }));
}

/** The connection goes, and the tab's watch with it. */
function drop(): void {
  fake.connect('reconnecting');
  fake.watch.end(DROPPED as never);
}

/** The connection is back: the tab's watch opens again, on the log as it stands. */
async function comeBack(): Promise<void> {
  if (!fake.watch.isClosed) drop();
  fake.connect('connected');
  fake.watch.watching('main:tab').push('opened', log.opened());
  await vi.advanceTimersByTimeAsync(0);
}

/** Sends the box, on a connection that drops under it and stays away. */
async function intoTheDrop<T>(send: () => Promise<T>): Promise<T> {
  replies = [DROPPED, DROPPED];
  const sending = send();
  await vi.advanceTimersByTimeAsync(0);
  drop();
  await vi.advanceTimersByTimeAsync(1500);
  return sending;
}

const sendIntoTheDrop = () => intoTheDrop(() => sendDraft(tabId));

/** An open conversation with the agent `said` names, and words in its box. */
async function open(said: Pick<ChatHost, 'provider'> = {}): Promise<void> {
  useChatStore.setState({ chats: {}, viewers: {} });
  replies = [];
  images = 0;
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.addImage', () => ({ id: `img-${++images}`, image: {} }))
    .answer('chat.command', () => {
      const next = replies.shift() ?? { outcome: 'done' };
      if ((next as { code?: string }).code) throw next;
      return next;
    });
  tabId = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true, ...said });
  await startDaemonTab(tabId, fake as never, { ...freshHost('h1', INSTANCE), ...said }, {});
  log = new DaemonLog();
  fake.watch.watching('main:tab').push('opened', { ...log.opened(), ...said });
  setDraftText(tabId, WORDS);
}

function close(): void {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'], now: START_MS });
  await open();
});

afterEach(() => {
  close();
  for (const { key } of toastQueue.visibleToasts) toastQueue.close(key);
  vi.useRealTimers();
});

describe('a message the connection dropped under', () => {
  it('is in the box again, said to be unsure', async () => {
    expect(await sendIntoTheDrop()).toBe('kept');
    expect(readDraft(tabId).text).toBe(WORDS);
    expect(notices()).toEqual(['unsure']);
  });

  it('is said once, however often it is sent before the connection is back', async () => {
    await sendIntoTheDrop();
    for (let again = 0; again < 2; again++) {
      replies = [DROPPED, DROPPED];
      const sending = sendDraft(tabId);
      await vi.advanceTimersByTimeAsync(1500);
      expect(await sending).toBe('kept');
    }
    expect(notices()).toEqual(['unsure']);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    await comeBack();
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
  });

  it('leaves the box once the conversation shows it, and what was typed since stays', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, `${WORDS}\nand run the tests`);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    await comeBack();
    expect(readDraft(tabId).text).toBe('and run the tests');
    expect(readDraft(tabId).unsure).toBeUndefined();
    expect(notices()).toEqual([]);
    expect(toasts()).toEqual([SENT_WITHOUT_THE_REST]);
  });

  it('leaves the box once the queue has it, whatever it shows of it', async () => {
    await sendIntoTheDrop();
    log.setQueue([{ id: 'q1', key: keys()[0] ?? '', text: 'fix', images: [], isFailed: false }]);
    await comeBack();
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
    expect(toasts()).toEqual([WAITS]);
  });

  it('leaves the box when it went on with others as one, or shows only later', async () => {
    await sendIntoTheDrop();
    log.setStatus({ state: 'replying' });
    await comeBack();
    // On its way into the terminal: nothing says yet that it did not go.
    expect(notices()).toEqual(['unsure']);
    log.at(START_MS + 4000).add('user-1', userBody(`Look here\n\n${WORDS}`));
    fake.watch.push('events', log.batch());
    expect(readDraft(tabId).text).toBe('');
  });

  describe('once the conversation is read anew, dated by the sandbox’s own clock', () => {
    const say = (words: string, ago: number) =>
      log.at(START_MS - ago).add('user-1', userBody(words));

    /** Sends it after what `said` shows, on a connection that comes back to it, dated `ago`. */
    async function readAnew(said: () => void, ago: number): Promise<void> {
      said();
      fake.watch.push('events', log.batch());
      await sendIntoTheDrop();
      log = new DaemonLog(chatRef(), 'epoch2');
      log.at(START_MS - ago).add('u-1', userBody(WORDS));
      await comeBack();
    }

    it.each([
      ['with nothing like it before', () => {}],
      ['with the same words said over a minute before', () => say(WORDS, 61_000)],
      ['with other words said just before', () => say('go on', 1000)],
    ])('is found though that clock is seconds behind, %s', async (_, said) => {
      await readAnew(said, 2000);
      expect(readDraft(tabId).text).toBe('');
      expect(toasts()).toEqual([SENT]);
    });

    it.each([
      ['the same words that showed just before it went', () => say(WORDS, 2000), 4500],
      ['any said longer before it', () => {}, 5001],
    ])('is not taken for %s', async (_, said, ago) => {
      await readAnew(said, ago);
      expect(readDraft(tabId).text).toBe(WORDS);
      expect(notices()).toEqual(['disconnected']);
      expect(toasts()).toEqual([]);
    });
  });

  it('stays when changed, and is said to have gone', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, 'fix the sign-up');
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    await comeBack();
    expect(readDraft(tabId)).toEqual({ text: 'fix the sign-up', images: [], files: [] });
    expect(notices()).toEqual([]);
    expect(toasts()).toEqual([SENT_WITHOUT_THE_REST]);
  });

  it('did not go when it is not there, and goes again under its key', async () => {
    // The same words, said before it.
    log.at(START_MS - 1).add('user-1', userBody(WORDS));
    fake.watch.push('events', log.batch());
    await sendIntoTheDrop();
    await comeBack();
    expect(readDraft(tabId).text).toBe(WORDS);
    expect(notices()).toEqual(['disconnected']);
    expect(toasts()).toEqual([]);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(new Set(keys()).size).toBe(1);
    expect(readDraft(tabId).text).toBe('');
    setDraftText(tabId, WORDS);
    await sendDraft(tabId);
    expect(new Set(keys()).size).toBe(2);
  });

  it('goes under a key of its own once anything in it changed', async () => {
    await sendIntoTheDrop();
    await comeBack();
    setDraftText(tabId, `${WORDS} first`);
    await sendDraft(tabId);
    expect(new Set(keys()).size).toBe(2);
  });

  it('keeps its key with a picture, which goes up again', async () => {
    addDraftImages(tabId, [
      { id: 'shot', ext: 'png', preview: 'blob:shot', file: new Blob(['shot']) },
    ]);
    replies = [DROPPED, DROPPED];
    const first = sendDraft(tabId);
    // Its file is read meanwhile, which no fake clock moves.
    await vi.waitFor(() => expect(keys()).toHaveLength(1));
    await vi.advanceTimersByTimeAsync(1500);
    expect(await first).toBe('kept');
    expect(await sendDraft(tabId)).toBe('sent');
    expect(images).toBe(2);
    expect(new Set(keys()).size).toBe(1);
  });

  it('counts as sent when the conversation showed it before the connection went', async () => {
    replies = [DROPPED, DROPPED];
    const sending = sendDraft(tabId);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    fake.watch.push('events', log.batch());
    await vi.advanceTimersByTimeAsync(1500);
    expect(await sending).toBe('sent');
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
  });
});

describe('a message the daemon is asked after once the connection is back', () => {
  it('leaves the box when the daemon has it, though it shows nowhere', async () => {
    setDraftText(tabId, '/compact');
    await sendIntoTheDrop();
    expect(notices()).toEqual(['unsure']);
    knows('taken');
    await comeBack();
    expect(fake.sent('chat.sendState')).toEqual([{ chat: chatRef(), key: keys()[0] }]);
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
    expect(toasts()).toEqual([SENT]);
  });

  it('did not go, a command too, when the daemon never had it', async () => {
    setDraftText(tabId, '/compact');
    await sendIntoTheDrop();
    knows('unknown');
    await comeBack();
    expect(readDraft(tabId).text).toBe('/compact');
    expect(notices()).toEqual(['disconnected']);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(new Set(keys()).size).toBe(1);
  });

  it.each<[string, () => void]>([
    ['is an older one, which does not know the question', () => {}],
    ['runs on another log than the one it went to', () => knows('unknown', 'epoch2')],
    [
      'forgot by now what it had',
      () => {
        knows('unknown');
        vi.setSystemTime(START_MS + 61 * 60 * 1000);
      },
    ],
  ])('stays unclear for a command when the daemon %s', async (_, come) => {
    setDraftText(tabId, '/compact');
    await sendIntoTheDrop();
    come();
    await comeBack();
    expect(readDraft(tabId).text).toBe('/compact');
    expect(notices()).toEqual(['unsureStill']);
    // Sent again it goes under its key, and nothing is unclear any more.
    expect(await sendDraft(tabId)).toBe('sent');
    expect(new Set(keys()).size).toBe(1);
    expect(notices()).toEqual([]);
  });

  it.each([
    ['/compact', 'unsureStill'],
    // No command of that agent's: it would show, so it did not go.
    ['/clear', 'disconnected'],
  ])('is with Codex, for %s, %s', async (typed, notice) => {
    close();
    await open({ provider: 'codex' });
    setDraftText(tabId, typed);
    await sendIntoTheDrop();
    await comeBack();
    expect(readDraft(tabId).text).toBe(typed);
    expect(notices()).toEqual([notice]);
  });

  it('did not go when the daemon cannot tell and words that open with a path show nowhere', async () => {
    setDraftText(tabId, '/tmp/build.log is full');
    await sendIntoTheDrop();
    knows('unknown', 'epoch2');
    await comeBack();
    expect(readDraft(tabId).text).toBe('/tmp/build.log is full');
    expect(notices()).toEqual(['disconnected']);
  });

  it('is said to have been taken back elsewhere, and goes as a new one', async () => {
    await sendIntoTheDrop();
    knows('withdrawn');
    await comeBack();
    expect(readDraft(tabId)).toEqual({ text: WORDS, images: [], files: [] });
    expect(notices()).toEqual(['withdrawn']);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(new Set(keys()).size).toBe(2);
  });
});

describe('the box sent again before anyone could say what became of its message', () => {
  /** Sends it on a connection that comes back within the wait for a second try. */
  async function sendAsItComesBack(): Promise<string> {
    const sending = sendDraft(tabId);
    await vi.advanceTimersByTimeAsync(700);
    fake.connect('connected');
    await vi.advanceTimersByTimeAsync(800);
    return sending;
  }

  it('does not go with something added when the daemon has the message', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, `${WORDS}\nand run the tests`);
    knows('taken');
    expect(await sendAsItComesBack()).toBe('kept');
    expect(words()).toEqual([WORDS, WORDS]);
    expect(readDraft(tabId)).toEqual({ text: 'and run the tests', images: [], files: [] });
    expect(notices()).toEqual([]);
    expect(toasts()).toEqual([SENT_WITHOUT_THE_REST]);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(words().at(-1)).toBe('and run the tests');
  });

  it('keeps words that were changed, and says that the first ones wait', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, 'fix the login page');
    knows('waiting');
    expect(await sendAsItComesBack()).toBe('kept');
    expect(readDraft(tabId).text).toBe('fix the login page');
    expect(toasts()).toEqual([WAITS_WITHOUT_THE_REST]);
  });

  it.each<SendState>(['unknown', 'withdrawn'])('goes whole when that is %s', async (state) => {
    await sendIntoTheDrop();
    setDraftText(tabId, `${WORDS} first`);
    knows(state);
    expect(await sendAsItComesBack()).toBe('sent');
    expect(words().at(-1)).toBe(`${WORDS} first`);
    expect(new Set(keys()).size).toBe(2);
  });

  it('is gone as it was when the daemon has it, and is not sent once more', async () => {
    await sendIntoTheDrop();
    knows('waiting');
    expect(await sendAsItComesBack()).toBe('queued');
    expect(words()).toEqual([WORDS, WORDS]);
    expect(readDraft(tabId).text).toBe('');
  });

  it('goes as a new one when it was taken back elsewhere', async () => {
    await sendIntoTheDrop();
    knows('withdrawn');
    expect(await sendAsItComesBack()).toBe('sent');
    expect(new Set(keys()).size).toBe(2);
  });

  it('waits in the box while there is no connection, said once', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, `${WORDS}\nand run the tests`);
    const sending = sendDraft(tabId);
    await vi.advanceTimersByTimeAsync(1500);
    expect(await sending).toBe('kept');
    expect(readDraft(tabId).text).toBe(`${WORDS}\nand run the tests`);
    expect(notices()).toEqual(['unsure']);
    expect(words()).toEqual([WORDS, WORDS]);
  });

  it('waits for the conversation to show how it stands when the daemon cannot tell', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, `${WORDS}\nand run the tests`);
    knows('unknown', 'epoch2');
    expect(await sendAsItComesBack()).toBe('kept');
    expect(words()).toEqual([WORDS, WORDS]);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    fake.watch.watching('main:tab').push('opened', log.opened());
    expect(readDraft(tabId).text).toBe('and run the tests');
    expect(toasts()).toEqual([SENT_WITHOUT_THE_REST]);
  });
});

describe('what a button sent as the connection dropped', () => {
  const press = (sent: string) => sendMessage(tabId, sent, []);

  it('is said to be unsure, and the box is left alone', async () => {
    expect(await intoTheDrop(() => press('go on'))).toBe(false);
    expect(readDraft(tabId)).toEqual({ text: WORDS, images: [], files: [] });
    expect(notices()).toEqual(['unsurePress']);
  });

  it.each<[SendState, string, string[]]>([
    ['taken', 'go on', []],
    ['waiting', 'go on', []],
    ['withdrawn', 'go on', []],
    ['unknown', 'go on', ['pressAgain']],
    ['unknown', '/tasks', ['pressAgain']],
  ])('is settled once the connection is back: %s, %s', async (state, sent, said) => {
    await intoTheDrop(() => press(sent));
    knows(state);
    await comeBack();
    expect(notices()).toEqual(said);
  });

  it('is looked for in the conversation when the daemon cannot tell', async () => {
    await intoTheDrop(() => press('go on'));
    log.at(START_MS + 200).add('user-1', userBody('go on'));
    await comeBack();
    expect(notices()).toEqual([]);
    await intoTheDrop(() => press('go on'));
    await comeBack();
    expect(notices()).toEqual(['pressAgain']);
    await intoTheDrop(() => press('/tasks'));
    await comeBack();
    expect(notices()).toEqual(['pressAgain', 'unsureStill']);
    expect(await press('/tasks')).toBe(true);
    expect(notices()).toEqual(['pressAgain']);
    expect(new Set(keys().slice(-3)).size).toBe(1);
  });

  it('is not sent twice when it is pressed again', async () => {
    await intoTheDrop(() => press('go on'));
    const again = press('go on');
    await vi.advanceTimersByTimeAsync(1500);
    expect(await again).toBe(false);
    expect(notices()).toEqual(['unsurePress']);
    const sent = keys().length;
    knows('taken');
    const last = press('go on');
    await comeBack();
    await vi.advanceTimersByTimeAsync(1500);
    expect(await last).toBe(true);
    expect(keys()).toHaveLength(sent);
    expect(notices()).toEqual([]);
  });

  it.each<SendState>(['unknown', 'withdrawn'])(
    'goes once, however often it is pressed until it has gone: %s',
    async (state) => {
      await intoTheDrop(() => press('/config'));
      const sent = keys().length;
      knows(state);
      let take = () => {};
      const taken = new Promise<unknown>((resolve) => {
        take = () => resolve({ outcome: 'done' });
      });
      replies = [taken];
      // While the daemon is asked after it, and while it goes.
      const presses = [press('/config'), press('/config')];
      await comeBack();
      presses.push(press('/config'));
      take();
      expect(await Promise.all(presses)).toEqual([true, true, true]);
      expect(keys()).toHaveLength(sent + 1);
      expect(notices()).toEqual([]);
      // Once that is over, the next press is another.
      expect(await press('/config')).toBe(true);
      expect(keys()).toHaveLength(sent + 2);
    },
  );

  it('goes under its key again when the daemon never had it', async () => {
    await intoTheDrop(() => press('go on'));
    knows('unknown');
    const again = press('go on');
    // The conversation opens again meanwhile: nothing says that it did not go.
    await comeBack();
    await vi.advanceTimersByTimeAsync(1500);
    expect(await again).toBe(true);
    expect(new Set(keys()).size).toBe(1);
    expect(notices()).toEqual([]);
  });
});

describe('a message that surely did not go', () => {
  it('is said to be unsent when there was no connection to begin with', async () => {
    fake.connect('reconnecting');
    expect(await sendIntoTheDrop()).toBe('kept');
    expect(readDraft(tabId)).toEqual({ text: WORDS, images: [], files: [] });
    expect(notices()).toEqual(['disconnected']);
  });

  it('is what the daemon says of it once asked again', async () => {
    replies = [DROPPED, { code: 'busy', message: 'no', params: { reason: 'switching' } }];
    const sending = sendDraft(tabId);
    await vi.advanceTimersByTimeAsync(1500);
    expect(await sending).toBe('kept');
    expect(readDraft(tabId).unsure).toBeUndefined();
    expect(notices()).toEqual(['switching']);
  });
});

describe('a message taken back as the connection dropped', () => {
  const TYPED = 'and run the tests';
  const waiting = (id: string, text: string, images: ChatImage[] = []): QueuedMessage => ({
    id,
    key: `key-${id}`,
    text,
    images,
    isFailed: false,
  });

  /** `press` asks for all that waits, on a connection that drops under it; `answer` is next. */
  async function pressIntoTheDrop(
    answer: unknown,
    press: () => void = () => takeBack(tabId, 'q1'),
    queue = [waiting('q1', WORDS)],
  ): Promise<void> {
    setDraftText(tabId, TYPED);
    log.setQueue(queue);
    fake.watch.push('events', log.batch());
    replies = [...queue, ...queue].map(() => DROPPED);
    press();
    await vi.advanceTimersByTimeAsync(0);
    fake.connect('reconnecting');
    await vi.advanceTimersByTimeAsync(1500);
    expect(readDraft(tabId).text).toBe(TYPED);
    replies = queue.map(() => answer);
  }

  async function takeBackIntoTheDrop(answer: unknown, text = WORDS): Promise<void> {
    await pressIntoTheDrop(answer, undefined, [waiting('q1', text)]);
    fake.connect('connected');
    await vi.advanceTimersByTimeAsync(0);
    expect(new Set(keys()).size).toBe(1);
  }

  it('is in the box once the daemon was asked again', async () => {
    await takeBackIntoTheDrop({ outcome: 'withdrawn', text: WORDS, images: [] });
    expect(readDraft(tabId).text).toBe(`${WORDS}\n${TYPED}`);
    expect(chat()?.waiting).toEqual([]);
  });

  it('is in the list again when the daemon would not let it go', async () => {
    await takeBackIntoTheDrop({ code: 'not_found', message: 'gone' });
    expect(readDraft(tabId).text).toBe(TYPED);
    expect(chat()?.waiting).toHaveLength(1);
  });

  it('is in the box as the list showed it when the daemon knows only that it left', async () => {
    await takeBackIntoTheDrop({ outcome: 'done' });
    expect(readDraft(tabId).text).toBe(`${WORDS}\n${TYPED}`);
    expect(chat()?.waiting).toEqual([]);
    expect(toasts()).toEqual([]);
  });

  it('is said to be back as its start alone when the list showed no more of it', async () => {
    const start = '字'.repeat(MAX_QUEUE_PREVIEW_CHARS);
    await takeBackIntoTheDrop({ outcome: 'done' }, start);
    expect(readDraft(tabId).text).toBe(`${start}\n${TYPED}`);
    expect(toasts()).toEqual(['只取回了這則訊息開頭的 2000 個字，後面的沒能取回。']);
  });

  describe('since the daemon stopped', () => {
    const GONE = { code: 'not_found', message: 'gone' };

    /** The daemon is back and runs nothing: the conversation is over in the tab. */
    async function stopUnderIt(press?: () => void, queue?: QueuedMessage[]): Promise<void> {
      await pressIntoTheDrop(GONE, press, queue);
      fake.watch.end(DROPPED as never);
      fake.connect('connected');
      await vi.advanceTimersByTimeAsync(0);
      fake.watch.end(GONE as never);
      expect(readDraft(tabId).text).toBe(TYPED);
    }

    /** The person goes on with it in the tab, with what the daemon kept of its queue. */
    async function goOn(queue: QueuedMessage[] = [], status = IDLE): Promise<void> {
      await startDaemonTab(tabId, fake as never, freshHost('h2', INSTANCE), { resume: SESSION });
      log = new DaemonLog(chatRef(), 'epoch2');
      log.queue = queue;
      log.status = status;
      fake.watch.watching('main:tab').push('opened', log.opened());
      await vi.advanceTimersByTimeAsync(0);
    }

    it.each<SendState>(['withdrawn', 'unknown'])(
      'is in the box once the conversation goes on: %s',
      async (state) => {
        await stopUnderIt();
        knows(state, 'epoch2');
        await goOn();
        expect(fake.sent('chat.sendState')).toEqual([{ chat: chatRef(), key: 'key-q1' }]);
        expect(readDraft(tabId).text).toBe(`${WORDS}\n${TYPED}`);
        // Opened once more, it does not come back twice.
        await comeBack();
        expect(fake.sent('chat.sendState')).toHaveLength(1);
        expect(readDraft(tabId).text).toBe(`${WORDS}\n${TYPED}`);
      },
    );

    it('comes back in order with the others taken back with it', async () => {
      const both = [waiting('q1', 'first'), waiting('q2', 'second')];
      await stopUnderIt(() => takeBackAll(tabId), both);
      knows('withdrawn', 'epoch2');
      await goOn();
      expect(readDraft(tabId).text).toBe(`first\nsecond\n${TYPED}`);
    });

    it('comes back with the pictures this window sent, though the daemon has them no more', async () => {
      const file = new Blob(['png-bytes'], { type: 'image/png' });
      addDraftImages(tabId, [{ id: 'local', ext: 'png', preview: 'blob:local', file }]);
      await sendDraft(tabId);
      const picture: ChatImage = { id: 'img-1', mediaType: 'image/png', bytes: 9 };
      await stopUnderIt(undefined, [waiting('q1', WORDS, [picture])]);
      knows('withdrawn', 'epoch2');
      await goOn();
      const { text, images } = readDraft(tabId);
      expect(text).toBe(`${WORDS}\n${TYPED}`);
      expect(images.map((image) => image.file)).toEqual([file]);
      expect(toasts()).toEqual([]);
    });

    it.each<[SendState, QueuedMessage[]]>([
      ['waiting', [waiting('q1', WORDS)]],
      ['taken', []],
    ])('is left where it is when the daemon has it: %s', async (state, queue) => {
      await stopUnderIt();
      knows(state, 'epoch2');
      await goOn(queue);
      expect(readDraft(tabId).text).toBe(TYPED);
      expect(chat()?.waiting).toHaveLength(queue.length);
    });

    it('stays out of the box when it was deleted', async () => {
      await stopUnderIt(() => discard(tabId, 'q1'));
      knows('withdrawn', 'epoch2');
      await goOn();
      expect(readDraft(tabId).text).toBe(TYPED);
    });

    it('waits for a turn that is about to begin, which may be its own', async () => {
      await stopUnderIt();
      knows('unknown', 'epoch2');
      await goOn([], { ...IDLE, state: 'replying' });
      expect(readDraft(tabId).text).toBe(TYPED);
      log.add('user-1', userBody('what the phone said'));
      log.setStatus({ turnStartedAt: new Date().toISOString() });
      fake.watch.push('events', log.batch());
      await vi.advanceTimersByTimeAsync(0);
      expect(readDraft(tabId).text).toBe(`${WORDS}\n${TYPED}`);
    });

    it('is asked after again when nobody could say yet', async () => {
      await stopUnderIt();
      fake.answer('chat.sendState', () => {
        throw DROPPED;
      });
      await goOn();
      await vi.advanceTimersByTimeAsync(1500);
      expect(readDraft(tabId).text).toBe(TYPED);
      knows('withdrawn', 'epoch2');
      await comeBack();
      expect(readDraft(tabId).text).toBe(`${WORDS}\n${TYPED}`);
    });
  });
});
