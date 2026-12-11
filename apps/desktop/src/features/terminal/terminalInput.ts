// What a terminal takes from the person and hands its program: keys, pastes, an input method's
// text and images, with what the person types taking the size back from a phone first; and the
// sizes it reports, but not those its host gave it.
import { WebLinksAddon } from '@xterm/addon-web-links';
import { resizeSession } from './daemonTerminal';
import { imagePaste } from './imagePaste';
import { inputMethodText } from './inputMethodText';
import { routeKey } from './keyboard';
import { takeSizeForTyping } from './phoneFit';
import { followDrawing } from './terminalCover';
import type { Entry } from './terminalEntries';
import { useTerminalStore } from './terminalStore';
import { isTypingKey, onTypedText } from './typing';

const PROMPT_CONTROLS = ['\r', '\n', '\x03', '\x04'];

/** Wires the terminal of `entry` to its program; returns what undoes it. */
export function wireInput(tabId: string, entry: Entry): () => void {
  const { terminal, element } = entry;
  /** Input for the program; what the terminal answers to replayed output never reaches it. */
  const send = (data: string | Uint8Array) => {
    if (!entry.isReplaying) entry.session?.write(data);
  };
  // What the person types takes the size back from a phone first; registered before the image
  // paste, which may stop a paste.
  const typing = () => takeSizeForTyping(tabId, entry);
  const stopTypedText = onTypedText(element, typing);

  const images = imagePaste({
    element,
    session: () => entry.session,
    pasteText: (text) => terminal.paste(text),
    enabled: () => {
      const tab = useTerminalStore.getState().tabs[tabId];
      return tab?.kind === 'claude' && tab.phase === 'ready';
    },
    onError: (error) => entry.target?.imageError?.(error),
  });
  entry.cancelImagePaste = images.invalidate;
  const stopInputMethodText = inputMethodText(element, (text) => {
    typing();
    terminal.input(text);
  });
  terminal.attachCustomKeyEventHandler((event) => {
    if (event.type === 'keydown' && event.key === 'Escape') entry.cancelImagePaste();
    const decision = routeKey(event, terminal.hasSelection());
    if (isTypingKey(event, decision)) typing();
    if (images.key(event)) return false;
    if (decision === 'app') return false;
    if (decision === 'terminal') return true;
    event.preventDefault();
    if (decision === 'copy') {
      const text = terminal.getSelection();
      terminal.clearSelection();
      if (text) entry.target?.copyText(text);
    } else {
      send(decision.send);
    }
    return false;
  });
  const input = terminal.onData((data) => {
    if (entry.isReplaying) return;
    if (images.input(data)) return;
    if (PROMPT_CONTROLS.some((control) => data.includes(control))) entry.cancelImagePaste();
    send(data);
  });
  const binary = terminal.onBinary((data) => {
    send(Uint8Array.from(data, (character) => character.charCodeAt(0)));
  });
  // Sizes a replay goes through were the program's long ago; it hears the one it ends at. Sizes
  // its host gives it are the program's already.
  const resize = terminal.onResize(({ cols, rows }) => {
    if (!entry.isReplaying && !entry.isHostSizing) resizeSession(tabId, entry, cols, rows);
  });
  const drawing = followDrawing(terminal);
  // One link handler for the terminal's lifetime, so reconnecting doesn't add another.
  terminal.loadAddon(
    new WebLinksAddon((event, url) => {
      event.preventDefault();
      entry.target?.openLink(url);
    }),
  );
  return () => {
    input.dispose();
    binary.dispose();
    resize.dispose();
    drawing.dispose();
    images.dispose();
    stopInputMethodText();
    stopTypedText();
  };
}
