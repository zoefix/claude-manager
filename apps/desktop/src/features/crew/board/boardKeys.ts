// The board by keyboard, as the task list goes: ↑ ↓ Home End walk the pinned decisions and the
// threads, Return opens one at the side.
import type { KeyboardEvent } from 'react';
import { mayMove } from '../motion/motion';

const WALKED = '[data-decision-open], [data-thread-open]';

/** Whether the key was the board's. */
export function boardKey(event: KeyboardEvent<HTMLElement>): void {
  const from = event.target as HTMLElement;
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
  if (!from.matches(WALKED)) return;
  if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return;
  const rows = [...event.currentTarget.querySelectorAll<HTMLElement>(WALKED)].filter(
    (row) => !row.closest('[data-exiting], [inert]'),
  );
  const at = rows.indexOf(from);
  if (at < 0) return;
  // At an end the key still belongs to the list, so the column never scrolls instead.
  event.preventDefault();
  const index =
    event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? rows.length - 1
        : at + (event.key === 'ArrowDown' ? 1 : -1);
  const target = rows[index];
  if (!target || target === from) return;
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'nearest', behavior: mayMove() ? 'smooth' : 'auto' });
}
