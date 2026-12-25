// A report from sub-sessions, read back from its text alone, as a brief is (`taskBrief.ts`). The
// background service words it for the agent that gets it, in English (`sub_sessions/model.rs`):
// for each sub-session whose it is and how its turn ended, then what it said last, quoted. The
// card says the first in the person's language. A sentence this version cannot read whole stands
// as it came, so that nothing in it goes unseen.
import type { Provider } from '@/ipc/types';
import { PROVIDERS, providerName } from '../provider';
import { REPORT_HEAD } from './subSessionModel';

/**
 * How a turn ended, by what the sentence says of it: all of it where it is a sentence, else how it
 * begins, as the rest is advice to the agent.
 */
const OUTCOMES = [
  ['answer', 'finished a turn.'],
  ['aborted', 'was stopped before it finished.'],
  ['byPerson', 'was stopped by the person before it finished.'],
  ['error', 'stopped with an error.'],
  ['other', 'ended a turn.'],
  ['cut', 'was closed before it finished;'],
  ['closed', 'is closed, so what you sent it last waits:'],
  ['waiting', 'waits for the person and has not begun:'],
  ['stuck', 'has not begun and stays in its terminal,'],
  ['unstarted', 'closed before its task could go in;'],
  ['plain', 'fell back to a plain terminal:'],
  ['plainUnstarted', 'fell back to a plain terminal before its task could go in;'],
  ['gone', 'can no longer run:'],
  ['goneUnstarted', 'could not start,'],
] as const;

export type ReportOutcome = (typeof OUTCOMES)[number][0];

const SENTENCE = /^"(.*?)" \(id [\w-]{1,64}\)(?:, with ([^,]+),)? (.+)$/s;
const QUOTES = ' Its last reply:';
/** Of a switch to another model or effort that failed there, in words of its own. */
const SWITCH = 'The switch that waited there did not come about';

export interface ReportSaid {
  title: string;
  /** Whose agent it is with, where that is not its parent's. */
  agent: Provider | null;
  outcome: ReportOutcome;
}

/** What a report says of one sub-session. */
export interface ReportPart {
  /** The sentence about it, as it came. */
  sentence: string;
  /** What it said last, quoted; empty where it said nothing. */
  reply: string;
  /** What the sentence says; null for one this version cannot read. */
  said: ReportSaid | null;
}

function outcomeOf(told: string): ReportOutcome | null {
  if (told.includes(SWITCH)) return null;
  const found = OUTCOMES.find(([, words]) =>
    words.endsWith('.') ? told === words : told.startsWith(words),
  );
  return found?.[0] ?? null;
}

function saidIn(sentence: string): ReportSaid | null {
  const [, title, name, rest = ''] = SENTENCE.exec(sentence) ?? [];
  if (title === undefined) return null;
  const agent = PROVIDERS.find((each) => providerName(each) === name) ?? null;
  if (name !== undefined && !agent) return null;
  const outcome = outcomeOf(rest.endsWith(QUOTES) ? rest.slice(0, -QUOTES.length) : rest);
  return outcome && { title, agent, outcome };
}

/** Whether a message reads as a report passed on from sub-sessions. */
export function isReport(text: string): boolean {
  return text.startsWith(REPORT_HEAD);
}

/** A report's text without the line that says it is one. */
export function reportBody(text: string): string {
  return (isReport(text) ? text.slice(REPORT_HEAD.length) : text).trim();
}

/** What a report's body says, sub-session by sub-session. */
export function reportParts(body: string): ReportPart[] {
  const parts: { sentence: string[]; reply: string[] }[] = [];
  let isGoingOn = false;
  for (const line of body.split('\n')) {
    const last = parts.at(-1);
    if (last && line.startsWith('>')) {
      last.reply.push(line);
      isGoingOn = false;
    } else if (line.trim() === '') {
      isGoingOn = false;
    } else if (last && isGoingOn) {
      last.sentence.push(line);
    } else {
      parts.push({ sentence: [line], reply: [] });
      isGoingOn = true;
    }
  }
  return parts.map(({ sentence, reply }) => {
    const words = sentence.join('\n');
    return { sentence: words, reply: reply.join('\n'), said: saidIn(words) };
  });
}

/** What the card shows of a report's text: each one's name, and what it said last. */
export function reportWords(text: string): string[] {
  return reportParts(reportBody(text)).flatMap(({ said, sentence, reply }) => [
    said?.title ?? sentence,
    reply,
  ]);
}
