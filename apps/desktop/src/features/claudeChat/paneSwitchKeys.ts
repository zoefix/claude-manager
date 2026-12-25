import { type RefObject, useEffect, useRef } from 'react';
import { isShown } from './kit/isShown';

/** The keys that flip between a conversation's chat and its terminal, written the macOS way. */
export const PANE_SWITCH_KEYS = '⌃`';

/**
 * Whether the switch answers the keys: on screen, and not in a part of the page that is out of
 * reach (a view on its way out, or what lies under a modal).
 */
function isAtHand(element: Element | null): boolean {
  return element !== null && isShown(element) && element.closest('[inert]') === null;
}

/** Ctrl+` does `flip` while `control`, what it stands for, is at hand. */
export function usePaneSwitchKeys(control: RefObject<Element | null>, flip: () => void): void {
  const latest = useRef(flip);
  latest.current = flip;
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (event.code !== 'Backquote' || !isAtHand(control.current)) return;
      event.preventDefault();
      event.stopPropagation();
      latest.current();
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, [control]);
}
