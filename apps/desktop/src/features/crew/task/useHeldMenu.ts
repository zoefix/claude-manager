import { useChatStore } from '@/features/claudeChat/chatStore';
import { useCloseMenu } from '@/features/claudeChat/useCloseMenu';
import type { TerminalPrompt } from '@/ipc/types';

/** A menu of Claude Code's own that holds a task's terminal, as its conversation's view knows it. */
export interface HeldMenu {
  /** What it shows, once the daemon read it off the screen. */
  prompt: TerminalPrompt | null;
  isClosing: boolean;
  /** Esc, as the terminal's own button: it picks nothing. */
  close: () => void;
}

export function useHeldMenu(chatKey: string): HeldMenu | undefined {
  const hasMenu = useChatStore((state) => state.chats[chatKey]?.terminalMenu === true);
  const prompt = useChatStore((state) => state.chats[chatKey]?.terminalPrompt ?? null);
  const menu = useCloseMenu(chatKey);
  if (!hasMenu) return undefined;
  return { prompt, isClosing: menu.isPending, close: () => void menu.close() };
}
