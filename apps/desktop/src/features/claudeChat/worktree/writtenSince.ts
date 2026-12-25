// What the person wrote in a tab while its worktree was made: the messages that wait behind the
// first, and what its box holds.
import type { Draft } from '../branch/branchActions';
import { useChatStore } from '../chatStore';
import { readDraft, withoutMessage } from '../draft/draftStore';
import { sayEndLost } from '../viewer/backInBox';
import { isOthersWords } from '../viewer/daemonQueue';
import { isQueuePreview } from '../viewer/limits';

/** `first`, the message the tab was opened for, and all that was written there since. */
export function withWrittenSince(tabId: string, first: Draft): Draft {
  const waiting = useChatStore.getState().chats[tabId]?.waiting ?? [];
  const [, ...later] = waiting.filter(({ text }) => !isOthersWords(text));
  if (later.some(({ text }) => isQueuePreview(text))) sayEndLost();
  const box = readDraft(tabId);
  const images = [...later.flatMap((message) => message.images), ...box.images]
    .map(({ file }) => file)
    // One that another window sent is only shown here: its bytes are not at hand.
    .filter(({ size }) => size > 0);
  // The first is back in the box itself where it could not even wait.
  const typed = withoutMessage(box.text, first.text) ?? box.text;
  return {
    text: [first.text, ...later.map(({ text }) => text), typed]
      .filter((part) => part.trim() !== '')
      .join('\n\n'),
    images: [...new Set([...first.images, ...images])],
    files: [...new Set([...first.files, ...box.files])],
  };
}
