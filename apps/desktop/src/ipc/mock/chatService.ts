// The daemon's chat service in the preview: what `chat.hello` says it can do, and the watch of a
// conversation none of the mock's runs (`chats/tabChats.ts` for the tabs, `crew/leadChats.ts`
// for the 駕駛員 conversations).
import type { ChatWatch, ChatWatchHandlers } from '../client';
import { apiError } from '../errors';
import type { MethodName } from '../methods';
import type { Capability, ChatHello, ChatHelloReply, WatchChatParams } from '../types';
import type { MockRuntime } from './runtime';

type AnyHandler = (params: unknown) => unknown;

/** What a daemon that runs desktop tabs can do beyond the base contract. */
const CAPABILITIES: Capability[] = [
  'images',
  'queue',
  'planModes',
  'fullAccess',
  'itemText',
  'history',
  'slashCommands',
  'tasks',
  'subSessions',
  'terminal',
  'desktopControls',
  'imageParts',
  'skipQuestions',
  'retry',
  'takeOver',
  'codex',
];

export function chatHelloHandlers(): Partial<Record<MethodName, AnyHandler>> {
  const hello = (params: unknown): ChatHelloReply => {
    const { capabilities: asked } = params as ChatHello;
    // Codex is there only for a window that knows it.
    const isSaid = (each: Capability) => each !== 'codex' || asked.includes(each);
    return { protocol: 1, minProtocol: 1, capabilities: CAPABILITIES.filter(isSaid) };
  };
  return { 'chat.hello': hello };
}

/** `chat.watch` of a conversation the daemon does not run: it ends, as `not_found`. */
export function missingWatch(
  runtime: MockRuntime,
  params: WatchChatParams,
  handlers: ChatWatchHandlers,
): ChatWatch {
  let isOver = false;
  const cancel = runtime.schedule(runtime.options.latency, () => {
    if (isOver) return;
    isOver = true;
    handlers.onEnd(
      apiError('not_found', `conversation ${params.chat.session} was not found`, {
        what: 'conversation',
      }),
    );
  });
  return {
    viewer: () => null,
    close() {
      isOver = true;
      cancel();
    },
  };
}
