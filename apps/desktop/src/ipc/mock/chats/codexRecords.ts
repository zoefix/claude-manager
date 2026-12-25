// The conversations with an account's Codex as the preview's daemon has them when no tab runs them
// (`chat/codex/past.rs`): read out of Codex's own history while the account runs, else out of the
// copy on this computer. What is said in a tab goes into its record as each turn ends, and the
// account's list hears of it. No bridge has a part in what a tab asks of them: the daemon lists
// those of a folder (`chat/codex/recent.rs`), and Codex itself copies one (`ask.rs`).
import type {
  ApiError,
  ChatAskAnswer,
  ChatItemsPage,
  ChatOpened,
  ChatRef,
  IndexedConversation,
  StartChat,
} from '@/gen/proto';
import type { ChatWatch, ChatWatchHandlers } from '../../client';
import { apiError, DaemonError, toApiError } from '../../errors';
import type { WatchChatParams } from '../../types';
import type { MockCodexPast } from '../codex/cases';
import { indexOf, noteSpoken } from '../conversationIndex';
import { titleGiven } from '../conversations';
import type { MockRuntime } from '../runtime';
import { ENDED } from './chatLog';
import {
  type CodexRecord,
  cursorBefore,
  firstWords,
  joined,
  lastSaid,
  pageBefore,
  sampleRecord,
  turnAt,
} from './codexRecord';
import type { TabChat } from './tabChat';
import { NEWEST_PAGE } from './tabPast';

type Line = ChatAskAnswer['replies'][number];

export interface CodexRecordsDeps {
  runtime: MockRuntime;
  /** What is left of those nobody has open. */
  left(): MockCodexPast;
  /** Takes as long as reading a record does; fails for one that cannot be read. */
  read(): Promise<void>;
}

/** Why Codex goes on with one no more. */
const GONE = {
  archived: apiError('codex_conversation_archived', 'Codex has the conversation in its archive'),
  missing: apiError('codex_conversation_missing', 'Codex has no such conversation any more'),
};

const NO_PICTURE = apiError('not_found', 'no such image', { what: 'image' });

/** What a copy has of the one it was made of: Codex gives it the name, too. */
interface Copied {
  forkedFrom: string;
  title?: string;
  isTitleCustom?: true;
}

/** What a tab goes on with. */
interface TakenUp {
  past: CodexRecord;
  /** Where it is a copy. */
  copied?: Copied;
  /** The last thing said in it that the account's list heard of. */
  noted?: string;
}

const lostCursor = () =>
  new DaemonError(apiError('invalid_request', 'the cursor is no longer good'));

export class CodexRecords {
  private readonly records = new Map<string, CodexRecord>();
  private readonly tabs = new WeakMap<TabChat, TakenUp>();
  /** Copied here, or brought back to Codex's list: not among those that are gone. */
  private readonly kept = new Set<string>();
  /** Ends each watch that is open. */
  private readonly ends = new Set<(error: ApiError) => void>();

  constructor(private readonly deps: CodexRecordsDeps) {}

  /** Whether one of the accounts lists it. */
  has(session: string): boolean {
    const { instances } = this.deps.runtime.state;
    return instances.some(({ instance }) => this.listed({ instance: instance.id, session }));
  }

  /** Codex goes on with what `start` takes up, back on its list where it asks for that. */
  open({ resume }: StartChat): ApiError | null {
    if (!resume) return null;
    if (resume.unarchive && this.goneAs(resume.session) === 'archived') {
      this.kept.add(resume.session);
    }
    const gone = this.goneAs(resume.session);
    return gone && GONE[gone];
  }

  /** `tab` goes on with what `start` takes up. */
  takeUp(tab: TabChat, { resume }: StartChat): void {
    const past = resume && tab.earlier !== null ? this.recordOf(resume.session) : [];
    const from = resume?.isFork ? { ...tab.chat, session: resume.session } : null;
    this.tabs.set(tab, {
      past,
      ...(from ? { copied: this.copiedFrom(from) } : { noted: lastSaid(past) }),
    });
  }

