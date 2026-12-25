// A tab's conversation with Codex: what its start asks for, the stand-in it goes by until Codex
// names it, and that nothing ever leads to a terminal, which it does not have.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { currentTabRecord } from '@/features/terminal/tabRecord';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost, ChatRef, Provider } from '@/ipc/types';
import { rememberChoice } from '../chatActions';
import { useChatStore } from '../chatStore';
import { forgetChat, launchEffort, noteFolder } from '../chatTabs';
import { forgetFolderPrefs, readFolderPrefs, rememberFolderPrefs } from '../prefs/folderPrefs';
import { LIVES_ON_MS } from '../stopped/endConversation';
import { isChatOver, isChatShown } from '../stopped/endedChat';
import { keepLink, useSubSessionStore } from '../subSession/subSessionStore';
import { showPane } from './daemonChat';
import { linkOf } from './daemonLink';
import { startDaemonTab, watchDaemonHost } from './daemonStart';
import { FakeChatClient, freshHost, HELLO } from './daemonTestKit';
import { CONTROLS, chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { userBody } from './fixtures/messages';

const sizeOf = vi.hoisted(() => vi.fn(() => ({ cols: 132, rows: 41 })));
vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: sizeOf,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const STAND_IN = chatRef('aaaaaaaa-2222-4333-8444-555555555555');
const NAMED = chatRef('bbbbbbbb-2222-4333-8444-555555555555');
const RENAMED = chatRef('cccccccc-2222-4333-8444-555555555555');
const PARENT = 'dddddddd-2222-4333-8444-555555555555';

let tabId = '';
let fake: FakeChatClient;

const chat = () => useChatStore.getState().chats[tabId];
const tab = () => useTerminalStore.getState().tabs[tabId] as TerminalTab;
const started = () => fake.sent('chat.start')[0] as Record<string, unknown>;

type Options = Parameters<ReturnType<typeof useTerminalStore.getState>['openTab']>[3];

/** Opens a tab with `provider` and starts its conversation, which the daemon calls `answered`. */
async function start(provider: Provider, options: Options = {}, answered = STAND_IN) {
  fake.answer('chat.start', () => ({ chat: answered, host: 'h1' }));
  tabId = useTerminalStore
    .getState()
    .openTab(4, 'claude', '/work', { chat: true, provider, ...options });
  const host: ChatHost = { ...freshHost('h1', INSTANCE), provider };
  await startDaemonTab(tabId, fake as never, host, tab());
}

/** Its first start failed: the daemon starts it again as it first was, and calls it `answered`. */
async function startAgain(answered: ChatRef) {
  fake.answer('chat.start', () => ({ chat: answered, host: 'h2' }));
  const host: ChatHost = { ...freshHost('h2', INSTANCE), provider: 'codex' };
  const launch = { resume: STAND_IN.session, isUnspoken: true };
  await startDaemonTab(tabId, fake as never, host, launch);
}

/** The daemon opens the conversation, with `words` said in it. */
function opens(ref: ChatRef, ...words: string[]) {
  const log = new DaemonLog(ref);
  log.setControls({ mode: 'default', modes: ['default', 'acceptEdits', 'bypass'] });
  words.forEach((text, index) => {
    log.add(`user-${index}`, userBody(text));
  });
  fake.watch.watching('main:tab').push('opened', log.opened());
  return log;
}

function names(previous: ChatRef, next: ChatRef, ...words: string[]) {
  fake.watch.push('followed', { previous, chat: next });
  return opens(next, ...words);
}

/** The app went and came back: the tab is as its record says, in the host that went on as `ref`. */
async function comesBack(ref: ChatRef) {
  const { tabs, closeAll, restoreTabs } = useTerminalStore.getState();
  const before = tabs[tabId] as TerminalTab;
  const kept = JSON.parse(JSON.stringify(currentTabRecord(tabId)));
  forgetChat(tabId);
  releaseChatHost(tabId);
  closeAll();
  const { resume: _held, standIn: _known, ...rest } = before;
  restoreTabs(4, [{ ...rest, ...kept }], tabId);
  const host: ChatHost = {
    ...freshHost('h1', INSTANCE),
    provider: 'codex',
    engine: 'daemon',
    chat: ref,
  };
  holdChatHost(tabId, host, fake as never);
  await watchDaemonHost(tabId, fake as never, host);
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  useChatStore.setState({ chats: {}, viewers: {} });
  sizeOf.mockClear();
  fake = new FakeChatClient()
    .answer('chat.hello', () => ({ ...HELLO, capabilities: [...HELLO.capabilities, 'codex'] }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'done' }))
    .answer('codex.models', () => ({
      instance: INSTANCE,
      defaultModel: 'gpt-5.5',
      models: [{ id: 'gpt-5.5', label: 'GPT-5.5', efforts: ['low', 'medium', 'high'] }],
    }))
    .answer('claude.models', () => ({
      instance: INSTANCE,
      engine: 'cli',
      models: CONTROLS.models,
      defaultModel: 'opus',
    }));
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeAll();
  forgetFolderPrefs();
});

