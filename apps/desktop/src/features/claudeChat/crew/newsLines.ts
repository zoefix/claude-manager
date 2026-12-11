// The news the daemon types in for 駕駛員 (`crew/news/text.rs`), read back into what each piece says,
// so that the person reads it in their language while Claude reads the English. `newsLines.json`
// (beside `crates/cm-crew-news`, which reads the same news for the phone's core) has each kind as
// the daemon says it, which the tests of every end hold to; a piece that reads otherwise is left
// as it came.

import { BOARD_LINE, BOARD_READERS, POST_READERS, readBoardLine } from './boardReaders';
import { at, ID, namedCount, READERS, REVIEW } from './newsReaders';
import type { NewsEntry, NewsLabel, NewsLines, NewsPart, NewsSaid } from './newsTypes';
import { VERIFY_READERS } from './verifyReaders';

export { namedCount } from './newsReaders';
export type * from './newsTypes';

const HEAD = /^\s*\[Crew update\]\n/;
const ABOUT = "News of this goal's tasks.";
const MORE = /^(\d+) more come after this\.$/;
const DATA_OPEN = /^<data ([\da-f]+)>$/;
const NEXT = 'Next: ';

/** A task's own id, which only tools name it by. */
const TASK_ID = new RegExp(` \\(${ID}\\)`, 'g');

/** What a line before a member's words says they are. */
const LABELS: Record<string, NewsLabel> = {
  'Options:': 'options',
  'Why:': 'why',
  'Its last lines:': 'lastLines',
  'Watched:': 'watched',
  'Seen:': 'seen',
  'Your note:': 'note',
  'Its last step:': 'step',
  "Their answer, the person's own words:": 'answer',
  'Its summary, as the person reads it first:': 'summary',
  'Paths:': 'paths',
};

/** Where a done task's report says what, inside its members' words. */
const SAID: readonly (readonly [string, NewsLabel])[] = [
  ['Conclusion: ', 'conclusion'],
  ['For you: ', 'forLead'],
  ['For the person: ', 'forBoss'],
  ['Report: ', 'report'],
];

/** The words that come first without a line saying what they are. */
function firstLabel(said: NewsSaid): NewsLabel | null {
  switch (said.kind) {
    case 'question':
    case 'userAnswered':
    case 'userDismissed':
      return 'question';
    case 'approval':
    case 'jobExited':
    case 'jobStopped':
    case 'jobUnknown':
      return 'command';
    case 'stopped':
      return 'detail';
    case 'resting':
    case 'restingUnknown':
    case 'unavailable':
    case 'handInWaits':
      return 'why';
    case 'handInRejected':
      return 'reason';
    case 'outsideScope':
      return 'files';
    case 'disksLow':
      return 'disks';
    case 'boardQuestion':
      return 'question';
    case 'boardPost':
    case 'boardAnswered':
      return 'post';
    default:
      return null;
  }
}

type Piece = { isData: boolean; text: string };

/** A line of the daemon's own that says something of the news it follows. */
function readLine(said: NewsSaid, line: string): boolean {
  if (said.kind === 'done') {
    const verdict = /^Verdict: (\S+), comments: (\d+)\.$/.exec(line);
    if (verdict) {
      said.verdict = verdict[1];
      said.comments = Number(verdict[2]);
      return true;
    }
    return new RegExp(`^read ${ID} for the whole report\\.$`).test(line);
  }
  if (said.kind === 'resting' || said.kind === 'restingUnknown' || said.kind === 'unavailable') {
    const tasks = /^Its tasks here wait and go on by themselves: (.+)\.$/.exec(line);
    if (tasks) said.count = namedCount(at(tasks, 1));
    return tasks !== null;
  }
  if (said.kind === 'quota') {
    if (line === 'New tasks on it wait for the reset.') said.isHeld = true;
    return (
      line === 'New tasks on it wait for the reset.' || line === 'New tasks still start on it.'
    );
  }
  if (said.kind === 'boardQuestion' || said.kind === 'boardPost') return readBoardLine(said, line);
  if (said.kind === 'quotaRunsOut') {
    const room = /^Cards with room now: (.+)\.$/.exec(line);
    if (room) said.room = at(room, 1).split(', ');
    else if (line === 'No card has room now.') said.room = [];
    else return false;
    return true;
  }
  return false;
}

