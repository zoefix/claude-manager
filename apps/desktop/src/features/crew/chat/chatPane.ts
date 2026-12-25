// Which view of a conversation shows, the conversation or its terminal in its place, by its chat
// key. Each keeps its view for as long as the app runs.
import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { create } from 'zustand';
import type { ChatPane } from '@/features/claudeChat/chatModel';
import { hasTabTerminal } from '@/features/claudeChat/tabProvider';
import { useTerminalOpener } from '@/features/claudeChat/terminalOpeners';
import { fitTerminal, focusTerminal } from '@/features/terminal/terminalRegistry';
import { terminalKeyOf } from './HostTerminal';

const useChatPanes = create<{ panes: Readonly<Record<string, ChatPane>> }>()(() => ({
  panes: {},
}));

/** The view the conversation shows; the conversation itself until the person asks otherwise. */
export function useChatPane(chatKey: string): ChatPane {
  return useChatPanes((state) => state.panes[chatKey] ?? 'chat');
}

/** Shows the conversation as `pane`, now or whenever it opens next; never a terminal it has not. */
export function showPane(chatKey: string, pane: ChatPane): void {
  if (pane === 'terminal' && !hasTabTerminal(chatKey)) return;
  useChatPanes.setState((state) =>
    (state.panes[chatKey] ?? 'chat') === pane
      ? state
      : { panes: { ...state.panes, [chatKey]: pane } },
  );
}

/**
 * Every "show the terminal" of the chat under `chatKey` (a card that moved there, a command that
 * draws there, a menu to answer there) turns the conversation to its terminal.
 */
export function useOwnTerminal(chatKey: string): () => void {
  const open = useCallback(() => showPane(chatKey, 'terminal'), [chatKey]);
  useTerminalOpener(chatKey, open);
  return open;
}

/**
 * Which of a conversation's two views shows, and what switching does: the terminal comes the first
 * time it is asked for and then stays under the conversation, its screen and size kept, until the
 * view closes. The view switched to takes the keyboard; the one it opens with leaves it alone.
 * One that is no terminal (`canBeTerminal`) has the one view, whatever showed under its key before.
 */
export function usePaneView(chatKey: string, focusChat: () => void, canBeTerminal = true) {
  const kept = useChatPane(chatKey);
  const pane = canBeTerminal ? kept : 'chat';
  const showsTerminal = pane === 'terminal';
  const [hasTerminal, setHasTerminal] = useState(showsTerminal);
  if (showsTerminal && !hasTerminal) setHasTerminal(true);
  const [firstPane] = useState(pane);
  const [hasSwitched, setHasSwitched] = useState(false);
  if (pane !== firstPane && !hasSwitched) setHasSwitched(true);
  const shownPane = useRef(pane);
  const latestFocus = useRef(focusChat);
  latestFocus.current = focusChat;
  useLayoutEffect(() => {
    if (shownPane.current === pane) return;
    shownPane.current = pane;
    if (pane === 'terminal') {
      const key = terminalKeyOf(chatKey);
      fitTerminal(key);
      focusTerminal(key);
    } else {
      latestFocus.current();
    }
  }, [pane, chatKey]);
  return { pane, showsTerminal, hasTerminal: canBeTerminal && hasTerminal, hasSwitched };
}
