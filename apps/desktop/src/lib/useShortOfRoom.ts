import { type RefObject, useLayoutEffect } from 'react';

/** What a fraction of a pixel, lost in measuring, may differ by. */
const TOLERANCE = 0.5;

/**
 * Marks an element `data-short` where it has not the room to show everything in it uncut. What is
 * to give way then, all of it at once, is up to its styles.
 */
export function markShortOfRoom(element: HTMLElement): void {
  const { style } = element;
  const own = style.cssText;
  element.removeAttribute('data-short');
  const has = element.getBoundingClientRect().width;
  style.flex = 'none';
  style.width = 'max-content';
  const needs = element.getBoundingClientRect().width;
  style.cssText = own;
  element.toggleAttribute('data-short', needs > has + TOLERANCE);
}

/** Keeps `data-short` right on an element, whatever becomes of its size and of what it holds. */
export function useShortOfRoom(ref: RefObject<HTMLElement | null>, isWanted = true): void {
  // Any render may have changed what it holds.
  useLayoutEffect(() => {
    if (isWanted && ref.current) markShortOfRoom(ref.current);
  });

  useLayoutEffect(() => {
    const element = ref.current;
    if (!isWanted || !element || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => markShortOfRoom(element));
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, isWanted]);
}