  /** What was said in `tab` goes into its record, and the account's list hears of it. */
  keep(tab: TabChat): void {
    const taken = this.tabs.get(tab);
    if (!taken || tab.isUnnamedFork) return;
    const record = joined(taken.past, tab.items);
    const last = lastSaid(record);
    // No list has one in which nobody said a word.
    if (last === undefined) return;
    this.records.set(tab.chat.session, record);
    if (last === taken.noted) return;
    taken.noted = last;
    this.note(tab, tab.chat.session, record, taken.copied);
  }

  /** The page of `chat` before `cursor`; `tab` runs it, or ran it until it ended. */
  async page(chat: ChatRef, cursor: string, tab: TabChat | null): Promise<ChatItemsPage> {
    if (tab && !tab.isOver) {
      const past = this.tabs.get(tab)?.past ?? [];
      const page = past.length > 0 ? pageBefore(past, cursor) : null;
      if (!page) throw lostCursor();
      await this.deps.read();
      return page;
    }
    const listed = this.listed(chat);
    if (!listed) throw new DaemonError(apiError('not_found', 'no such conversation'));
    const first = tab?.items[0];
    // What a tab asks for first is what came before all that was said in it.
    return this.read(chat, listed, cursor === NEWEST_PAGE && first ? cursorBefore(first) : cursor);
  }

  /** `chat.watch` of one nobody has open: as it stands, and nothing after that; null for others. */
  watch({ chat, place }: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    const listed = this.listed(chat);
    if (!listed) return null;
    const viewer = `main:${place}`;
    let isOver = false;
    const close = () => {
      isOver = true;
      this.ends.delete(end);
    };
    const end = (error: ApiError) => {
      if (isOver) return;
      close();
      handlers.onEnd(error);
    };
    this.ends.add(end);
    this.opened(chat, listed).then(
      (opened) => {
        if (isOver) return;
        handlers.onWatching?.(viewer);
        handlers.onOpened(opened);
      },
      (error: unknown) => end(toApiError(error)),
    );
    return { viewer: () => viewer, close };
  }

  /**
   * What keeps Codex's own history of `chat`, which nobody has open, out of reach; null: nothing
   * does, archived or not.
   */
  whyAway(chat: ChatRef): ApiError | null {
    return this.goneAs(chat.session) === 'missing' ? GONE.missing : this.whyAsleep(chat);
  }

  /** Why no picture of `chat`, which nobody has open, can be read: the copy has none of them. */
  whyNoPicture(chat: ChatRef): ApiError | null {
    if (!this.listed(chat)) return null;
    const isGone = this.goneAs(chat.session) === 'missing';
    return this.whyAsleep(chat) ?? (isGone ? NO_PICTURE : null);
  }

  endWatches(error: ApiError): void {
    for (const end of [...this.ends]) end(error);
  }

  /** `tab`'s conversation copied up to where the turn at `at` begins, or all of it. */
  copy(tab: TabChat, at: string | null): Line {
    const record = joined(this.tabs.get(tab)?.past ?? [], tab.items);
    const end = at === null ? record.length : record.findIndex((item) => turnAt(item) === at);
    if (end < 0) return { type: 'history_failed' };
    const opening = record[end]?.body;
    const said = opening?.kind === 'user' ? opening : null;
    const answer = {
      type: 'session_copied',
      prompt: said?.text ?? '',
      images: said?.images.length ?? 0,
    };
    const before = record.slice(0, end);
    // Nothing was said before there: a new conversation takes its place, not an empty copy.
    if (lastSaid(before) === undefined) return { ...answer, id: null };
    const id = crypto.randomUUID();
    this.records.set(id, before);
    this.kept.add(id);
    this.note(tab, id, before, this.copiedFrom(tab.chat));
    return { ...answer, id };
  }

