// The chat tabs' conversations as the preview's daemon runs them on its chat engine
// (docs/daemon-chat/stage2.md): `chat.start` takes a tab's host and starts `claude` in it, the tab
// watches the conversation (`chat.watch`) and talks to it (`chat.command`), and its terminal pane
// watches the host's `claude` (`chatHost.attach`). The 駕駛員 conversations wrap these handlers.
import type {
  ApiError,
  ChatCommand,
  ChatCommandResult,
  ChatDesktopQuery,
  ChatListPage,
  ChatQuestion,
  ChatRef,
  ChatSendQuery,
  ChatSendState,
  PromptHistoryQuery,
  Provider,
  StartChat,
} from '@/gen/proto';
import type { ChatWatch, ChatWatchHandlers } from '../../client';
import { apiError, DaemonError } from '../../errors';
import type { MethodName } from '../../methods';
import type { WatchChatParams } from '../../types';
import type { MockChatHosts } from '../chatHosts';
import type { MockChatSwitches } from '../chatSwitches';
import type { MockClaudeModels } from '../claudeModels';
import type { MockCodexPast } from '../codex/cases';
import type { MockEngines } from '../engines';
import type { MockRuntime } from '../runtime';
import type { MockWorktrees } from '../worktrees';
import { ChatLog, ENDED } from './chatLog';
import { openedFor, openWatch, type WatchView } from './chatWatch';
import { CodexRecords } from './codexRecords';
import { sayingProvider } from './codexStart';
import { TabAsk } from './tabAsk';
import { listEntryOf, type TabChat } from './tabChat';
import { TabDesktop } from './tabDesktop';
import { TabFiles } from './tabFiles';
import { TabImages } from './tabImages';
import { TabModes } from './tabModes';
import { TabPast } from './tabPast';
import { TabPrompts } from './tabPrompts';
import { type SessionEndListener, TabSessions } from './tabSessions';
import { relaunchedClaude, startTab } from './tabStart';
import { TabSubSessions } from './tabSubSessions';
import { TabTurns } from './tabTurns';

type AnyHandler = (params: unknown) => unknown;

export interface TabChatDeps {
  runtime: MockRuntime;
  hosts: MockChatHosts;
  worktrees: MockWorktrees;
  switches: MockChatSwitches;
  engines: MockEngines;
  models: MockClaudeModels;
  /** Starts the account unless it runs: why it did not come up, null when it did. */
  startAccount(instance: string): Promise<ApiError | null>;
  /** Why no conversation with the account's Codex opens now; null: it does. */
  codexRefusal?(instance: string): ApiError | null;
  /** What is left of the conversations with Codex that nobody has open; all of it without this. */
  codexPast?(): MockCodexPast;
  /** Hears of the account's sessions ending as it stops. */
  onSessionEnd(listener: SessionEndListener): void;
}

/** Nothing was said in it, and it took up no other. */
function isUnspoken(tab: TabChat): boolean {
  return tab.earlier === null && !tab.items.some(({ body }) => body.kind === 'user');
}

/** Codex did not name it yet: no list has it. */
const isUnlisted = (tab: TabChat) => tab.provider === 'codex' && tab.isUnnamedFork;

export class MockTabChats {
  readonly past: TabPast;
  private readonly runtime: MockRuntime;
  /** By session, a fork also by its stand-in's. */
  private readonly chats = new Map<string, TabChat>();
  private readonly results = new Map<string, ChatCommandResult>();
  /** Conversations with Codex by the names it gave them, kept through a restart of the daemon. */
  private readonly codexSessions = new Set<string>();
  private readonly records: CodexRecords;
  private readonly log: ChatLog;
  private readonly turns: TabTurns;
  private readonly modes: TabModes;
  private readonly desktop: TabDesktop;
  private readonly asks: TabAsk;
  private readonly images = new TabImages();
  private readonly files = new TabFiles();
  private readonly prompts = new TabPrompts();
  private readonly sessions: TabSessions;
  private readonly subSessions: TabSubSessions;