describe('starting a conversation with Codex', () => {
  it('says whom it is with, and asks for nothing that is Claude’s alone', async () => {
    await start('codex', { engine: 'desktop' });
    expect(started()).toEqual({
      instance: INSTANCE,
      folder: '/work',
      host: 'h1',
      key: expect.stringMatching(/^start-/),
      provider: 'codex',
    });
    expect(sizeOf).not.toHaveBeenCalled();
    expect(chatHostOf(tabId)).toMatchObject({ engine: 'daemon', provider: 'codex' });
  });

  it('goes on in the mode and at the effort last chosen for Codex there, not Claude’s', async () => {
    rememberFolderPrefs(INSTANCE, '/work', { mode: 'auto', effort: 'low' });
    rememberFolderPrefs(INSTANCE, '/work', { mode: 'acceptEdits', effort: 'max' }, 'codex');
    await start('codex');
    expect(started()).toMatchObject({ mode: 'acceptEdits', effort: 'high' });
    expect(fake.sent('claude.models')).toEqual([]);
    expect(launchEffort('a tab with Claude', INSTANCE, '/work', undefined)).toBe('low');
  });

  it('starts on the model last picked for Codex there, as long as it is offered', async () => {
    rememberFolderPrefs(INSTANCE, '/work', { model: 'gpt-5.5' }, 'codex');
    await start('codex');
    expect(started()).toMatchObject({ model: 'gpt-5.5' });
  });

  it.each<[string, string, Options, ChatRef]>([
    ['it is no longer offered', 'gpt-5', {}, STAND_IN],
    ['one is taken up, which has its own', 'gpt-5.5', { resume: NAMED.session }, NAMED],
  ])('leaves that model out where %s', async (_why, model, options, answered) => {
    rememberFolderPrefs(INSTANCE, '/work', { model }, 'codex');
    await start('codex', options, answered);
    expect(started()).not.toHaveProperty('model');
  });

  it('names no model for Claude, whose Claude Code keeps the last one picked', async () => {
    rememberFolderPrefs(INSTANCE, '/work', { model: 'opus' });
    await start('claude');
    expect(started()).not.toHaveProperty('model');
  });

  it('leaves a start of Claude’s as it was', async () => {
    rememberFolderPrefs(INSTANCE, '/work', { mode: 'acceptEdits', effort: 'low' }, 'codex');
    await start('claude');
    expect(started()).toEqual({
      instance: INSTANCE,
      folder: '/work',
      host: 'h1',
      key: expect.stringMatching(/^start-/),
      effort: 'xhigh',
      size: { cols: 132, rows: 41 },
    });
  });

  it('keeps the effort the person picks for Codex apart from Claude’s', async () => {
    await start('codex');
    noteFolder(tabId, INSTANCE, '/work');
    rememberChoice(tabId, { effort: 'low' });
    expect(readFolderPrefs(INSTANCE, '/work', 'codex').effort).toBe('low');
    expect(readFolderPrefs(INSTANCE, '/work').effort).toBeNull();
  });
});

