// While a phone has a held terminal at its own size (`ChatHost.terminalFit`), the pane shows the
// terminal at exactly that size, centred, and never fits it: it only tells the daemon the size
// it would take, which the daemon keeps for when the window takes the size back (`takeSize`,
// from the pane's banner or from typing there).
import {
  isPhoneAtTerminal,
  terminalFitOf,
  useTerminalFits,
} from '@/features/phoneRemote/phoneTerminalStore';
import type { HeldTerminalSession } from '@/ipc/client';
import { resizeSession, resizeSessionNow } from './daemonTerminal';
import { type Entry, entries, type GridSize } from './terminalEntries';

/** The pane size each terminal last told the daemon while a phone had its size. */
const told = new WeakMap<Entry, string>();
let isFollowing = false;

const keyOf = ({ cols, rows }: GridSize) => `${cols}x${rows}`;

/** Takes a size the terminal's host gave it: its program has it already, so is not told. */
export function applyHostSize(entry: Entry, cols: number, rows: number): void {
  entry.isHostSizing = true;
  try {
    entry.terminal.resize(cols, rows);
  } finally {
    entry.isHostSizing = false;
  }
}

function isLaidOut(entry: Entry): boolean {
  const { element } = entry;
  return entry.opened && element.isConnected && element.clientWidth > 0 && element.clientHeight > 0;
}

function isGridSize(value: number | undefined): value is number {
  return value !== undefined && Number.isInteger(value) && value >= 1;
}

/** The size the terminal would take in its pane, without taking it; null while not laid out. */
export function paneSizeOf(entry: Entry): GridSize | null {
  if (!isLaidOut(entry)) return null;
  try {
    const size = entry.fit.proposeDimensions();
    return size && isGridSize(size.cols) && isGridSize(size.rows)
      ? { cols: size.cols, rows: size.rows }
      : null;
  } catch {
    return null;
  }
}

/** While a phone has the size: the daemon hears the size the pane would take, once per size. */
export function tellPaneSize(tabId: string, entry: Entry): void {
  const size = paneSizeOf(entry);
  if (!size || told.get(entry) === keyOf(size)) return;
  told.set(entry, keyOf(size));
  resizeSession(tabId, entry, size.cols, size.rows);
}

/** A new stream knows nothing of the pane's size yet: the next one is told again. */
export function forgetToldSize(entry: Entry): void {
  told.delete(entry);
}

/**
 * Puts the terminal at the size a phone gave its host, or back in its pane's own, as the host
 * now says. During a replay only the mode changes: the replay ends at the program's size.
 */
export function syncPhoneFit(tabId: string, entry: Entry): void {
  const fit = entry.held ? terminalFitOf(entry.held.host) : null;
  if (fit) {
    if (entry.phoneSize === null) told.delete(entry);
    entry.phoneSize = { cols: fit.cols, rows: fit.rows };
    entry.element.dataset.phoneSized = '';
    if (entry.isReplaying) return;
    applyHostSize(entry, fit.cols, fit.rows);
    tellPaneSize(tabId, entry);
    return;
  }
  if (entry.phoneSize === null) return;
  entry.phoneSize = null;
  delete entry.element.dataset.phoneSized;
  told.delete(entry);
  if (entry.isReplaying || !isLaidOut(entry)) return;
  try {
    // Its own size again; the program hears it as any fit's.
    entry.fit.fit();
  } catch {
    // Not laid out after all; the next resize fits it.
  }
}

/** Follows which hosts' terminals phones have the size of, for every terminal there is. */
export function followPhoneFits(): void {
  if (isFollowing) return;
  isFollowing = true;
  useTerminalFits.subscribe((state, previous) => {
    if (state.byHost === previous.byHost) return;
    for (const [tabId, entry] of entries) syncPhoneFit(tabId, entry);
  });
}

function heldSessionOf(entry: Entry): HeldTerminalSession | null {
  if (!entry.held || !entry.session || entry.isReplaying) return null;
  return entry.session as HeldTerminalSession;
}

/**
 * Takes the terminal's size back from a phone: the daemon hears the size the pane takes first,
 * then that the window takes it. It resizes the program, and its pane fits again.
 */
export function takeSizeBack(tabId: string, entry: Entry | undefined = entries.get(tabId)): void {
  const session = entry ? heldSessionOf(entry) : null;
  if (!entry || !session) return;
  const pane = entry.phoneSize ? paneSizeOf(entry) : null;
  if (pane) {
    told.set(entry, keyOf(pane));
    resizeSessionNow(tabId, entry, pane.cols, pane.rows);
  }
  session.takeSize();
}

/**
 * The person types in the terminal while a phone is at it: the size comes back first, so what
 * they type reaches a program laid out for this pane. The daemon ignores it while it has it.
 */
export function takeSizeForTyping(tabId: string, entry: Entry): void {
  const host = entry.held?.host;
  if (host && isPhoneAtTerminal(host)) takeSizeBack(tabId, entry);
}
