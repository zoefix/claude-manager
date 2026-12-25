// What the person has Codex read while it works, in the preview. The turn that runs takes it in and
// reads it at its next step; one that is on its last words, a review or a compaction reads nothing
// more, and what they leave goes after them.
import type { QueuedMessage } from '@/gen/proto';
import type { MockRuntime } from '../runtime';
import type { ChatLog } from './chatLog';
import type { TabChat, Turn } from './tabChat';

/** The server says at once that it has a message. */
const TAKEN_MS = 150;
/** Codex takes a moment over each step. */
const STEP_MS = 600;

const reads = (tab: TabChat, turn: Turn | null): boolean =>
  turn !== null && tab.turn === turn && turn.reply === null && turn.order === undefined;

/** With the server already, which gives nothing back. */
export const isTaken = ({ stage }: QueuedMessage): boolean => stage === 'handed';

export class CodexTold {
  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
  ) {}

  /** `entries` go in ahead of what waits for the turn's end, behind what was told before them. */
  tell(tab: TabChat, entries: readonly QueuedMessage[]): void {
    const ids = new Set(entries.map(({ id }) => id));
    const others = tab.queue.filter(({ id }) => !ids.has(id));
    const told = entries.map((entry) => ({ ...entry, isFailed: false, stage: 'waiting' as const }));
    this.log.setQueue(tab, [
      ...others.filter(({ stage }) => stage !== undefined),
      ...told,
      ...others.filter(({ stage }) => stage === undefined),
    ]);
    const { turn } = tab;
    this.runtime.schedule(TAKEN_MS, () => {
      if (reads(tab, turn)) this.hand(tab, ids);
    });
    this.runtime.schedule(STEP_MS, () => {
      if (reads(tab, turn)) this.read(tab, ids);
    });
  }

  private hand(tab: TabChat, ids: ReadonlySet<string>): void {
    this.log.setQueue(
      tab,
      tab.queue.map((entry) => (ids.has(entry.id) ? { ...entry, stage: 'handed' } : entry)),
    );
  }

  /** Each is a row of the conversation, and the turn goes on. */
  private read(tab: TabChat, ids: ReadonlySet<string>): void {
    const read = tab.queue.filter(({ id }) => ids.has(id));
    this.log.setQueue(
      tab,
      tab.queue.filter(({ id }) => !ids.has(id)),
    );
    for (const { text, images } of read) {
      this.log.add(tab, { kind: 'user', text, images, fromQueue: true });
    }
  }
}