describe('the name of a conversation with Codex', () => {
  it('is a stand-in until Codex gives one, and never one to take up again', async () => {
    await start('codex');
    expect(linkOf(tabId)).toMatchObject({ chat: STAND_IN, standIn: STAND_IN });
    opens(STAND_IN, 'hello');
    expect(tab().resume).toBeUndefined();
    names(STAND_IN, NAMED, 'hello');
    expect(linkOf(tabId)).toMatchObject({ chat: NAMED, standIn: null });
    expect(chat()?.sessionId).toBe(NAMED.session);
    expect(tab().resume).toBe(NAMED.session);
  });

  it('may change while nothing was said in it, and is the last one once something was', async () => {
    await start('codex');
    opens(STAND_IN);
    names(STAND_IN, NAMED);
    expect(tab().resume).toBeUndefined();
    names(NAMED, RENAMED, 'hello');
    expect(linkOf(tabId)?.chat).toEqual(RENAMED);
    expect(tab().resume).toBe(RENAMED.session);
  });

  it.each([
    ['before the app went', true],
    ['while the app was away', false],
  ])(
    'is the one to take up again when it was given %s, nothing said yet',
    async (_when, isSeen) => {
      await start('codex');
      opens(STAND_IN);
      expect(tab().standIn).toBe(STAND_IN.session);
      if (isSeen) names(STAND_IN, NAMED);
      expect(tab().resume).toBeUndefined();
      await comesBack(NAMED);
      expect(linkOf(tabId)).toMatchObject({ chat: NAMED, standIn: null });
      const log = opens(NAMED);
      expect(tab().standIn).toBeUndefined();
      log.add('user-later', userBody('hello'));
      fake.watch.push('events', log.batch());
      expect(tab().resume).toBe(NAMED.session);
    },
  );

  it('is still a stand-in after the app came back when Codex gave none yet', async () => {
    await start('codex');
    opens(STAND_IN);
    await comesBack(STAND_IN);
    expect(linkOf(tabId)).toMatchObject({ chat: STAND_IN, standIn: STAND_IN });
    opens(STAND_IN, 'hello');
    expect(tab().resume).toBeUndefined();
    names(STAND_IN, NAMED, 'hello');
    expect(tab().resume).toBe(NAMED.session);
  });

  it.each([
    ['the same stand-in', STAND_IN],
    ['the name it got meanwhile', NAMED],
  ])('is what its parent finds it by when it was started twice, by %s', async (_, answered) => {
    const link = { parent: PARENT, title: 'Fix login', at: 1 };
    useSubSessionStore.setState({ links: {}, titles: {} });
    await start('codex');
    keepLink(STAND_IN.session, link);
    opens(STAND_IN);
    await startAgain(answered);
    const isUnnamed = answered === STAND_IN;
    expect(linkOf(tabId)).toMatchObject({ chat: answered, standIn: isUnnamed ? STAND_IN : null });
    opens(answered);
    expect(tab().resume).toBeUndefined();
    if (isUnnamed) names(STAND_IN, NAMED, 'hello');
    else opens(NAMED, 'hello');
    expect(tab().resume).toBe(NAMED.session);
    expect(tab().standIn).toBeUndefined();
    expect(useSubSessionStore.getState().links).toEqual({ [NAMED.session]: link });
  });

  it('is there from the start in one taken up again', async () => {
    await start('codex', { resume: NAMED.session }, NAMED);
    expect(started()).toMatchObject({
      provider: 'codex',
      resume: { session: NAMED.session, isFork: false },
    });
    expect(linkOf(tabId)).toMatchObject({ chat: NAMED, standIn: null });
  });
});

describe('a conversation without a terminal', () => {
  const isOver = () => isChatOver(tab(), chat());
  const isShown = () => isChatShown(tab(), chat());

  it.each<[Provider, 'chat' | 'terminal']>([
    ['codex', 'chat'],
    ['claude', 'terminal'],
  ])('with %s shows its %s when the terminal is asked for', async (provider, shown) => {
    await start(provider);
    opens(STAND_IN, 'hello');
    showPane(tabId, 'terminal');
    expect(chat()?.pane).toBe(shown);
  });

  it('shows its chat from the first moment on', async () => {
    await start('codex');
    expect(chat()).toMatchObject({ phase: 'starting', pane: 'chat' });
  });

  it.each([
    ['with something said in it', ['hello']],
    ['while nothing was said in it', []],
  ])('is over when it can no longer be followed, %s, and shows no terminal', async (_how, said) => {
    await start('codex');
    useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
    const log = opens(STAND_IN, ...said);
    log.ended('failed');
    fake.watch.push('events', log.batch());
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'chat' });
    expect(isShown()).toBe(true);
    vi.advanceTimersByTime(LIVES_ON_MS);
    expect(tab().phase).toBe('exited');
    expect(isShown()).toBe(true);
    expect(isOver()).toBe(true);
  });

  it('is over with its host, whichever of the two is heard first', async () => {
    await start('codex');
    const log = opens(STAND_IN, 'hello');
    useTerminalStore.getState().updateTab(tabId, { phase: 'exited' });
    log.ended('exited');
    fake.watch.push('events', log.batch());
    vi.advanceTimersByTime(LIVES_ON_MS * 5);
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'chat' });
    expect(isShown()).toBe(true);
    expect(isOver()).toBe(true);
  });
});
