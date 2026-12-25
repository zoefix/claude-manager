// Asking again, by itself, for a conversation's past that did not come: soon at first, then once
// a minute for as long as it takes; one that came with nothing, a few times only. The waits start
// over once something else keeps it away, and the connection coming back asks at once.
import { isSettled, type PastProblem } from './chatViewer';
import { type DaemonLink, readerOf } from './daemonLink';
import { daemonChatOf } from './daemonStore';

const WAITS_MS: readonly number[] = [1500, 3000, 6000, 12_000, 30_000];
const LAST_WAIT_MS = 60_000;
const MAX_NOTHING_TRIES = 3;

interface Retry {
  problem: PastProblem;
  /** Times asked since the waits last started over. */
  tries: number;
  timer: ReturnType<typeof setTimeout> | null;
}

type Ask = (tabId: string) => void;

const retries = new WeakMap<DaemonLink, Retry>();

function startOver(retry: Retry): void {
  if (retry.timer !== null) clearTimeout(retry.timer);
  retry.timer = null;
  retry.tries = 0;
}

function askAgain(tabId: string, link: DaemonLink, ask: Ask): void {
  if (readerOf(tabId) !== link) return;
  if (daemonChatOf(tabId)?.viewer.pastProblem) ask(tabId);
}

function begin(tabId: string, link: DaemonLink, problem: PastProblem, ask: Ask): Retry {
  const retry: Retry = { problem, tries: 0, timer: null };
  const stopListening = link.client.onConnectionChange((state) => {
    if (state !== 'connected') return;
    startOver(retry);
    askAgain(tabId, link, ask);
  });
  link.stopPast = () => {
    startOver(retry);
    stopListening();
    retries.delete(link);
    link.stopPast = null;
  };
  retries.set(link, retry);
  return retry;
}

/** Looks at the tab's past after anything its viewer was given, and has `ask` called in a while. */
export function followPast(tabId: string, ask: Ask): void {
  const link = readerOf(tabId);
  if (!link) return;
  const viewer = daemonChatOf(tabId)?.viewer;
  if (!viewer?.pastProblem || isSettled(viewer.pastProblem)) {
    link.stopPast?.();
    return;
  }
  if (viewer.loadingEarlier !== null || viewer.isOpening) return;
  const problem = viewer.pastProblem;
  const retry = retries.get(link) ?? begin(tabId, link, problem, ask);
  if (retry.problem !== problem) {
    retry.problem = problem;
    startOver(retry);
  }
  if (retry.timer !== null) return;
  if (problem === 'nothing' && retry.tries >= MAX_NOTHING_TRIES) return;
  retry.timer = setTimeout(() => {
    retry.timer = null;
    retry.tries += 1;
    askAgain(tabId, link, ask);
  }, WAITS_MS[retry.tries] ?? LAST_WAIT_MS);
}
