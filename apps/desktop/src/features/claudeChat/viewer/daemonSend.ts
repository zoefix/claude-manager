// Sending in a tab on the daemon's engine: a message goes as one `send`, which the daemon types into
// the terminal, or queues while Claude works. One the connection drops under may have gone all the
// same: what is known of it, and what then becomes of it, is `unsureSend.ts`'s.
import type { ApiError, SendWhen } from '@/gen/proto';
import { withAttachments } from '../attachmentNote';
import { useChatStore } from '../chatStore';
import { MAX_PROMPT_CHARS, type PendingFile, type PendingImage } from '../composerFiles';
import type { SendOutcome } from '../composerSend';
import { type ComposerDraft, readDraft, release, takeDraft, type Went } from '../draft/draftStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { takesCommands } from '../provider';
import { slashRoute } from '../slashRoutes';
import { tabProvider } from '../tabProvider';
import { openTerminalElsewhere } from '../terminalOpeners';
import { putBack } from './backInBox';
import { noteRefusal, tryCommand } from './daemonCommands';
import { addFile } from './daemonContent';
import { actionKey } from './daemonLink';
import { sayQueueFull, sendNow } from './daemonQueue';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { addImages } from './messageImages';
import { foundIn, sinceWhen } from './sendState';
import { notePress } from './unsureNotices';
import { askBeforePress, askBeforeSending, eitherOf, keepUnsure } from './unsureSend';
import { whileUnderWay } from './wordsUnderWay';

const store = () => useChatStore.getState();

/**
 * What became of a message handed to the daemon. `kept`: the conversation says why. `went`: how it
 * went, when the daemon may have it all the same. `refused`: why the daemon would not take it.
 */
export type Handed = 'sent' | 'queued' | 'kept' | 'full' | { went: Went } | { refused: ApiError };

/**
 * Hands one message to the daemon: its pictures and files first, then the `send`, which names the
 * files after the words. `now` stops a running turn and sends it next, `nextStep` goes into that.
 * One that may have gone before goes under its `key` again.
 */
export async function handMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  {
    files = [],
    when = 'queue',
    key = actionKey('send'),
  }: { files?: readonly PendingFile[]; when?: SendWhen; key?: string } = {},
): Promise<Handed> {
  const ids = await addImages(tabId, images);
  if (!ids) return 'kept';
  const paths: string[] = [];
  for (const file of files) {
    const added = await addFile(tabId, file);
    if (added.path === null) {
      store().notify(tabId, added.isDiskFull ? 'disk_full' : 'file_failed', '');
      return 'kept';
    }
    paths.push(added.path);
  }
  const message = withAttachments(text, paths);
  // Cut, it could end in half a path or note: it stays whole, for the person to shorten.
  if (message.length > MAX_PROMPT_CHARS) {
    store().notify(tabId, 'message_too_long', '');
    return 'kept';
  }
  const at = sinceWhen(tabId, message);
  const epoch = daemonChatOf(tabId)?.viewer.epoch ?? null;
  const action = { kind: 'send', text: message, images: ids, when } as const;
  const outcome = await tryCommand(tabId, 'send', action, key);
  if ('result' in outcome) return outcome.result.outcome === 'queued' ? 'queued' : 'sent';
  const { error, isUnsure } = outcome;
  if (error.code === 'busy' && error.params?.reason === 'queueFull') return 'full';
  return isUnsure ? { went: { key, sent: message, at, epoch } } : { refused: error };
}

/** How a message went that the daemon may have all the same: this time, or `before`. */
function unsureOf(handed: Exclude<Handed, string>, before: Went | undefined): Went | undefined {
  if ('went' in handed) return eitherOf(before, handed.went);
  // It did not go this time, with no connection: what became of it before is no clearer.
  return handed.refused.code === 'disconnected' ? before : undefined;
}

async function handPress(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  isRelayed: boolean,
): Promise<boolean> {
  const again = isRelayed ? {} : await askBeforePress(tabId, text);
  if (typeof again === 'boolean') return again;
  const { key, before } = again;
  const handed = await handMessage(tabId, text, images, key ? { key } : {});
  if (handed === 'full' && !isRelayed) sayQueueFull();
  if (typeof handed === 'string') return handed === 'sent' || handed === 'queued';
  if (isRelayed) return false;
  const went = unsureOf(handed, before);
  if (went && foundIn(tabId, went)) return true;
  if (went) changeDaemonChat(tabId, (state) => notePress(state, went));
  else if ('refused' in handed) noteRefusal(tabId, handed.refused);
  return false;
}

/** One press of a button at a time: another while its message goes waits for the same answer. */
const pressing = new Map<string, Promise<boolean>>();

/** `sendMessage` for this engine: true once the daemon took it, sent or queued. */
export function sendMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  { isRelayed = false }: { isRelayed?: boolean } = {},
): Promise<boolean> {
  if (isRelayed) return handPress(tabId, text, images, true);
  const press = `${tabId}\n${text}`;
  const running = pressing.get(press);
  if (running) return running;
  const sending = handPress(tabId, text, images, false).finally(() => pressing.delete(press));
  pressing.set(press, sending);
  return sending;
}

/** Hands over what the box held; what the daemon does not have for sure goes back in the box. */
async function handDraft(
  tabId: string,
  taken: ComposerDraft,
  when: SendWhen,
): Promise<Exclude<SendOutcome, 'empty'>> {
  const again = await askBeforeSending(tabId, taken);
  if (typeof again === 'string') return again;
  const { draft, key, before } = again;
  const { files, images } = draft;
  const options = { files, when, ...(key ? { key } : {}) };
  const handed = await handMessage(tabId, draft.text.trim(), images, options);
  if (handed === 'sent' || handed === 'queued') return handed;
  if (typeof handed === 'string') {
    putBack(tabId, draft);
    return handed;
  }
  const went = unsureOf(handed, before);
  const found = went ? foundIn(tabId, went) : null;
  if (found) return found;
  if (went) keepUnsure(tabId, draft, went);
  else {
    putBack(tabId, draft);
    if ('refused' in handed) noteRefusal(tabId, handed.refused);
  }
  return 'kept';
}

/** `sendDraft` for this engine: the box's contents go to the daemon, which queues them if busy. */
export async function sendDraft(
  tabId: string,
  isNow: boolean,
  isTold = false,
): Promise<SendOutcome> {
  const chat = store().chats[tabId];
  if (chat?.phase !== 'active') return 'kept';
  const draft = readDraft(tabId);
  const text = draft.text.trim();
  if (text === '' && draft.images.length === 0 && draft.files.length === 0) {
    if (isNow && chat.waiting.length > 0) sendNow(tabId);
    return 'empty';
  }
  const taken = takeDraft(tabId);
  const when = isNow ? 'now' : isTold ? 'nextStep' : 'queue';
  const handed = await whileUnderWay(tabId, handDraft(tabId, taken, when));
  if (handed === 'kept' || handed === 'full') return handed;
  release(taken.images);
  // Sent: a launch after this one must not find it in the box again.
  noteRecordChange(tabId, true);
  // One that waits its turn in the queue has nothing to show there yet.
  const isCommand = handed === 'sent' && takesCommands(tabProvider(tabId));
  const opensScreen = isCommand && slashRoute(text, chat.commands) === 'terminal';
  if (opensScreen && !openTerminalElsewhere(tabId)) store().showPane(tabId, 'terminal');
  return handed;
}
