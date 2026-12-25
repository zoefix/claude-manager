import { type RefObject, useLayoutEffect, useState } from 'react';

/**
 * Keeps a row whole and within its width: its `parts` step back to their marks one after another,
 * the first named first, until the rest fits. Those that did are the words of the row's
 * `data-folded`, and the answer; what stepping back looks like is up to the styles. They also say,
 * for `data-measured`, how little of a name that may end in an ellipsis is enough.
 */
export function useFolded(row: RefObject<HTMLElement | null>, parts: readonly string[]): string {
  const [folded, setFolded] = useState('');

  useLayoutEffect(() => {
    const element = row.current;
    if (!element) return;
    const settle = () => setFolded(fold(element, parts));
    settle();
    const contents = new MutationObserver(settle);
    contents.observe(element, { characterData: true, childList: true, subtree: true });
    const size = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(settle);
    size?.observe(element);
    return () => {
      contents.disconnect();
      size?.disconnect();
    };
  }, [row, parts]);

  return folded;
}

/** Tries it with ever more of its parts folded, all within one frame. */
function fold(row: HTMLElement, parts: readonly string[]): string {
  const { style } = row;
  const own = style.cssText;
  const has = row.getBoundingClientRect().width;
  row.toggleAttribute('data-measured', true);
  style.flex = 'none';
  style.width = 'max-content';
  let count = 0;
  const folded = () => parts.slice(0, count).join(' ');
  const isShort = () => {
    if (count > 0) row.dataset.folded = folded();
    else delete row.dataset.folded;
    // Not a fraction too little: a name short of one ends in an ellipsis already.
    return row.getBoundingClientRect().width > has;
  };
  while (isShort() && count < parts.length) count += 1;
  style.cssText = own;
  row.removeAttribute('data-measured');
  return folded();
}
