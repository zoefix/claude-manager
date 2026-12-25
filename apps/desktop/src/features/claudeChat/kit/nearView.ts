// Tells when an element is about to be seen, for what is only worth fetching then.

/** How far ahead of the edge of what scrolls: about a screen. */
const AHEAD = '600px 0px';

/** What scrolls `element`; null for the page. */
function scrollerOf(element: Element): Element | null {
  for (let up = element.parentElement; up; up = up.parentElement) {
    const { overflowY } = getComputedStyle(up);
    if (overflowY === 'auto' || overflowY === 'scroll') return up;
  }
  return null;
}

/** Says each time whether `element` is near what is seen; returns what ends that. */
export function watchNear(element: Element, onChange: (isNear: boolean) => void): () => void {
  if (typeof IntersectionObserver === 'undefined') {
    onChange(true);
    return () => {};
  }
  const observer = new IntersectionObserver(
    (entries) => {
      const last = entries.at(-1);
      if (last) onChange(last.isIntersecting);
    },
    { root: scrollerOf(element), rootMargin: AHEAD },
  );
  observer.observe(element);
  return () => observer.disconnect();
}