  /** Those that ran in `tab`'s folder, the last spoken in first. */
  sessions(tab: TabChat): Line {
    const { conversations } = indexOf(this.deps.runtime, tab.chat.instance);
    const sessions = conversations
      .filter(({ provider, cwd }) => provider === 'codex' && cwd === tab.folder)
      .map(({ session, title, prompt = '', updatedAt, isHeadless, provider }) => ({
        id: session,
        title: title ?? prompt,
        prompt,
        updatedAt: Date.parse(updatedAt),
        ...(isHeadless ? { isHeadless } : {}),
        provider,
      }));
    return { type: 'history_list', sessions, isPartial: false };
  }

  private async opened(chat: ChatRef, listed: IndexedConversation): Promise<ChatOpened> {
    const page = await this.read(chat, listed, NEWEST_PAGE);
    const cannotResume = this.goneAs(chat.session);
    return {
      kind: 'snapshot',
      chat,
      provider: 'codex',
      epoch: 'record',
      next: 1,
      title: listed.title ?? listed.prompt ?? '',
      cwd: listed.cwd,
      status: { ...ENDED, ...(cannotResume ? { cannotResume } : {}) },
      controls: { modes: [], models: [], efforts: [] },
      queue: [],
      ...page,
    };
  }

  /** Reads one nobody has open, out of the copy where Codex's own history is out of reach. */
  private async read(
    chat: ChatRef,
    { updatedAt }: IndexedConversation,
    cursor: string,
  ): Promise<ChatItemsPage> {
    const page = pageBefore(this.recordOf(chat.session), cursor);
    if (!page) throw lostCursor();
    await this.deps.read();
    const why = this.whyAway(chat);
    if (!why) return page;
    const left = this.deps.left();
    const isBeyondCopy = left === 'unkept' || (left === 'cut' && cursor !== NEWEST_PAGE);
    if (isBeyondCopy) throw new DaemonError(why);
    const isCut = left === 'cut' && page.earlier !== undefined;
    return { ...page, kept: { until: updatedAt, ...(isCut ? { isCut } : {}) } };
  }

  /** Why nothing can be asked of the account's Codex; null: it can. */
  private whyAsleep({ instance }: ChatRef): ApiError | null {
    const { instance: account, status } = this.deps.runtime.findInstance(instance);
    if (status.state.kind === 'running') return null;
    const params = { account: `claude${account.slot}` };
    return apiError('instance_not_running', "the account's Linux does not run", params);
  }

  private goneAs(session: string): keyof typeof GONE | null {
    const left = this.deps.left();
    if (this.kept.has(session)) return null;
    return left === 'archived' || left === 'missing' ? left : null;
  }

  /** What was said in it: what the samples hold, for one nothing was said in here. */
  private recordOf(session: string): CodexRecord {
    const known = this.records.get(session) ?? sampleRecord();
    this.records.set(session, known);
    return known;
  }

  /** As the account's list has it; null for one that is not in it, or not with Codex. */
  private listed({ instance, session }: ChatRef): IndexedConversation | null {
    const { runtime } = this.deps;
    if (!runtime.state.instances.some((entry) => entry.instance.id === instance)) return null;
    const { conversations } = indexOf(runtime, instance);
    const found = conversations.find((one) => one.session === session);
    return found?.provider === 'codex' ? found : null;
  }

  private copiedFrom(chat: ChatRef): Copied {
    const title = titleGiven(this.deps.runtime, chat) ?? this.listed(chat)?.title;
    return { forkedFrom: chat.session, ...(title ? { title, isTitleCustom: true } : {}) };
  }

  private note(tab: TabChat, session: string, record: CodexRecord, copied?: Copied): void {
    noteSpoken(this.deps.runtime, tab.chat.instance, {
      session,
      project: tab.folder,
      ...(tab.worktree ? { worktree: tab.worktree.name } : {}),
      prompt: firstWords(record),
      provider: 'codex',
      ...copied,
    });
  }
}
