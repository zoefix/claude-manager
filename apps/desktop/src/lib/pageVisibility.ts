import { useSyncExternalStore } from 'react';

/**
 * Nobody can see the page: its window is minimized, hidden or otherwise put away. A window that is
 * only behind another app, or open on a second screen while the person works elsewhere, is still
 * watched, so it is not unseen: its clocks and spinners keep showing that work goes on.
 */
export function isPageUnseen(): boolean {
  if (typeof document === 'undefined') return false;
  return document.visibilityState === 'hidden';
}

/** The window is not the one in front (or nobody can see it), as for a text field's caret. */
export function isPageInactive(): boolean {
  if (typeof document === 'undefined') return false;
  return isPageUnseen() || !document.hasFocus();
}

/** Calls `onChange` whenever the page may have come into or gone out of sight. */
export function subscribePageSight(onChange: () => void): () => void {
  document.addEventListener('visibilitychange', onChange);
  return () => document.removeEventListener('visibilitychange', onChange);
}

/** Calls `onChange` whenever the page may have come to the front or left it, or sight changed. */
function subscribePageActivity(onChange: () => void): () => void {
  const stopSight = subscribePageSight(onChange);
  window.addEventListener('focus', onChange);
  window.addEventListener('blur', onChange);
  return () => {
    stopSight();
    window.removeEventListener('focus', onChange);
    window.removeEventListener('blur', onChange);
  };
}

/** Marks the root while the page is unseen, where endless motion waits (ui/motion.css). */
export const UNSEEN = 'data-unseen';
/** Marks the root while the window is not in front, where a caret hides (auth/CodeField). */
export const INACTIVE = 'data-inactive';

/** Keeps `UNSEEN` and `INACTIVE` on `root` current from now on. */
export function markUnseenPage(root: HTMLElement): () => void {
  const mark = () => {
    root.toggleAttribute(UNSEEN, isPageUnseen());
    root.toggleAttribute(INACTIVE, isPageInactive());
  };
  mark();
  return subscribePageActivity(mark);
}

const isPageSeen = () => !isPageUnseen();

/** Whether anybody can see the page, kept current. */
export function usePageSeen(): boolean {
  return useSyncExternalStore(subscribePageSight, isPageSeen, () => true);
}
