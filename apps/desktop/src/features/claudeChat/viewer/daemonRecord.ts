// The chat part of a held tab's record when the daemon's engine runs it (`stage2.md`, 第 1 階段的
// record): version 2, only what this window shows. The daemon keeps the queue, the cards and what
// was seen; a version 1 record's waiting messages go to it (`daemonHandover.ts`). It reads the
// box too: a sub-session's report waits while the box holds words, pictures or files. What an
// older app kept to hand in on another's behalf (`outbox`) is the daemon's to send now, and is
// dropped.
import type { ChatPane, ChatState } from '../chatModel';
import { type ComposerDraft, readDraft } from '../draft/draftStore';
import {
  boundChatRecord,
  type CardRecord,
  EMPTY_CHAT_RECORD,
  type ParcelRecord,
  parseChatRecord,
  rewindRecord,
  type WaitingRecord,
} from '../hosting/chatRecord';
import type { RewindPoint } from '../rewind/rewindActions';
import { isRecord } from '../wireValues';

export const DAEMON_RECORD_VERSION = 2;

export interface DaemonChatRecord {
  v: typeof DAEMON_RECORD_VERSION;
  pane: ChatPane | null;
  draft: string;
  /** Choices on cards that only this window knew; none so far on this engine. */
  cards: CardRecord[];
  rewind: RewindPoint | null;
  /** Always empty now; kept so a record reads the same to an older app. */
  outbox: ParcelRecord[];
  /** The box holds pictures or files, which the record does not keep. */
  hasAttachments?: true;
}

/** What a record of either version says, bounded as version 1 is. */
export interface ReadRecord {
  record: DaemonChatRecord;
  /** A version 1 record's waiting messages, for the daemon to take. */
  waiting: WaitingRecord[];
}

function fromChecked(
  checked: ReturnType<typeof parseChatRecord>,
  hasAttachments: boolean,
): DaemonChatRecord {
  return {
    v: DAEMON_RECORD_VERSION,
    pane: checked.pane,
    draft: checked.draft,
    cards: checked.cards,
    rewind: checked.rewind,
    outbox: checked.outbox,
    ...(hasAttachments ? { hasAttachments: true as const } : {}),
  };
}

/** Whether the box holds pictures or files, whatever is written in it. */
export function hasAttachments(draft: ComposerDraft | undefined): boolean {
  return (draft?.images.length ?? 0) > 0 || (draft?.files.length ?? 0) > 0;
}

/** The chat part as another launch left it, of either version; anything unreadable is not there. */
export function readDaemonRecord(raw: unknown): ReadRecord {
  if (isRecord(raw) && raw.v === DAEMON_RECORD_VERSION) {
    // Version 1's checks and bounds, on the fields both versions have.
    const checked = parseChatRecord({ ...raw, v: 1, waiting: [] });
    return { record: fromChecked(checked, raw.hasAttachments === true), waiting: [] };
  }
  const checked = parseChatRecord(raw);
  return { record: fromChecked(checked, false), waiting: checked.waiting };
}

/** The chat part of the tab's record as things stand now, within version 1's bounds. */
export function daemonRecordOf(
  tabId: string,
  chat: Pick<ChatState, 'phase' | 'pane' | 'pendingRewind' | 'startPrompt'>,
): DaemonChatRecord {
  const draft = readDraft(tabId);
  // The terminal may show only for as long as it asks something before the conversation begins.
  const isInPane = chat.phase === 'active' && !chat.startPrompt;
  const bounded = boundChatRecord({
    ...EMPTY_CHAT_RECORD,
    pane: isInPane ? chat.pane : null,
    draft: draft.text,
    rewind: rewindRecord(chat.pendingRewind),
  });
  return fromChecked(bounded, hasAttachments(draft));
}
