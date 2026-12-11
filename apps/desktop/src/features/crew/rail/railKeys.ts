// The rail by keyboard: ↑ ↓ Home End walk the headings and rows, and under a row its subagents'
// strip and 「顯示全部」; → opens a heading or a strip or goes into it, ← folds it or goes back to
// it (from a strip, to its row); Return opens a row, ⌘Return in the middle; ⌘F or / searches.
// While tasks are picked, Shift with ↑↓ picks on, ⌘A picks all and Escape ends picking.
import type { KeyboardEvent } from 'react';
import { mayMove } from '../motion/motion';
import type { RailSelection } from './useRailSelection';

const WALKED =
  '[data-group-head], [data-task-open], [data-fold-open], [data-agents-strip], [data-agents-all]';
/** Where keys type. */
const TYPED_IN = 'textarea, input[type="text"], input[type="search"]';

/** Whether the key asks for the search: ⌘F anywhere in the rail, / where nothing is typed. */
export function isSearchKey(event: KeyboardEvent<HTMLElement>): boolean {
  if (event.defaultPrevented || event.altKey || event.shiftKey) return false;
  if (event.metaKey || event.ctrlKey) return event.key.toLowerCase() === 'f';
  return event.key === '/' && !(event.target as HTMLElement).matches(TYPED_IN);
}

/** A row's subagents: walked to, but not while tasks are picked, which walks rows alone. */
const AGENTS = '[data-agents-strip], [data-agents-all]';

/** What the arrow keys reach, top to bottom: nothing on its way out. */
function walkable(rail: HTMLElement, isPicking = false): HTMLElement[] {
  return [...rail.querySelectorAll<HTMLElement>(WALKED)].filter(
    (button) =>
      !button.closest('[data-exiting], [inert]') && !(isPicking && button.matches(AGENTS)),
  );
}

function goTo(target: HTMLElement | undefined) {
  if (!target) return;
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'nearest', behavior: mayMove() ? 'smooth' : 'auto' });
}

function sideways(rail: HTMLElement, from: HTMLElement, key: 'ArrowLeft' | 'ArrowRight') {
  const isOpen = from.getAttribute('aria-expanded');
  if (isOpen !== null && (isOpen === 'false') === (key === 'ArrowRight')) {
    from.click();
    return;
  }
  const rows = walkable(rail);
  if (key === 'ArrowRight') {
    if (isOpen === 'true') goTo(rows[rows.indexOf(from) + 1]);
    return;
  }
  // A row's subagents go back to their row.
  if (from.matches(AGENTS)) {
    goTo(rows.slice(0, rows.indexOf(from)).findLast((row) => row.dataset.taskOpen !== undefined));
    return;
  }
  const group = from.closest<HTMLElement>('[data-group]')?.dataset.group;
  goTo(rows.find((row) => row.dataset.groupHead === group && group !== undefined));
}

/** Whether the key was the rail's. */
export function railKey(
  event: KeyboardEvent<HTMLElement>,
  selection: RailSelection,
  selectAll: () => void,
): void {
  const from = event.target as HTMLElement;
  if (event.defaultPrevented || from.matches(TYPED_IN)) return;
  if (selection.isOn && event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    selection.stop();
    return;
  }
  const isCommand = event.metaKey || event.ctrlKey;
  if (selection.isOn && isCommand && !event.shiftKey && event.key.toLowerCase() === 'a') {
    event.preventDefault();
    selectAll();
    return;
  }
  if (isCommand || event.altKey || !from.matches(WALKED)) return;
  const rail = event.currentTarget;
  if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
    event.preventDefault();
    sideways(rail, from, event.key);
    return;
  }
  if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return;
  const rows = walkable(rail, selection.isOn);
  const at = rows.indexOf(from);
  if (at < 0) return;
  const index =
    event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? rows.length - 1
        : at + (event.key === 'ArrowDown' ? 1 : -1);
  // At an end the key still belongs to the rail, so the column never scrolls instead.
  event.preventDefault();
  const target = rows[index];
  if (!target || target === from) return;
  goTo(target);
  const [start, next] = [from.dataset.taskOpen, target.dataset.taskOpen];
  if (selection.isOn && event.shiftKey && start && next) selection.reach(start, next);
}
