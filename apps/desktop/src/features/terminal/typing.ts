// What counts as the person typing in a terminal: keys for its program, pastes, an input method's
// text. Mouse and focus reports, and xterm's answers to the program's own queries, reach the
// program through `onData` too, but never through these.
import type { KeyDecision } from './keyboard';

/** Keys that only change what other keys type. */
const MODIFIERS = new Set([
  'Alt',
  'AltGraph',
  'CapsLock',
  'Control',
  'Fn',
  'FnLock',
  'Hyper',
  'Meta',
  'NumLock',
  'OS',
  'ScrollLock',
  'Shift',
  'Super',
  'Symbol',
  'SymbolLock',
]);

/** An input method's own key events, which only compose: its text comes once committed. */
const COMPOSING_KEY = 229;

type TypedKey = Pick<KeyboardEvent, 'type' | 'key' | 'isComposing' | 'keyCode'>;

/** Whether a key pressed in the terminal types for its program, as `routeKey` sent it on. */
export function isTypingKey(event: TypedKey, decision: KeyDecision): boolean {
  if (event.type !== 'keydown' || event.isComposing || event.keyCode === COMPOSING_KEY) {
    return false;
  }
  if (MODIFIERS.has(event.key)) return false;
  return decision !== 'app' && decision !== 'copy';
}

/**
 * Calls `onTyping` as a paste or an input method's committed text comes into `element`, before
 * the terminal sends it. Registered before anything that may stop a paste. Returns what stops it.
 */
export function onTypedText(element: HTMLElement, onTyping: () => void): () => void {
  // Capturing runs before xterm's listeners on its textarea.
  element.addEventListener('paste', onTyping, true);
  element.addEventListener('compositionend', onTyping, true);
  return () => {
    element.removeEventListener('paste', onTyping, true);
    element.removeEventListener('compositionend', onTyping, true);
  };
}
