// The board's posts as the daemon puts them in a member's conversation (docs/crew-board.md〈送達〉):
// each one between an opening and a closing line that carry the same boundary, so words inside a
// post can never open or close another. Who wrote it, its kind, thread and paths are on the
// opening line; its words are data, shown as written. Between posts only Claude Manager writes:
// that the posts are the answer a member waited for, and how many more wait on the board.
import type { CrewPostKind } from '@/ipc/types';

/** Who wrote a post a member read: a member by its card's name, 駕駛員, the person or the system. */
export type PeerBy = 'member' | 'lead' | 'you' | 'system';

/** One teammate's post as a member read it. */
export interface PeerPost {
  kind: CrewPostKind | null;
  by: PeerBy | null;
  /** With `member`: its card's name. */
  name: string | null;
  task: string | null;
  thread: string | null;
  paths: string[];
  text: string;
}

/** A board digest as a member read it. */
export interface Digest {
  posts: PeerPost[];
  /** Claude Manager said its posts are the answer the member waited for, which wakes it. */
  isAnswerCame: boolean;
  /** How many more posts for the member wait on the board than the digest could hold. */
  more: number;
}

/** The digest's first line (`[Crew board] Claude Manager brings you posts…`). */
export const DIGEST_HEAD = '[Crew board]';

/** Claude Manager's line, outside any post, before the answer a waiting member is woken with. */
const ANSWER_CAME =
  /^The answer you waited for came, in board thread [a-z][0-9a-z]*: go on with your task\.$/;
/** Claude Manager's line, after the posts, when more wait than one digest holds. */
// A member without the `board` tool is told they come in the next digest.
const MORE =
  /^(\d+) more posts? for you (?:are|is) on the board: (?:board \(op read\) gives them|they come in the next digest)\.$/;

/** `<<<post p1a2b3c4d5e6-0f1e2d3c4b5a kind=… from="…" …>>>` on a line of its own. */
const OPENING =
  /^<<<post (([a-z][0-9a-f]+)-[0-9a-f]{12}) ((?:[a-z]+=(?:"[^"\n]*"|[^\s">]+) ?)*)>>>$/;
const ATTRIBUTE = /([a-z]+)=(?:"([^"\n]*)"|([^\s">]+))/g;
const KINDS: readonly CrewPostKind[] = [
  'question',
  'answer',
  'warning',
  'claim',
  'decision',
  'system',
];

/** The names the daemon writes for those who are not a member. */
const FIXED: Readonly<Record<string, PeerBy>> = {
  'the pilot': 'lead',
  'the person': 'you',
  'Claude Manager': 'system',
};

function postOf(attributes: string, lines: readonly string[]): PeerPost {
  const found = new Map<string, string>();
  for (const [, name, quoted, bare] of attributes.matchAll(ATTRIBUTE)) {
    if (name && !found.has(name)) found.set(name, quoted ?? bare ?? '');
  }
  const from = found.get('from')?.trim() ?? '';
  const fixed = FIXED[from];
  const paths = (found.get('paths') ?? '')
    .split(', ')
    .map((path) => path.trim())
    .filter((path) => path !== '');
  return {
    kind: KINDS.find((one) => one === found.get('kind')) ?? null,
    by: fixed ?? (from ? 'member' : null),
    name: fixed || !from ? null : from,
    task: found.get('task') || null,
    thread: found.get('thread') || null,
    paths,
    text: unescaped(lines.join('\n').trim()),
  };
}

/** A post's words as its writer wrote them: the daemon gives runs of `<` and `>` as `‹` and `›`. */
function unescaped(text: string): string {
  return text.replaceAll('‹‹‹', '<<<').replaceAll('›››', '>>>');
}

/** Words whose posts cannot be told apart, as one post of nobody known. */
export function plainPost(text: string): PeerPost {
  return { kind: null, by: null, name: null, task: null, thread: null, paths: [], text };
}

/** The post blocks in `text`, and the lines outside every block. */
function scan(text: string): { posts: PeerPost[]; outside: string[] } {
  const posts: PeerPost[] = [];
  const outside: string[] = [];
  let open: { end: string; attributes: string; lines: string[] } | null = null;
  for (const line of text.replace(/\r\n?/g, '\n').split('\n')) {
    if (open) {
      if (line === open.end) {
        posts.push(postOf(open.attributes, open.lines));
        open = null;
      } else open.lines.push(line);
      continue;
    }
    const opening = OPENING.exec(line);
    if (opening) open = { end: `<<<end ${opening[1]}>>>`, attributes: opening[3] ?? '', lines: [] };
    else outside.push(line);
  }
  if (open) posts.push(postOf(open.attributes, open.lines));
  return { posts, outside };
}

/**
 * Every post block in `text`, in order. A block ends only at the closing line with its own
 * boundary: a closing line with any other, or an opening line, inside its words is words. One
 * whose closing line never comes takes the rest of the text.
 */
export function postBlocks(text: string): PeerPost[] {
  return scan(text).posts;
}

/**
 * A board digest; null for any other text. Only a message that begins with the digest's own first
 * line is one: the same words further down are someone's words about it. Outside its posts only
 * Claude Manager writes, so only there its lines on a woken wait and on posts left over count.
 * A digest whose posts cannot be told apart is one post.
 */
export function readDigest(text: string): Digest | null {
  const normal = text.replace(/^\s+/, '');
  if (!normal.startsWith(DIGEST_HEAD)) return null;
  const firstBreak = normal.indexOf('\n');
  const { posts, outside } = scan(firstBreak < 0 ? '' : normal.slice(firstBreak + 1));
  let isAnswerCame = false;
  let more = 0;
  const words: string[] = [];
  for (const line of outside) {
    const said = line.trim();
    const left = MORE.exec(said);
    if (ANSWER_CAME.test(said)) isAnswerCame = true;
    else if (left) more = Number(left[1]);
    else words.push(line);
  }
  if (posts.length === 0) {
    const plain = words.join('\n').trim();
    if (plain) posts.push(plainPost(unescaped(plain)));
  }
  return { posts, isAnswerCame, more };
}