  constructor(private readonly deps: TabChatDeps) {
    const { runtime, hosts } = deps;
    this.runtime = runtime;
    this.log = new ChatLog(runtime, 'item');
    this.past = new TabPast(runtime);
    this.records = new CodexRecords({
      runtime,
      left: () => deps.codexPast?.() ?? 'whole',
      read: () => this.past.read(),
    });
    const tellNow = (tab: TabChat) => this.turns.tellNow(tab);
    this.desktop = new TabDesktop(runtime, deps.switches, tellNow, {
      engineFor: (instance, choice) => deps.engines.engineFor(instance, choice),
      refusal: (instance, choice) => deps.engines.refusal(instance, choice),
      relaunch: (tab, done) => this.modes.relaunchInPlace(tab, done),
    });
    this.asks = new TabAsk(runtime, deps.worktrees, deps.switches, this.records);
    this.sessions = new TabSessions(runtime, deps.onSessionEnd);
    this.subSessions = new TabSubSessions(runtime);
    this.turns = new TabTurns(runtime, this.log, {
      listChanged: (tab) => this.listChanged(tab),
      turnEnded: (tab) => this.turnEnded(tab),
      images: (ids) => this.images.take(ids),
      type: (tab, text) => {
        tab.claude?.type(text);
        tab.claude?.type('\r');
      },
      frameChanged: (tab) => this.desktop.show(tab),
      setMode: (tab, mode) => void this.modes.setMode(tab, mode, false),
    });
    this.modes = new TabModes(runtime, this.log, {
      begin: (tab) => hosts.beginRelaunch(tab.host),
      start: (tab, _mode, failure) => relaunchedClaude(deps, tab, failure),
      ready: (tab) => {
        hosts.endRelaunch(tab.host);
        this.desktop.show(tab);
        this.turns.sendNext(tab);
      },
      interrupt: (tab) => void this.turns.interrupt(tab),
    });
    hosts.onDaemonEnd((host, end) => this.hostEnded(host, end));
    deps.switches.onChange(() => {
      for (const tab of this.all()) this.desktop.show(tab);
    });
    deps.models.onChange(() => {
      for (const tab of this.all()) this.modes.offer(tab, deps.models.offered);
    });
    // A connection that breaks ends every watch, as the shell's streams end with it.
    runtime.onConnectionChange((state) => {
      if (state !== 'connected') this.endWatches(apiError('disconnected', 'the daemon went away'));
    });
  }

