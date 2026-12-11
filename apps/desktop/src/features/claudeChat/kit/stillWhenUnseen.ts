// Motion that runs forever (spinners, sweeps, breathing labels) costs a frame every refresh, and
// every frame of this see-through window is composited again by the system. Such an element is
// marked `data-still` while nobody can see it, scrolled away or in a window that is minimized or
// hidden, and its stylesheet pauses it there. A window behind another app is still watched.
import { isPageUnseen, subscribePageSight } from '@/lib/pageVisibility';

export const STILL = 'data-still';
/** A little ahead of the edge, so motion is already running when it scrolls into view. */
const MARGIN = '64px';

const watched = new Set<Element>();
const offscreen = new WeakSet<Element>();
let observer: IntersectionObserver | null = null;
let stopSight: (() => void) | null = null;

function mark(element: Element): void {
  element.toggleAttribute(STILL, isPageUnseen() || offscreen.has(element));
}

function markAll(): void {
  for (const element of watched) mark(element);
}

function sharedObserver(): IntersectionObserver | null {
  if (typeof IntersectionObserver === 'undefined') return null;
  observer ??= new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) offscreen.delete(entry.target);
        else offscreen.add(entry.target);
        mark(entry.target);
      }
    },
    { rootMargin: MARGIN },
  );
  return observer;
}

/**
 * A ref for an element whose animations should wait while nobody can see it: React calls it with
 * the element, and calls what it returns once the element goes.
 */
export function stillWhenUnseen(element: Element | null): (() => void) | undefined {
  if (!element) return undefined;
  stopSight ??= subscribePageSight(markAll);
  watched.add(element);
  sharedObserver()?.observe(element);
  mark(element);
  return () => {
    watched.delete(element);
    offscreen.delete(element);
    element.removeAttribute(STILL);
    observer?.unobserve(element);
    if (watched.size > 0) return;
    stopSight?.();
    stopSight = null;
  };
}