/** A done task's report as its parts: its conclusion, what it says for whom. */
function reportParts(text: string): NewsPart[] {
  const parts: NewsPart[] = [];
  for (const line of text.split('\n')) {
    const found = SAID.find(([prefix]) => line.startsWith(prefix));
    const last = parts.at(-1);
    if (found) parts.push({ label: found[1], text: line.slice(found[0].length) });
    else if (last) last.text = `${last.text}\n${line}`;
    else parts.push({ label: null, text: line });
  }
  return parts;
}

function entryOf(pieces: readonly Piece[]): NewsEntry {
  const original = pieces
    .filter((piece) => piece.isData || !piece.text.startsWith(NEXT))
    .map((piece) => (piece.isData ? piece.text : piece.text.replace(TASK_ID, '')))
    .join('\n');
  const [head, ...rest] = pieces;
  const unknown: NewsEntry = { said: null, parts: [], original };
  if (!head || head.isData) return unknown;
  const parts: NewsPart[] = [];
  let said: NewsSaid | null = null;
  const review = REVIEW.exec(head.text);
  if (review) {
    said = { kind: 'review', title: at(review, 1) };
    if (at(review, 2)) parts.push({ label: null, text: at(review, 2) });
  } else {
    for (const [pattern, read] of [
      ...READERS,
      ...POST_READERS,
      ...VERIFY_READERS,
      ...BOARD_READERS,
    ]) {
      const match = pattern.exec(head.text);
      said = match ? read(match) : null;
      if (said) break;
    }
    const line = said ? null : BOARD_LINE.exec(head.text);
    if (line) {
      said = { kind: 'boardLine' };
      if (at(line, 1)) parts.push({ label: null, text: at(line, 1) });
    }
  }
  if (!said) return unknown;
  let label: NewsLabel | null = firstLabel(said);
  const answer: string[] = [];
  let isAnswer = false;
  for (const piece of rest) {
    if (piece.isData) {
      if (!piece.text) continue;
      if (said.kind === 'done' && label === null) parts.push(...reportParts(piece.text));
      else parts.push({ label, text: piece.text });
      label = null;
    } else if (piece.text.startsWith(NEXT)) {
      break;
    } else if (LABELS[piece.text]) {
      label = LABELS[piece.text] ?? null;
      isAnswer = label === 'answer';
    } else if (isAnswer && /^>( |$)/.test(piece.text)) {
      answer.push(piece.text.replace(/^> ?/, ''));
    } else if (!readLine(said, piece.text)) {
      parts.push({ label: null, text: piece.text });
    }
  }
  if (answer.length > 0) parts.push({ label: 'answer', text: answer.join('\n') });
  return { said, parts, original };
}

/** One of Claude Manager's own board posts (`system`) as what it says; what is not known here
 * stays as it came. */
export function postLines(text: string): NewsEntry {
  const pieces = text
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => ({ isData: false, text: line }));
  return entryOf(pieces);
}

/** A `[Crew update]` message as its pieces of news; null for any other text. */
export function newsLines(text: string): NewsLines | null {
  const normal = text.replace(/\r\n?/g, '\n');
  if (!HEAD.test(normal)) return null;
  const entries: NewsEntry[] = [];
  let more = 0;
  let pieces: Piece[] = [];
  let data: { end: string; lines: string[] } | null = null;
  const close = () => {
    if (pieces.length > 0) entries.push(entryOf(pieces));
    pieces = [];
  };
  for (const line of normal.replace(HEAD, '').split('\n')) {
    if (data) {
      if (line === data.end) {
        pieces.push({ isData: true, text: data.lines.join('\n').trim() });
        data = null;
      } else data.lines.push(line);
      continue;
    }
    const opened = DATA_OPEN.exec(line);
    const count = MORE.exec(line);
    if (opened) data = { end: `</data ${opened[1]}>`, lines: [] };
    else if (line.trim() === '') close();
    else if (count) more = Number(count[1]);
    else if (!(entries.length === 0 && pieces.length === 0 && line.startsWith(ABOUT))) {
      pieces.push({ isData: false, text: line });
    }
  }
  if (data) pieces.push({ isData: true, text: data.lines.join('\n').trim() });
  close();
  return { entries, more };
}