  handlers(): Partial<Record<MethodName, AnyHandler>> {
    return {
      'chat.start': (params) => this.start(params as StartChat),
      'chat.command': (params) => this.command(params as ChatCommand),
      'chat.list': (params) => this.list((params as { instance?: string } | undefined)?.instance),
      'chat.items': (params) => {
        const { chat, cursor } = params as { chat: ChatRef; cursor: string };
        const tab = this.chats.get(chat.session) ?? null;
        if (tab?.provider !== 'claude') return this.records.page(chat, cursor, tab);
        if (tab.earlier === null) {
          throw new DaemonError(apiError('invalid_request', 'the cursor is no longer good'));
        }
        return this.past.page(cursor);
      },
      'chat.itemText': (params) => {
        const { chat, item } = params as { chat: ChatRef; item: string };
        const body = this.own(chat).items.find((one) => one.id === item)?.body;
        if (body?.kind === 'user' || body?.kind === 'assistant' || body?.kind === 'thinking') {
          return { text: body.text };
        }
        throw new DaemonError(apiError('not_found', 'no such item', { what: 'item' }));
      },
      'chat.addImage': (params) => this.images.add(params as never),
      'chat.addFile': (params) => this.files.add(params as never),
      'chat.image': (params) => {
        const { chat, image } = params as { chat: ChatRef; image: string };
        if (this.images.has(image)) return this.images.read(image);
        const tab = this.chats.get(chat.session);
        const why = tab && !tab.isOver ? null : this.records.whyNoPicture(chat);
        if (why) throw new DaemonError(why);
        return this.past.picture(image);
      },
      'chat.seen': (params) => {
        const tab = this.own((params as { chat: ChatRef }).chat);
        if (tab.status.isUnseen) {
          const { isUnseen: _seen, ...status } = tab.status;
          this.log.setStatus(tab, status);
          this.listChanged(tab);
        }
        return null;
      },
      'chat.desktop': (params) => {
        const tab = this.own((params as { chat: ChatRef }).chat);
        const frame = this.desktop.frame(tab);
        if (!frame) throw new DaemonError(apiError('busy', 'not ready', { reason: 'notReady' }));
        return frame;
      },
      'chat.desktopCommand': (params) => {
        const command = params as Parameters<TabDesktop['command']>[1];
        return this.desktop.command(this.own(command.chat), command);
      },
      'chat.ask': (params) => {
        const { chat, question } = params as { chat: ChatRef; question: ChatQuestion };
        const isOfCodex = this.savedProvider(chat.session) === 'codex';
        if (question.type === 'read_subagent' && isOfCodex) {
          return this.asks.subagent(chat, question.item, this.whyAway(chat));
        }
        return this.asks.ask(this.own(chat), question);
      },
      'chat.sendState': (params) => this.sendState(params as ChatSendQuery),
      'chat.subSessionModels': (params) =>
        this.subSessions.models(this.own((params as ChatDesktopQuery).chat)),
      'chat.switchSubSessions': (params) =>
        this.subSessions.switchAll(this.own((params as ChatDesktopQuery).chat)),
      'chat.runningTasks': () => [],
      'chat.promptHistory': (params) => this.prompts.page(params as PromptHistoryQuery),
    };
  }

