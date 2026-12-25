// What a conversation holds back, and whether its Claude Code took the conversation up yet, read
// from what the chat already holds of it (its viewer: status, desktop frame and queue).

import { useChatStore } from '@/features/claudeChat/chatStore';
import { saysHello } from '@/features/claudeChat/provider';
import type { ChatViewer } from '@/features/claudeChat/viewer/viewerTypes';
import type { QueuedMessage } from '@/gen/proto';

/** Keys of what the daemon sends: a goal's first message, the person's (`crew.sendGoal`). */
const LEAD_KEY = 'lead-';
/** The daemon's news of the tasks, which is no message of the person's. */
const NEWS_KEY = 'news-';

/**
 * - `starting`: the conversation runs but its Claude Code has not said hello yet (its folder
 *   trust prompt, its start): the daemon holds every message in the queue meanwhile.
 * - `ready`: Claude Code took it up.
 * - `unknown`: nothing says yet (no snapshot, or it ended), or nothing here ever does, as with an
 *   agent that says no hello: how the goal stands tells.
 */
export type ChatReadiness = 'starting' | 'ready' | 'unknown';

/**
 * Claude Code is ready once its plugin said hello to the daemon, which the desktop frame shows
 * as the plugin's version (the plugin always sends it), or once a turn runs. Before that a
 * desktop frame without the version, or messages held in the queue, mean it is starting.
 */
export function chatReadinessOf(viewer: ChatViewer | undefined): ChatReadiness {
  if (!viewer || viewer.epoch === null || !viewer.status.isLive) return 'unknown';
  if (viewer.status.turnStartedAt !== undefined) return 'ready';
  if (!saysHello(viewer.provider)) return 'unknown';
  if (viewer.desktop?.org.pluginVersion !== undefined) return 'ready';
  if (viewer.desktop === null && viewer.queue.length === 0) return 'unknown';
  return 'starting';
}

export function useChatReadiness(chatKey: string): ChatReadiness {
  return useChatStore((state) => chatReadinessOf(state.viewers[chatKey]?.viewer));
}

/** An entry the daemon put in: its own words, or the person's of `crew.sendGoal`. */
export function isLeadKey(key: string): boolean {
  return key.startsWith(LEAD_KEY);
}

/** Whether the daemon put the person's message `said` in under `key`, or they did themselves. */
export function isKeyOf(key: string, said: string): boolean {
  return key === said || (isLeadKey(key) && key.endsWith(`-${said}`));
}

/** A queued entry the person sees as theirs: what they sent, and the goal's own first message. */
export function isShownEntry(key: string | undefined): boolean {
  return !key?.startsWith(NEWS_KEY);
}

/**
 * Only what the person sent goes back to the box, and only until it is handed to Claude: words the
 * daemon sent for the goal (its first message, a change of leads) count as delivered once they
 * leave the queue, so withdrawing them would drop them.
 */
export function isWithdrawable(
  entry: Pick<QueuedMessage, 'key' | 'stage' | 'isFailed'>,
  isOwn: boolean,
): boolean {
  if (entry.key.startsWith(NEWS_KEY) || (isLeadKey(entry.key) && !isOwn)) return false;
  return entry.isFailed || entry.stage === undefined || entry.stage === 'waiting';
}
