// A conversation on the daemon's chat engine that is no terminal tab: a goal's 駕駛員 conversation,
// or an account's on one task. The chat's own viewer, link and watch, under a key of its own; the
// chat's transcript and cards read it as they read a tab. When another account takes it up its
// `chat` changes and the viewer starts afresh there.
import { useEffect, useLayoutEffect } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { SaidProvider } from '@/features/claudeChat/provider';
import { noteProvider } from '@/features/claudeChat/tabProvider';
import { DESKTOP_CAPABILITIES } from '@/features/claudeChat/viewer/chatContract';
import { forgetDaemonChat } from '@/features/claudeChat/viewer/daemonLeave';
import { linkOf, putLink } from '@/features/claudeChat/viewer/daemonLink';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import {
  changeDaemonChat,
  daemonChatOf,
  putDaemonChat,
} from '@/features/claudeChat/viewer/daemonStore';
import { noteDaemonTab } from '@/features/claudeChat/viewer/daemonTabs';
import { watchChat } from '@/features/claudeChat/viewer/daemonWatch';
import { isSameChat } from '@/features/claudeChat/viewer/decode';
import { forgetEngineFailure } from '@/features/claudeChat/viewer/engineFailure';
import { activateView, INITIAL_VIEW } from '@/features/claudeChat/viewer/viewState';
import { chatCalls } from '@/ipc/chat';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ChatRef } from '@/ipc/types';

const GOAL_KEY = 'crew-goal-';
const TASK_KEY = 'crew-task-';

/** The key the chat knows a goal's conversation by. */
export function leadChatKey(goal: string): string {
  return `${GOAL_KEY}${goal}`;
}

/** The key of a task's conversation, where an account does it. */
export function taskChatKey(task: string): string {
  return `${TASK_KEY}${task}`;
}

/**
 * Watches `chat` under `key`. The same conversation watched already stays as it is, or is
 * watched again if its watch ended (its Linux stopped, the connection dropped); another
 * account's conversation takes the place of the last, what shows staying until its snapshot comes.
 */
export function bindChat(key: string, client: DaemonClient, chat: ChatRef): void {
  const link = linkOf(key);
  if (link && isSameChat(link.chat, chat)) {
    if (link.watch === null) watchChat(key);
    return;
  }
  noteDaemonTab(key);
  forgetEngineFailure(key);
  // A new link closes the old one's watch: nothing the old conversation sends lands.
  putLink({
    tabId: key,
    calls: chatCalls(client),
    client,
    instance: chat.instance,
    host: '',
    // The app's own connection: the daemon gives it what a desktop window may do, cards included.
    capabilities: [...DESKTOP_CAPABILITIES],
    chat,
  });
  const held = daemonChatOf(key);
  if (held) {
    const isSame = isSameChat(held.viewer.chat, chat);
    changeDaemonChat(key, (state) => ({
      ...state,
      // A watch that ended left the view as a stopped tab's: it is a conversation again.
      view: { ...activateView(state.view), reason: null },
      viewer: isSame
        ? { ...state.viewer, isReopening: false, end: null }
        : {
            ...state.viewer,
            chat,
            epoch: null,
            next: 0,
            isReopening: false,
            end: null,
            following: null,
          },
    }));
  } else {
    putDaemonChat(key, createDaemonChat(chat, activateView(INITIAL_VIEW)));
  }
  watchChat(key);
}

/** Lets the conversation go: its watch closes and what the chat held of it goes. */
export function releaseChat(key: string): void {
  forgetDaemonChat(key);
  useChatStore.getState().remove(key);
  noteProvider(key, null);
}

/**
 * Watches the conversation under `key` for as long as it shows, on the account that runs it now: a
 * new `chat` (another took it up) watches the new one.
 */
export function useWatchedChat(
  key: string,
  chat: ChatRef | undefined,
  /** The goal's or task's state: taken up again it is watched again, even on the same account. */
  state?: string,
  /** Whose agent it is with: what the chat shows and says of it follows from that. */
  provider?: SaidProvider,
): string {
  const client = useDaemon();
  const instance = chat?.instance;
  const session = chat?.session;
  // Before anything of it is drawn.
  useLayoutEffect(() => noteProvider(key, provider), [key, provider]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new state is the moment to look again.
  useEffect(() => {
    // The view it moved from, if any, let go of it only now.
    noteProvider(key, provider);
    if (!instance || !session) return;
    bindChat(key, client, { instance, session });
  }, [client, key, instance, session, state, provider]);
  useEffect(() => holdChat(key), [key]);
  return key;
}

/** How many views watch each conversation: the last to go lets it go. */
const holders = new Map<string, number>();

/** Keeps the conversation until the returned call; it goes with the last view that kept it. */
export function holdChat(key: string): () => void {
  holders.set(key, (holders.get(key) ?? 0) + 1);
  return () => {
    const left = (holders.get(key) ?? 1) - 1;
    if (left > 0) {
      holders.set(key, left);
      return;
    }
    holders.delete(key);
    releaseChat(key);
  };
}
