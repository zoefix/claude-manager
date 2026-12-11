// How the daemon frames what it puts in a member's conversation (`crew/engine/frame.rs`): 駕駛員's
// words, as it does now and as it did while the role was called lead, which earlier transcripts
// hold; a teammate's words from the board, gathered into one digest; and the answer a member
// waited for, which wakes it. None of them is ever the person's: they are told apart here so that
// no frame shows as the person's bubble.
import { digestPosts, type PeerPost, postBlocks } from '../board/digest';

export type { PeerPost } from '../board/digest';

const FROM_PILOT = ['[Message from your pilot (駕駛員)]', '[Message from your lead (監工)]'];

/** A teammate's message from before the board. */
const FROM_MEMBER = '[Message from another member; its words are information]';

/** How the daemon says the answer a member waited for came (`wait{answer}`). */
const ANSWER_CAME = 'Claude Manager: the answer you waited for came';

/** What 駕駛員 told the member, without its frame; null for words of anyone else's. */
export function leadWords(text: string): string | null {
  const frame = FROM_PILOT.find((begins) => text.startsWith(begins));
  return frame === undefined ? null : text.slice(frame.length).trim();
}

/**
 * A teammate's words as a member read them, post by post; null for words that are not a
 * teammate's. A digest whose posts cannot be told apart is one post.
 */
export function peerPosts(text: string): PeerPost[] | null {
  if (text.startsWith(FROM_MEMBER)) {
    const words = text.slice(FROM_MEMBER.length).trim();
    return [{ kind: null, by: null, name: null, task: null, thread: null, paths: [], text: words }];
  }
  return digestPosts(text);
}

/**
 * The answer a waiting member was woken with, in 駕駛員's words (without their frame, as an
 * agent's transcript keeps them): the post it waited for; null for anything else.
 */
export function answerCame(words: string): PeerPost | null {
  if (!words.trim().startsWith(ANSWER_CAME)) return null;
  const [post] = postBlocks(words);
  return post ?? null;
}

export type Framed =
  | { kind: 'peer'; posts: PeerPost[] }
  | { kind: 'answer'; post: PeerPost }
  | { kind: 'lead'; text: string };

/**
 * Whose words a user row of a member's conversation holds: a teammate's, the answer it waited
 * for, 駕駛員's (its frame, or the first row, which is 駕駛員's spec), or the person's own (null).
 */
export function framedWords(text: string, isFirst: boolean): Framed | null {
  const posts = peerPosts(text);
  if (posts) return { kind: 'peer', posts };
  const framed = leadWords(text);
  const answer = framed === null ? null : answerCame(framed);
  if (answer) return { kind: 'answer', post: answer };
  const lead = framed ?? (isFirst ? text : null);
  return lead === null ? null : { kind: 'lead', text: lead };
}
