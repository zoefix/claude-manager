// Sub-sessions as the app shows them. The background service decides and words them: a start is
// a card it answers, a sub-session's brief and its reports are messages it writes. What it writes
// on another's behalf never opens with what the CLI's box would act on, and its `@` mentions are
// quieted so they attach no file.
import type { SubSessionRefusal } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { knownProvider } from '../provider';
import { isRecord } from '../wireValues';

export const MAX_TASK_CHARS = 20_000;
// What a session id may look like: the CLI's, as links keep them.
const SESSION_ID = /^[\w-]{1,128}$/;

export function isSessionId(value: unknown): value is string {
  return typeof value === 'string' && SESSION_ID.test(value);
}

/** Why a start was refused, as the record line words it. */
export type Refusal = Exclude<SubSessionRefusal, 'unknown'>;

export const REFUSALS: readonly Refusal[] = [
  'invalid',
  'folder',
  'limit',
  'account',
  'busy',
  'rate',
  'depth',
  'repo',
  'closed',
  'chatLimit',
  'providerMissing',
  'notInstalled',
  'signedOut',
  'serverFailed',
  'noWorktree',
  'nearLimit',
];

/** What a start card asks, and what became of it once answered. */
export interface StartAsk {
  title: string;
  /** The task, as Claude wrote it. */
  prompt: string;
  /** Absolute Linux path Claude named; null for where the conversation works now. */
  folder: string | null;
  worktree: boolean;
  /** The session it started in, once started. */
  session: string | null;
  /** Why it did not start; `unknown` for a reason this app has no words for. */
  refusal: Refusal | 'unknown' | null;
  /** With `chatLimit`: how many of the person's conversations may run at once. */
  limit: number | null;
  /** Whose agent it is with, where that is not this conversation's own. */
  provider?: Provider;
  /** With `nearLimit`: when that agent has room again, where it is known. */
  resetsAt?: string;
}

/** The agent a sub-session is with, to be named only where that is not its parent's. */
export function otherAgent(agent: Provider | null | undefined, parent: Provider): Provider | null {
  return agent && agent !== parent ? agent : null;
}

function refusalOf(refusal: unknown, limit: number | null): StartAsk['refusal'] {
  if (refusal === undefined || refusal === null) return null;
  const known = REFUSALS.find((each) => each === refusal);
  // Its words need the number.
  if (known === 'chatLimit' && limit === null) return 'unknown';
  return known ?? 'unknown';
}

/** A start card's input as the projection gives it (`viewer/toCard.ts`); null for another. */
export function startAskOf(input: unknown): StartAsk | null {
  if (!isRecord(input)) return null;
  const { title, prompt, folder, session, refusal } = input;
  if (typeof title !== 'string' || typeof prompt !== 'string') return null;
  const limit =
    typeof input.limit === 'number' && Number.isSafeInteger(input.limit) && input.limit > 0
      ? input.limit
      : null;
  const provider = knownProvider(input.provider);
  const { resetsAt } = input;
  return {
    title,
    prompt,
    folder: typeof folder === 'string' && folder !== '' ? folder : null,
    worktree: input.worktree === true,
    session: isSessionId(session) ? session : null,
    refusal: refusalOf(refusal, limit),
    limit,
    ...(provider && { provider }),
    ...(typeof resetsAt === 'string' && Number.isFinite(Date.parse(resetsAt)) && { resetsAt }),
  };
}

/** `@` would attach a file where the box takes the text: a full-width one reads the same. */
export function inert(text: string): string {
  return text.replace(/@/g, '＠');
}

/**
 * How a sub-session's turn ended, as reports an older record kept say it (`hosting/chatRecord.ts`);
 * `unstarted`: it closed before its task could go in; `plain` and `plainUnstarted`: it fell back
 * to a plain terminal, after or before its task went in.
 */
export type TurnOutcome =
  | 'answer'
  | 'aborted'
  | 'error'
  | 'other'
  | 'unstarted'
  | 'plain'
  | 'plainUnstarted';

export interface Report {
  id: string;
  title: string;
  outcome: TurnOutcome;
  reply: string;
}

export const REPORT_HEAD = '[Sub-session update]';
