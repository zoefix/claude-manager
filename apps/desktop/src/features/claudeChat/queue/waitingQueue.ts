// Messages written while Claude is busy wait in the daemon's queue, which sends them when the
// turn ends (`stage2.md`, 2 B): texts in a row go as one prompt, a message with photos goes
// alone. The list under the box shows that queue; these take entries back or send them now.
import * as daemon from '../viewer/daemonChat';

/** The daemon's queue holds this many (`cm-chat-proto` `limits`). */
export const MAX_WAITING = 20;

/**
 * Moves one entry back into the box: its text ahead of what is typed, its photos after the box's.
 * False, and nothing moves, when the box has no room for its photos.
 */
export function takeBack(tabId: string, entryId: string): boolean {
  return daemon.takeBack(tabId, entryId);
}

/** Drops one entry without sending it or putting it back. */
export function discard(tabId: string, entryId: string): void {
  daemon.discard(tabId, entryId);
}

/**
 * Moves the whole list back into the box in order, as the CLI's `↑` does, stopping before the
 * first entry whose photos no longer fit. Returns how many entries moved.
 */
export function takeBackAll(tabId: string): number {
  return daemon.takeBackAll(tabId);
}

/** Sends what waits without waiting for the turn: a running turn is stopped first. */
export function sendNow(tabId: string): void {
  daemon.sendNow(tabId);
}

/** Has the agent read what waits while it goes on with the turn. */
export function tellNow(tabId: string): void {
  void daemon.tellNow(tabId);
}
