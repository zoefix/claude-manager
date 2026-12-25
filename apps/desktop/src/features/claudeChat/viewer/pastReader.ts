// What was said in a conversation that runs nowhere, for a tab that only shows it: the snapshot
// `chat.watch` begins with, after which nothing is watched. No sandbox is started for it: while
// the account is stopped, the daemon answers with what it kept.
import type { ChatOpened, ChatRef } from '@/gen/proto';
import { whyUnopened } from './chatViewer';
import { type DaemonLink, readerOf } from './daemonLink';
import { createDaemonChat } from './daemonState';
import { putDaemonChat } from './daemonStore';
import { firstView } from './providerStart';
import type { ViewerInput } from './viewerTypes';
import { endView } from './viewState';

const tokens = new WeakMap<DaemonLink, object>();

/** The tab shows `chat` as one that is over, of which nothing came yet. */
export function beginPast(tabId: string, chat: ChatRef): void {
  putDaemonChat(tabId, createDaemonChat(chat, endView(firstView(tabId), 'bridge_ended')));
}

/** Whether `input` says more than a tab that only tells how its conversation ended. */
export function saysMore(input: ViewerInput): boolean {
  if (input.kind !== 'unopened') return true;
  const why = whyUnopened(input.code);
  return why !== 'nothing' && why !== 'asleep';
}

/** Shown as it is, one in which nothing was found would pass for a new conversation. */
function pastIn(opened: ChatOpened): ViewerInput {
  const isBlank =
    opened.kind === 'snapshot' && opened.items?.length === 0 && opened.earlier === undefined;
  return isBlank ? { kind: 'unopened', code: 'not_found' } : { kind: 'opened', opened };
}

/** Reads it from its end, unless that is on its way; `take` is given what came, or that none did. */
export function readPast(tabId: string, take: (input: ViewerInput) => void): void {
  const link = readerOf(tabId);
  if (!link?.isReader || link.watch !== null) return;
  const token = {};
  tokens.set(link, token);
  /** The one word it is asked for: with it, or without, the watch is done with. */
  const isAwaited = () => {
    if (readerOf(tabId) !== link || tokens.get(link) !== token) return false;
    tokens.delete(link);
    link.watch?.close();
    link.watch = null;
    return true;
  };
  const watch = link.calls.watch(
    { chat: link.chat, place: 'tab' },
    {
      onOpened: (opened) => {
        if (isAwaited()) take(pastIn(opened));
      },
      onEvents: () => {},
      onEnd: (error) => {
        if (isAwaited()) take({ kind: 'unopened', code: error.code });
      },
    },
  );
  // One that answers at once is done with before it is held.
  if (tokens.get(link) === token) link.watch = watch;
  else watch.close();
}
