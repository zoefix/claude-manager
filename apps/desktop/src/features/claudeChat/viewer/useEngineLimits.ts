// What a tab on the daemon's engine can do only once the daemon says so: skipping a question
// card needs its `skipQuestions`, going back to a message needs the CLI's version (`cli`, in the
// desktop's frame) where the agent does not copy conversations itself. The views ask here, and say so rather than offer what would fail. A tab on
// the app's own engine can do all of it, as before.
import { useChatStore } from '../chatStore';
import { copiesConversations } from '../provider';
import { useTabProvider } from '../tabProvider';
import { canSkipQuestions } from './daemonCommands';

/** Whether a question card may be skipped. */
export function useCanSkip(tabId: string): boolean {
  const isOnDaemon = useChatStore((state) => state.viewers[tabId] !== undefined);
  return !isOnDaemon || canSkipQuestions(tabId);
}

/**
 * Whether going back to a message (edit and resend, rewind the conversation, fork) waits on the
 * CLI's version, which the daemon's first frame brings; each message's place in the record
 * (`ref`) comes with the message.
 */
export function useIsBranchingUnsupported(tabId: string): boolean {
  const needsNoVersion = copiesConversations(useTabProvider(tabId));
  return useChatStore(
    (state) =>
      !needsNoVersion && state.viewers[tabId] !== undefined && state.chats[tabId]?.cli === null,
  );
}
