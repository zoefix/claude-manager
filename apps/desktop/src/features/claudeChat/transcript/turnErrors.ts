// What went wrong, from the words Claude Code gives a turn that ended in an error. They are its
// own, in English, and may change with it: only what it is known to write is told apart, and
// anything else is shown as it came.
import type { ChatItem } from '../chatModel';
import { isWindow } from '../limit/limitModel';
import type { SaidProvider } from '../provider';

export type TurnErrorKind =
  | 'overloaded'
  | 'server'
  /** The service holds requests back for a moment; not the account's own limit. */
  | 'busy'
  | 'network'
  /** The certificate it was shown is not one Claude Code trusts: the same again however often. */
  | 'certificate'
  | 'signIn'
  | 'credit'
  /** More than Claude reads at once: compacting the conversation or a shorter message may do. */
  | 'overLength'
  /** The message is that long by itself: there is no conversation yet to compact. */
  | 'messageTooLong'
  /** Compacted as far as it goes, and still too long. */
  | 'tooLong'
  /** A usage window ran out: the daemon says so, never the words. */
  | 'limit';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const API_ERROR = 'API Error: ';

const has = (words: string, phrases: readonly string[]) =>
  phrases.some((phrase) => words.includes(phrase));

const SIGN_IN = [
  'please run /login',
  'not logged in',
  'oauth token has expired',
  'oauth token revoked',
  'oauth token has been revoked',
  'oauth session expired',
  'failed to authenticate',
  'invalid api key',
];
const CREDIT = ['credit balance is too low', 'credit balance too low', 'out of usage credits'];
/** Only words that name the certificate: any other trouble with the connection may pass. */
const CERTIFICATE = ['ssl certificate', 'self-signed certificate', 'ssl error (cert_'];
const NETWORK = [
  'request timed out',
  'connection error',
  'connection refused',
  'connection lost',
  'connection closed',
  'connection dropped',
  'unable to connect to api',
  'reach the api server',
  'no internet route',
  'connect through your proxy',
  'response stalled',
  'response stopped arriving',
  'response never arrived',
  'response stream was malformed',
  'error mid-response',
  'went to sleep',
];

/** The status of `API Error: 529 …`, else 0. */
function statusOf(detail: string): number {
  const at = detail.indexOf(API_ERROR);
  const status = at < 0 ? null : /^\d{3}\b/.exec(detail.slice(at + API_ERROR.length));
  return status ? Number(status[0]) : 0;
}

/** Only words that say nothing more can be compacted mean that the conversation is at its end. */
function lengthKind(words: string): TurnErrorKind {
  if (words.includes('cannot be compacted')) return 'messageTooLong';
  return words.includes('compacted as far as it can go') ? 'tooLong' : 'overLength';
}

/** What a failed turn's words say; null for words this app does not know. */
export function turnErrorKind(
  { detail, limit }: Pick<Notice, 'detail' | 'limit'>,
  said?: SaidProvider,
): TurnErrorKind | null {
  if (limit && isWindow(limit, said)) return 'limit';
  const words = detail.toLowerCase().replaceAll('’', "'");
  const status = statusOf(detail);
  if (status === 401 || has(words, SIGN_IN)) return 'signIn';
  if (has(words, CREDIT)) return 'credit';
  if (words.startsWith('prompt is too long')) return lengthKind(words);
  if (status === 529 || words.includes('overloaded')) return 'overloaded';
  if (status === 429 || words.includes('not your usage limit')) return 'busy';
  if (status >= 500 || words.includes('internal server error')) return 'server';
  if (has(words, CERTIFICATE)) return 'certificate';
  if (has(words, NETWORK)) return 'network';
  return null;
}

/** Nothing was wrong with what was asked: the same turn may well go on now. */
export function passes(kind: TurnErrorKind): boolean {
  return kind === 'overloaded' || kind === 'server' || kind === 'busy' || kind === 'network';
}

/** A key or token set by hand comes before any sign-in: signing in again would change nothing. */
export function isKeyRefused(detail: string): boolean {
  return /fix external (api key|auth token)/i.test(detail);
}