  /**
   * `chat.watch` of a tab's conversation, or of one with Codex that no tab runs, whose record says
   * more than a tab that ran it until it ended; null for any other.
   */
  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    const tab = this.chats.get(params.chat.session);
    const isRead = !tab || (tab.isOver && tab.provider === 'codex');
    const read = isRead ? this.records.watch(params, handlers) : null;
    if (read || !tab) return read;
    const saying = sayingProvider(tab.provider, handlers);
    return openWatch(this.runtime, tab, this.log, params, saying, this.viewOf(tab, params));
  }

  // ── Controls for development and tests ──

  /** The next relaunch for full access fails: its `claude` ends before its hello. */
  failNextRelaunch(): void {
    this.modes.failNextRelaunch();
  }

  /**
   * Every open tab starts a turn as if it were typed at its terminal. With two or more, the
   * last asks for permission and the others work for about a minute and a half; one alone
   * works. Returns how many there are.
   */
  playInProgress(): number {
    const tabs = this.all().filter((tab) => tab.isReady && !this.turns.isHeld(tab));
    tabs.forEach((tab, index) => {
      const asks = tabs.length > 1 && index === tabs.length - 1;
      this.turns.begin(tab, asks ? '權限' : '很慢', []);
    });
    return tabs.length;
  }

  /** The conversations the tabs run now, each once. */
  all(): TabChat[] {
    return [...new Set(this.chats.values())].filter((tab) => !tab.isOver);
  }

  private start(params: StartChat) {
    // What one goes on with is all that was said in it: a copy takes the turn that runs along.
    const source = params.resume && this.chats.get(params.resume.session);
    if (source) this.records.keep(source);
    const tab = startTab(
      {
        ...this.deps,
        running: (session) => {
          const found = this.chats.get(session);
          return found && !found.isOver && found.standIn?.session !== session ? found : null;
        },
        isUnspoken: (session) => {
          const ended = this.chats.get(session);
          return ended !== undefined && isUnspoken(ended);
        },
        savedProvider: (session) => this.savedProvider(session),
        openCodex: (start) => this.records.open(start),
        claudeStarted: (tab) => this.sessions.started(tab),
      },
      params,
      (started) => this.ready(started),
    );
    this.chats.set(tab.chat.session, tab);
    if (tab.provider === 'codex') this.records.takeUp(tab, params);
    this.listChanged(tab);
    return { chat: tab.chat, host: tab.host };
  }

  private command({ chat, key, action, viewer }: ChatCommand): ChatCommandResult {
    const tab = this.own(chat);
    const done = this.results.get(`${chat.session}:${key}`);
    if (done) return done;
    if (tab.isOver) {
      throw new DaemonError(
        apiError('invalid_request', 'the conversation has ended', { reason: 'ended' }),
      );
    }
    const result = this.act(tab, action, key, viewer);
    this.results.set(`${chat.session}:${key}`, result);
    return result;
  }

  /** What became of the message that went under `key`. */
  private sendState({ chat, key }: ChatSendQuery): ChatSendState {
    const tab = this.own(chat);
    const isKnown = this.results.has(`${chat.session}:${key}`);
    const isWaiting = tab.queue.some((entry) => entry.key === key);
    const state = isWaiting ? 'waiting' : isKnown ? 'taken' : 'unknown';
    return { state, epoch: tab.epoch };
  }

  private act(tab: TabChat, action: ChatCommand['action'], key: string, viewer?: string) {
    switch (action.kind) {
      case 'send':
        // Claude Code keeps it in its history once its box takes it.
        if (tab.provider === 'claude') {
          this.prompts.add(tab.chat.instance, tab.folder, action.text);
        }
        return this.turns.send(tab, action, key);
      case 'stop':
        return this.turns.stop(tab);
      case 'answer':
        return this.turns.answer(tab, action.card, action.answer, viewer);
      case 'unqueue':
        return this.turns.unqueue(tab, action.entry, action.isBackToBox);
      case 'retry':
        return this.turns.retry(tab);
      case 'setMode':
        return this.modes.setMode(tab, action.mode, action.confirmDangerous);
      case 'setModel': {
        const result = this.modes.setModel(tab, action.model);
        if (tab.provider === 'codex') this.desktop.show(tab);
        return result;
      }
      case 'setEffort':
        return this.modes.setEffort(tab, action.level);
      default:
        throw new DaemonError(apiError('invalid_request', 'not a command the mock knows'));
    }
  }

  private list(instance: string | undefined): ChatListPage {
    const live = this.all()
      .filter((tab) => instance === undefined || tab.chat.instance === instance)
      .filter((tab) => !isUnlisted(tab))
      .map(listEntryOf);
    return { live, recent: [] };
  }

  /** Its `claude` said hello: a fork, and any new one of Codex, is named; what waited goes in. */
  private ready(tab: TabChat): void {
    tab.isReady = true;
    if (tab.isUnnamedFork) this.nameFork(tab);
    if (tab.worktree !== null) {
      const { name, change } = tab.worktree;
      this.log.add(tab, { kind: 'worktree', change, name, branch: `worktree-${name}` });
    }
    this.desktop.show(tab);
    this.listChanged(tab);
    this.turns.sendNext(tab);
  }

  /** The fork's own session is known: its viewers follow it there, from a new snapshot. */
  private nameFork(tab: TabChat): void {
    const previous = tab.chat;
    tab.chat = { instance: previous.instance, session: crypto.randomUUID() };
    tab.isUnnamedFork = false;
    tab.epoch = `${tab.epoch}-named`;
    this.chats.set(tab.chat.session, tab);
    if (tab.provider === 'codex') this.codexSessions.add(tab.chat.session);
    // A copy is in the list from now on, whatever is said in it.
    this.records.keep(tab);
    this.deps.hosts.rename(tab.host, tab.chat);
    const view = this.viewOf(tab, { place: 'tab' });
    for (const watcher of tab.watchers) {
      watcher.handlers.onFollowed?.({ previous, chat: tab.chat });
      watcher.chat = tab.chat;
      watcher.handlers.onOpened(openedFor(tab, this.log, view, {}));
    }
  }

  private turnEnded(tab: TabChat): void {
    this.modes.turnEnded(tab);
    this.records.keep(tab);
    if (tab.provider === 'codex') this.desktop.show(tab);
    const worktree = tab.worktree === null ? null : this.deps.worktrees.at(tab.launch.cwd);
    if (worktree) this.deps.worktrees.touch(worktree, tab.chat.session);
    if (tab.watchers.size === 0) this.log.setStatus(tab, { ...tab.status, isUnseen: true });
    this.listChanged(tab);
  }

  private hostEnded(host: string, end: 'exited' | 'gone'): void {
    const tab = this.all().find((one) => one.host === host);
    if (!tab) return;
    const isNew = !tab.standIn || tab.provider === 'codex';
    if (isUnspoken(tab) && isNew && tab.queue.length === 0) this.deps.hosts.endedBlank(host);
    if (end === 'exited') {
      this.ended(tab, tab.isReady ? 'exited' : 'failed');
      return;
    }
    // The daemon went: the conversation with it, its viewers told it is no longer there.
    this.records.keep(tab);
    tab.isOver = true;
    tab.launch.end();
    this.sessions.ended(tab);
    for (const [session, one] of this.chats) if (one === tab) this.chats.delete(session);
    for (const watcher of tab.watchers) watcher.handlers.onEnd(apiError('not_found', 'gone'));
    tab.watchers.clear();
  }

  private ended(tab: TabChat, reason: 'exited' | 'failed'): void {
    if (tab.isOver) return;
    this.turns.end(tab);
    this.records.keep(tab);
    tab.turn = null;
    tab.asking = null;
    tab.relaunch = null;
    tab.isOver = true;
    tab.launch.end();
    this.sessions.ended(tab);
    this.log.setStatus(tab, reason === 'failed' ? { ...ENDED, state: 'failed' } : ENDED);
    this.log.emit(tab, { kind: 'ended', reason });
    this.listChanged(tab);
  }

  private endWatches(error: ReturnType<typeof apiError>): void {
    this.records.endWatches(error);
    for (const tab of new Set(this.chats.values())) {
      for (const watcher of tab.watchers) watcher.handlers.onEnd(error);
      tab.watchers.clear();
    }
  }

  private listChanged(tab: TabChat): void {
    tab.updatedAt = this.runtime.timestamp();
    if (isUnlisted(tab)) return;
    this.runtime.emit({ event: 'chat.listChanged', data: { entry: listEntryOf(tab) } });
  }

  private own(chat: ChatRef | undefined): TabChat {
    const tab = chat ? this.chats.get(chat.session) : undefined;
    if (!tab) throw new DaemonError(apiError('not_found', 'no such conversation'));
    return tab;
  }

  /** Whom `session` is with, open or not; null for one nobody knows. */
  private savedProvider(session: string): Provider | null {
    const isCodex = this.codexSessions.has(session) || this.records.has(session);
    return isCodex ? 'codex' : (this.chats.get(session)?.provider ?? null);
  }

  /** What keeps Codex's own history of `chat` out of reach; nothing does while a tab runs it. */
  private whyAway(chat: ChatRef): ApiError | null {
    const tab = this.chats.get(chat.session);
    return tab && !tab.isOver ? null : this.records.whyAway(chat);
  }

  private viewOf(tab: TabChat, params: Pick<WatchChatParams, 'place'>): WatchView {
    return {
      viewer: `main:${params.place}`,
      chat: () => tab.chat,
      title: () => tab.title,
      cwd: () => tab.launch.cwd,
      controls: () => tab.controls,
      earlier: () => tab.earlier ?? undefined,
      desktop: (chat) => this.desktop.frame(tab, chat),
    };
  }
}
