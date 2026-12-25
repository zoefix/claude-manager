import { saidName } from '@/features/claudeChat/provider';
import type { DeskNotice } from '@/ipc/types';
import { formatClockTime } from '@/lib/format';
import { plainLine } from '@/lib/plainText';
import { readAs } from './asked';
import { windowOf } from './say';
import { briefOf, MOST_WHAT, spokenNameOf } from './who';
import type { Speech } from './words';

/** What a card is about on one line, where there may be room for half of it. */
export interface Line {
  /** Cut where they don't fit. */
  words: string;
  /** The end of the sentence, which never is: when a used-up limit is back. */
  back: string;
}

/** All up to the first stop, and what follows it where that says a time. */
const WITH_TIME = /^(.+?[，、。,])(.*\d:\d\d.*)$/u;

/** What the daemon itself asks, which its line has as it wrote it; a reminder is another line. */
function ownQuestionOf(notice: DeskNotice, { t }: Speech): string | null {
  const { body, reminder } = notice;
  if (body.kind !== 'question' || reminder) return null;
  const text = body.questions[0]?.text ?? '';
  const question = readAs(notice, t)(text);
  return question === text ? null : plainLine(t('notices.line.asks', { question }), MOST_WHAT);
}

/** The daemon's words, or fewer for a used-up limit that has to say whose it is too. */
function sentenceOf(notice: DeskNotice, speech: Speech): string {
  const { body } = notice;
  const { t, locale, now } = speech;
  if (body.kind === 'quotaReached' && body.window !== 'workspace') {
    const name = saidName(body.provider);
    const time = formatClockTime(body.until, now, locale);
    if (name) return t(`notices.line.reached.${windowOf(body.window)}`, { name, time });
  }
  return ownQuestionOf(notice, speech) ?? briefOf(notice);
}

/** With the content hidden, only the group tells a limit's words from all others. */
const mayHaveTime = ({ group, body }: DeskNotice) =>
  body.kind === 'quotaReached' || (body.kind === 'hidden' && group === 'computer');

export function lineOf(notice: DeskNotice, speech: Speech): Line {
  const sentence = sentenceOf(notice, speech);
  const [, words = sentence, back = ''] = (mayHaveTime(notice) && WITH_TIME.exec(sentence)) || [];
  return { words, back };
}

/** Whose card it is and what it is about, as a screen reader says it. */
export function spokenLineOf(notice: DeskNotice, speech: Speech): string {
  const { words, back } = lineOf(notice, speech);
  return speech.t('notices.card', { who: spokenNameOf(notice, speech.t), what: words + back });
}
