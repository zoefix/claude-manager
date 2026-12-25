// What a viewer holds of a conversation, what it is given, and what it asks of its caller.
import type {
  ChatControls,
  ChatDesktop,
  ChatEndReason,
  ChatItemsPage,
  ChatOpened,
  ChatRef,
  ChatStatus,
  ErrorCode,
  KeptCopy,
  PermissionModeId,
  QueuedMessage,
} from '@/gen/proto';
import type { SaidProvider } from '../provider';
import type { SaidTitle, ViewerEntry } from './viewerItems';

export type ViewerEnd =
  | { kind: 'ended'; reason: ChatEndReason }
  | { kind: 'cleared'; next: ChatRef };

/**
 * What keeps the past of a conversation that is over away until something else changes. Some of it
 * is held, and what came before can only be asked for once the conversation goes on, or its
 * account runs: `ended`. None of it is: its record is in a sandbox that is stopped (`asleep`), or
 * its agent has it no more, or put it away (`gone`).
 */
export type SettledProblem = 'ended' | 'asleep' | 'gone';

/**
 * What keeps it away for now: its record is in the account's sandbox, which does not answer yet;
 * it could not be read; or it was read, and nothing was in it.
 */
export type PassingProblem = 'waiting' | 'unread' | 'nothing';

/** What keeps a conversation's past away. */
export type PastProblem = PassingProblem | SettledProblem;

export interface ChatViewer {
  readonly chat: ChatRef;
  /** Whose agent it is with, as its snapshot said. */
  readonly provider?: SaidProvider;
  /** Null until a snapshot came: no event applies before one. */
  readonly epoch: string | null;
  /** The `seq` the next event must have. */
  readonly next: number;
  /** The title as the daemon gave it with the snapshot. */
  readonly title: string;
  readonly cwd: string;
  readonly status: ChatStatus;
  readonly controls: ChatControls;
  readonly queue: readonly QueuedMessage[];
  /** In their order: by `order`, then id. */
  readonly entries: readonly ViewerEntry[];
  /** The cursor for `chat.items`: older items exist that are not held. */
  readonly earlier: string | null;
  /** Older items exist that it has no room for: they cannot be asked for any more. */
  readonly isCut: boolean;
  /** It is what the computer kept of the conversation, up to then; null for its own record. */
  readonly kept: KeptCopy | null;
  /** The cursor of the `chat.items` page asked for and not yet come. */
  readonly loadingEarlier: string | null;
  /** The last page did not come; that stands while it is asked for again. */
  readonly isEarlierFailed: boolean;
  /**
   * Why none of the past is held, though there is one. It stands while the past is asked for
   * again, until some of it comes, so that the conversation never passes for a new one; the
   * cursor to ask with stays in `earlier`.
   */
  readonly pastProblem: PastProblem | null;
  /** Times in a row the past was asked for and none of it came. */
  readonly pastMisses: number;
  /** It runs nowhere, and what was said in it was asked for from its end: that is on its way. */
  readonly isOpening: boolean;
  /** An open again was asked for: another is not asked for until it comes. */
  readonly isReopening: boolean;
  readonly end: ViewerEnd | null;
  /** `followed` named the conversation after `/clear`: its snapshot comes next. */
  readonly following: ChatRef | null;
  readonly desktop: ChatDesktop | null;
  /** The mode before the last switch into plan mode, as the events showed it. */
  readonly modeBeforePlan: PermissionModeId | null;
  /** A turn ended and this viewer has not been seen since. */
  readonly hasUnseenEnd: boolean;
  /** What the messages name the conversation, kept as `chatModel` keeps it. */
  readonly said: SaidTitle;
  /** Events and frames that could not be read, which still moved `next` on. */
  readonly skipped: number;
}

export type ViewerAction =
  /** Open again (`chat.watch` or `chat.open`): after `after` in `epoch`, or afresh when null. */
  | { kind: 'reopen'; epoch: string | null; after: number | null }
  | { kind: 'loadEarlier'; cursor: string }
  | { kind: 'ended'; reason: ChatEndReason }
  | { kind: 'cleared'; next: ChatRef }
  | { kind: 'followed'; chat: ChatRef };

export type ViewerInput =
  | { kind: 'opened'; opened: ChatOpened }
  | { kind: 'events'; batch: unknown }
  | { kind: 'desktop'; desktop: ChatDesktop }
  | { kind: 'lagged'; next: number }
  | { kind: 'followed'; chat: ChatRef }
  | { kind: 'earlier'; cursor: string; page: ChatItemsPage }
  /** `isOver`: the conversation runs nowhere, and is only read. */
  | { kind: 'earlierFailed'; cursor: string; code?: ErrorCode; isOver?: boolean }
  /** The past of a conversation that runs nowhere was asked for, from its end. */
  | { kind: 'opening' }
  /** It could not be had. */
  | { kind: 'unopened'; code: ErrorCode }
  /** Its agent would not go on with it. */
  | { kind: 'refused'; code: ErrorCode }
  /** The sandbox runs again: what could not be had for want of it can be asked for. */
  | { kind: 'reachable' }
  /** The open again it asked for failed: the next gap may ask again. */
  | { kind: 'reopenFailed' }
  | { kind: 'seen' };

export interface ViewerStep {
  viewer: ChatViewer;
  actions: readonly ViewerAction[];
}
