// Test support for sub-sessions: chat tabs on the daemon's engine, played by hand. A stand-in for
// the daemon starts each tab's conversation, takes what the app sends as a message typed into it,
// and lets the test play Claude and the daemon's sub-session rules: a start card that waits, or
// that the daemon decides at once; on Start, the sub-session started in a host of the daemon's
// own with its brief typed in; a report passed back. Each test file mocks the terminal registry,
// since a mock is the file's own. Only tests import this.
import { expect, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import type { ChatControls, ItemBody, QueuedMessage } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { ChatRef, Provider } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { sendMessage } from '../composerSend';
import { saidProvider } from '../provider';
import { joinRunningHost, runningHostOf } from '../viewer/daemonJoin';
import { type DaemonLaunch, startDaemonTab } from '../viewer/daemonStart';
import { FakeChatClient, type FakeWatch, freshHost } from '../viewer/daemonTestKit';
import { DaemonLog, INSTANCE, iso, START_MS } from '../viewer/fixtures/daemonLog';
import { DESKTOP } from '../viewer/fixtures/desktopFrame';
import { forgetStarts } from './subSessionAdopt';
import type { Refusal } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';
import {
  answeredCard,
  askOf,
  chat,
  pass,
  type StartInput,
  type SubSessionAsk,
  settle,
  standInHosts,
  terminal,
} from './subSessionTestParts';
import { taskMessage } from './taskBrief';

export const SLOT = 1;
export const CWD = '/Users/me/Developer/app';

interface StartParams {
  host?: string;
  mode?: string;
  effort?: string;
  parent?: string;
  resume?: { session: string; isFork: boolean };
}

/** One conversation the stand-in runs, by its session. */
interface Played {
  chat: ChatRef;
  log: DaemonLog;
  items: number;
}

/** A stand-in daemon and the account's tabs on it, set up before each test and taken down after. */
export function playSubSessions() {
  let client: FakeChatClient;
  const sessions = new Map<string, Played>();
  const starts: StartParams[] = [];
  /** The hosts the stand-in made for sub-sessions it started. */
  const hosts = standInHosts();
  let hostCount = 0;
  let cardCount = 0;
  /** Starts pressed that the stand-in decides only when told, by card; null decides at once. */
  let held: Map<string, Played> | null = null;
  /** What `chat.ask` answers a kind of question with. */
  const asks = new Map<string, readonly object[]>();
  /** The background each start card's brief goes with, by card. */
  const contexts = new Map<string, string>();

  const playedOf = (session: string): Played => {
    const known = sessions.get(session);
    if (known) return known;
    const ref = { instance: INSTANCE, session };
    const played = { chat: ref, log: new DaemonLog(ref), items: 0 };
    sessions.set(session, played);
    return played;
  };
  /** The watch each session's events go to: the one opened on it, or followed to it. */
  const followed = new Map<string, FakeWatch>();
  const watchOf = (session: string): FakeWatch | undefined => {
    const known = followed.get(session);
    if (known && !known.isClosed) return known;
    return client.watches.findLast(
      (watch) => !watch.isClosed && watch.params.chat.session === session,
    );
  };
  const onTab = (tabId: string): Played => {
    const session = useChatStore.getState().chats[tabId]?.sessionId;
    const played = session ? sessions.get(session) : undefined;
    if (!played) throw new Error(`no conversation runs in ${tabId}`);
    return played;
  };
  const push = (played: Played) => {
    const batch = played.log.batch();
    if (batch.events.length > 0) watchOf(played.chat.session)?.push('events', batch);
  };
  const isRunning = (played: Played) => played.log.status.state !== 'idle';

  /** A message reaches the CLI's box: it starts a turn. */
  function typed(played: Played, text: string, extra: Partial<ItemBody> = {}): void {
    played.items += 1;
    const body = { kind: 'user', text, images: [], fromQueue: false, ...extra } as ItemBody;
    played.log.add(`user-${played.items}`, body);
    played.log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    push(played);
  }

  function endTurnOf(played: Played, reply: string, reason: 'done' | 'stopped' = 'done'): void {
    played.items += 1;
    if (reply !== '') {
      played.log.add(`reply-${played.items}`, {
        kind: 'assistant',
        text: reply,
        isStreaming: false,
      });
    }
    played.log.add(`turn-end-${played.items}`, { kind: 'turnEnd', reason, files: [] });
    played.log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    push(played);
    // What waited goes as the next turn, in one message.
    const queued = played.log.queue;
    if (queued.length === 0) return;
    played.log.setQueue([]);
    typed(played, queued.map((entry) => entry.text).join('\n'));
  }

  /** The card is answered: started in a host of its own with its brief, or not, and why. */
  function decide(played: Played, card: string, refusal: Refusal | null, isStarted: boolean) {
    const body = played.log.item(card).body;
    if (body.kind !== 'card' || body.ask.kind !== 'subSession') throw new Error(`no card ${card}`);
    const ask: SubSessionAsk = { ...body.ask };
    if (isStarted && refusal === null) {
      const child = playedOf(crypto.randomUUID());
      child.log.controls = played.log.controls;
      const { title, prompt } = ask;
      typed(child, taskMessage({ title, prompt, context: contexts.get(card) ?? '' }, 'Main'));
      hosts.make(child.chat, ask.folder ?? CWD, ask.provider);
      ask.session = child.chat.session;
    } else if (refusal !== null) {
      ask.refusal = refusal;
    }
    played.log.change(card, () => answeredCard(ask, isStarted));
    push(played);
  }

  function command(params: unknown): unknown {
    const {
      chat: ref,
      key,
      action,
    } = params as {
      chat: ChatRef;
      key: string;
      action: { kind: string; [field: string]: unknown };
    };
    const played = playedOf(ref.session);
    if (action.kind === 'send') {
      const text = String(action.text);
      if (!isRunning(played)) {
        typed(played, text);
        return { outcome: 'done' };
      }
      if (played.log.queue.length >= 20) {
        throw new DaemonError({ code: 'busy', message: 'full', params: { reason: 'queueFull' } });
      }
      const entry: QueuedMessage = { id: key, key, text, images: [], isFailed: false };
      played.log.setQueue([...played.log.queue, entry]);
      push(played);
      return { outcome: 'queued', position: played.log.queue.length };
    }
    if (action.kind === 'answer') {
      const answer = action.answer as { kind: string; isStarted?: boolean };
      const card = String(action.card);
      if (answer.kind === 'subSession' && answer.isStarted && held) held.set(card, played);
      else if (answer.kind === 'subSession') decide(played, card, null, answer.isStarted === true);
    }
    if (action.kind === 'stop' && isRunning(played)) endTurnOf(played, '', 'stopped');
    return { outcome: 'done' };
  }

  function newClient(): FakeChatClient {
    return hosts
      .serve(new FakeChatClient())
      .answer('chat.start', (params) => {
        const start = params as StartParams;
        starts.push(start);
        const isTakenUp = start.resume !== undefined && !start.resume.isFork;
        const session = isTakenUp ? (start.resume?.session ?? '') : crypto.randomUUID();
        const played = playedOf(session);
        if (!isTakenUp) {
          played.log.controls = {
            ...played.log.controls,
            mode: (start.mode ?? 'default') as never,
            ...(start.effort ? { effort: start.effort } : {}),
          };
        }
        return { chat: played.chat, host: start.host };
      })
      .answer('chat.command', command)
      .answer('chat.ask', (params) => {
        const { question } = params as { question: { type: string } };
        return { replies: asks.get(question.type) ?? [] };
      })
      .answer('chat.seen', () => null);
  }

  /** The tab's watch opens on the conversation, and its terminal is up. */
  async function open(tabId: string, played: Played): Promise<void> {
    terminal().updateTab(tabId, { phase: 'ready' });
    const watch = watchOf(played.chat.session);
    if (!watch) throw new Error(`no watch for ${tabId}`);
    const said = saidProvider(terminal().tabs[tabId]?.provider);
    watch.watching(`main:${tabId}`).push('opened', { ...played.log.opened(), ...said });
    watch.push('desktop', { ...DESKTOP, chat: played.chat });
    await pass(100);
  }

  /**
   * The tab's conversation starts on the stand-in, as its terminal pane would start it: one the
   * daemon runs already is joined in its host, as `chatStart.ts` joins it.
   */
  async function connect(tabId: string, launch: DaemonLaunch = {}): Promise<void> {
    const tab = terminal().tabs[tabId];
    if (!tab) throw new Error(`no tab ${tabId}`);
    const resume = launch.resume ?? tab.resume;
    const running = resume ? await settle(runningHostOf(client as never, resume, INSTANCE)) : null;
    if (running && resume) {
      await settle(joinRunningHost(tabId, client as never, running));
      await open(tabId, playedOf(resume));
      return;
    }
    hostCount += 1;
    const said = saidProvider(tab.provider);
    const host = { ...freshHost(`host-${hostCount}`, INSTANCE, tab.cwd), ...said };
    const started = await settle(
      startDaemonTab(tabId, client as never, host, {
        ...(tab.resume ? { resume: tab.resume } : {}),
        ...(tab.fork ? { fork: true } : {}),
        ...(tab.worktree ? { worktree: tab.worktree } : {}),
        ...launch,
      }),
    );
    expect(started).toBe(true);
    const session = useChatStore.getState().viewers[tabId]?.viewer.chat.session ?? '';
    await open(tabId, playedOf(session));
  }

  return {
    connect,
    /** What each `chat.start` asked, in order. */
    starts,

    async openParent(
      mode?: 'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypass',
      provider?: Provider,
    ) {
      const tabId = terminal().openTab(SLOT, 'claude', CWD, {
        chat: true,
        ...saidProvider(provider),
        ...(mode ? { mode } : {}),
      });
      await connect(tabId);
      return tabId;
    },

    /** The person sends `text` from the message box. */
    async say(tabId: string, text: string): Promise<void> {
      expect(await settle(sendMessage(tabId, text, []))).toBe(true);
      await pass(100);
    },

    /** Claude replies and ends its turn. */
    async endTurn(tabId: string, reply = 'Done.'): Promise<void> {
      endTurnOf(onTab(tabId), reply);
      await pass(100);
    },

    /** Claude answers whatever came in, until the conversation is idle. */
    async idle(tabId: string): Promise<void> {
      for (let round = 0; round < 10; round += 1) {
        await pass(1000);
        if (!chat(tabId).isRunning) return;
        endTurnOf(onTab(tabId), 'Noted.');
      }
      throw new Error(`${tabId} never went idle`);
    },

    /**
     * Claude asks to start a sub-session (`start_session`): its card, which waits for the person
     * unless the daemon decides at once, starting one the person asked for or refusing one.
     */
    /** From now on a Start waits for `decideStart`, as while the daemon starts the sub-session. */
    holdStarts(): void {
      held = new Map();
    },

    /** The daemon is done with a Start it held: started, or refused for `refusal`. */
    async decideStart(card: string, refusal?: Refusal): Promise<void> {
      const played = held?.get(card);
      if (!played) throw new Error(`no start held for ${card}`);
      held?.delete(card);
      decide(played, card, refusal ?? null, true);
      await pass(100);
    },

    async askStart(tabId: string, input: StartInput, refusal?: Refusal): Promise<string> {
      const played = onTab(tabId);
      cardCount += 1;
      const card = `request-r${cardCount}`;
      contexts.set(card, input.context ?? '');
      played.log.add(card, { kind: 'card', ask: askOf(input), state: { state: 'pending' } });
      if (refusal) decide(played, card, refusal, false);
      else if (input.isAsked) decide(played, card, null, true);
      else push(played);
      await pass(100);
      return card;
    },

    /** The daemon passes a sub-session's report on to its parent, as a message of its own. */
    async report(tabId: string, text: string): Promise<void> {
      typed(onTab(tabId), text, { isReport: true } as Partial<ItemBody>);
      await pass(100);
    },

    /** How the app answered the tab's cards, in order. */
    answers(tabId: string): unknown[] {
      const session = onTab(tabId).chat.session;
      return client.sent('chat.command').flatMap((params) => {
        const { chat: ref, action } = params as { chat: ChatRef; action: { kind: string } };
        return ref.session === session && action.kind === 'answer' ? [action] : [];
      });
    },

    /** The tab closes, and the app ends its host with it. */
    close(tabId: string): void {
      const session =
        useChatStore.getState().chats[tabId]?.sessionId ?? terminal().tabs[tabId]?.resume;
      forgetChat(tabId);
      releaseChatHost(tabId);
      terminal().closeTab(tabId);
      if (session) hosts.ended(session);
    },

    /** The watch opens again on what the tab's conversation holds, as after a reconnect. */
    async reopen(tabId: string): Promise<void> {
      await open(tabId, onTab(tabId));
    },

    /** What the bridge answers a kind of question the app asks through `chat.ask`. */
    answerAsk(type: string, replies: readonly object[]): void {
      asks.set(type, replies);
    },

    /** The daemon's word on the conversation's controls changed, as `/permissions` would. */
    setControls(tabId: string, controls: Partial<ChatControls>): void {
      const played = onTab(tabId);
      played.log.setControls(controls);
      push(played);
    },

    /** `/clear`: the CLI goes on in a new session, which the tab's watch follows. */
    async clear(tabId: string): Promise<string> {
      const was = onTab(tabId);
      const watch = watchOf(was.chat.session);
      const next = playedOf(crypto.randomUUID());
      next.log.controls = was.log.controls;
      was.log.cleared(next.chat);
      push(was);
      if (watch) {
        followed.set(next.chat.session, watch);
        watch.push('followed', { previous: was.chat, chat: next.chat });
        watch.push('opened', next.log.opened());
      }
      await pass(100);
      return next.chat.session;
    },

    /** The conversation ends, as when its `claude` exited or the engine failed. */
    async end(tabId: string, reason: 'exited' | 'failed' = 'exited'): Promise<void> {
      const played = onTab(tabId);
      played.log.ended(reason);
      hosts.exited(played.chat.session);
      push(played);
      await pass(100);
    },

    setUp(): void {
      vi.useFakeTimers();
      client = newClient();
    },

    async tearDown(): Promise<void> {
      for (const tabId of Object.keys(terminal().tabs)) {
        forgetChat(tabId);
        releaseChatHost(tabId);
      }
      terminal().closeAll();
      await pass(100);
      sessions.clear();
      followed.clear();
      asks.clear();
      contexts.clear();
      held = null;
      starts.length = 0;
      hosts.clear();
      resetHostRecords();
      forgetStarts();
      useChatStore.setState({ chats: {}, viewers: {} });
      useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
      vi.useRealTimers();
    },
  };
}

export type SubSessionPlay = ReturnType<typeof playSubSessions>;
