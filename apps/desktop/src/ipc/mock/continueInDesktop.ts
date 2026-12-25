// `conversations.continueInDesktop` in the preview: the tab's conversation ends, and the
// stand-in Claude Desktop has it a moment later. `?continueInDesktop=` names another answer of
// Claude Desktop's, such as `notSignedIn`.
import { commandOf } from '@/features/accounts/accountStatus';
import type { Methods } from '../methods';
import type { DesktopAnswer, InstanceId } from '../types';
import type { MockChatHosts } from './chatHosts';
import type { MockTabChats } from './chats/tabChats';
import { checkedSession, checkNotOpen, openPlaceOf, takenByDesktop } from './conversations';
import type { MockRuntime } from './runtime';

const ANSWERS: readonly DesktopAnswer[] = [
  'opened',
  'notSignedIn',
  'signInExpired',
  'refused',
  'noRecord',
  'atWork',
  'declined',
  'failed',
  'closed',
  'silent',
];
/** Ending it here and Claude Desktop opening it, in the preview. */
const HANDING_MS = 1600;

export function desktopAnswerFromUrl(): DesktopAnswer {
  if (typeof window === 'undefined') return 'opened';
  const value = new URLSearchParams(window.location.search).get('continueInDesktop');
  return ANSWERS.find((answer) => answer === value) ?? 'opened';
}

export interface ContinueInDesktopDeps {
  tabs: MockTabChats;
  hosts: MockChatHosts;
  /** Whether the account's Claude Desktop is up. */
  isOpen(instance: InstanceId): boolean;
  answer: DesktopAnswer;
}

type Handler = (
  params: Methods['conversations.continueInDesktop']['params'],
) => Promise<Methods['conversations.continueInDesktop']['result']>;

/** Refuses in the daemon's order: nothing ends before the last of what may refuse it. */
export function continueInDesktopHandler(
  runtime: MockRuntime,
  { tabs, hosts, isOpen, answer }: ContinueInDesktopDeps,
): Handler {
  return async ({ instance, session, stop = false }) => {
    checkedSession(runtime, session);
    const entry = runtime.findInstance(instance);
    if (entry.status.state.kind !== 'running') {
      runtime.fail('instance_not_running', 'The sandbox is not running', {
        account: commandOf(entry),
      });
    }
    const { id } = entry.instance;
    const open = openPlaceOf(runtime, session);
    const isThereAlready = open?.desktop === true && open.instance === id;
    if (!isThereAlready) checkNotOpen(runtime, id, session, stop);
    const chat = tabs.all().find((tab) => tab.chat.session === session);
    if (chat && (chat.turn !== null || chat.asking !== null) && !stop) {
      runtime.fail('conversation_in_use', 'the conversation is open', { place: 'linux' });
    }
    if (!isOpen(id)) runtime.fail('not_found', 'Claude Desktop is not open', { app: 'claude' });
    if (chat) hosts.end(chat.host);
    await runtime.sleep(runtime.options.live ? HANDING_MS : 0);
    if (answer === 'opened') {
      hosts.wentToDesktop(session);
      takenByDesktop(runtime, id, session);
    }
    return { answer };
  };
}
