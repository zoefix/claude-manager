// Sending what the composer holds. The daemon types it into the terminal's own box, as a person
// enters it (`stage2.md`), and queues it while Claude works.
import type { PendingImage } from './composerFiles';
import * as daemon from './viewer/daemonChat';

/**
 * Sends a message; false leaves it with the caller so nothing the person wrote is lost.
 * `isRelayed`: the app sends it on another's behalf and tries again later.
 */
export function sendMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  { isRelayed = false }: { isRelayed?: boolean } = {},
): Promise<boolean> {
  return daemon.sendMessage(tabId, text, images, { isRelayed });
}

/** What became of the box's contents. */
export type SendOutcome = 'sent' | 'queued' | 'kept' | 'full' | 'empty';

/**
 * Takes the tab's draft out, then sends it or, while busy, queues it. 'kept' and 'full' put it
 * back ahead of anything typed since. `now` also sends what waits at once, stopping a running
 * turn; `isTold` has the agent read it at the next step of one instead (`queue/tellNow.ts`).
 */
export function sendDraft(
  tabId: string,
  { now = false, isTold = false }: { now?: boolean; isTold?: boolean } = {},
): Promise<SendOutcome> {
  return daemon.sendDraft(tabId, now, isTold);
}
