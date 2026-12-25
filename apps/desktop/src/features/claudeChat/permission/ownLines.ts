// The question the daemon itself puts in a conversation, whether two that only answered each other
// go on (`sub_sessions/exchange_card.rs`). Each of its lines comes in Chinese and by a code, and is
// said here in the person's language: in the chat, and in the notice window, which has no texts
// but its own.
import type { TFunction } from 'i18next';
import { knownProvider, providerName } from '../provider';
import { name, number } from '../wireValues';

type Params = Readonly<Record<string, unknown>>;

export interface OwnLine {
  code?: string;
  params: Params;
  /** The line as it stands on the card. */
  text: string;
}

const countOf = ({ count }: Params) => Math.max(number(count) ?? 0, 0);

/** The words for each code; null without the values they need. */
const WORDS = new Map<string, (params: Params, t: TFunction) => string | null>([
  [
    'sub_session_exchanges',
    (params, t) => {
      const from = knownProvider(params.from);
      const to = knownProvider(params.to);
      const title = name(params.title);
      const count = countOf(params);
      if (!from || !to || !title || !count) return null;
      const names = { from: providerName(from), to: providerName(to) };
      return t('notices.exchanges.asked', { ...names, title, count });
    },
  ],
  ['sub_session_go_on', (_, t) => t('notices.exchanges.goOn')],
  [
    'sub_session_go_on_about',
    (params, t) => {
      const count = countOf(params);
      return count ? t('notices.exchanges.goOnAbout', { count }) : null;
    },
  ],
  ['sub_session_stop_here', (_, t) => t('notices.exchanges.stopHere')],
  ['sub_session_stop_here_about', (_, t) => t('notices.exchanges.stopHereAbout')],
]);

export const isOwnLine = ({ code }: OwnLine): boolean => WORDS.has(code ?? '');

/**
 * What stands on a question's card as it reads: a line of the daemon's own question, or of an
 * answer to it, in the person's language, and all else as it came. An answer goes by what came.
 */
export function cardWords(text: string, lines: readonly OwnLine[], t: TFunction): string {
  const line = lines.find((each) => each.text === text && isOwnLine(each));
  return (line && WORDS.get(line.code ?? '')?.(line.params, t)) ?? text;
}
