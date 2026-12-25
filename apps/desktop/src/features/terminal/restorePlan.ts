import { modeToStartAgain } from '@/features/claudeChat/prefs/folderPrefs';
import { saidProvider } from '@/features/claudeChat/provider';
import { readDaemonRecord } from '@/features/claudeChat/viewer/daemonRecord';
import type { ChatHost } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isHostUnused, isRoleRunning } from './chatHosts';
import { type HostRecord, readHostRecord } from './hostRecord';
import type { TabRecord } from './tabRecord';
import type { HeldEnd, TerminalTab } from './terminalStore';

/** One account's tabs to put back. */
export interface RestoredSlot {
  slot: number;
  /** In their order, every sub-session right after its own conversation. */
  tabs: TerminalTab[];
  active: string | null;
}

export interface RestorePlan {
  slots: RestoredSlot[];
  /** Every tab put back to stay, with its host. */
  restored: { tabId: string; host: ChatHost }[];
  /**
   * Tabs with nothing to go back to: put back only to be closed at once, so that the screen goes
   * on to the tab beside them, or stays in their folder, as when the person closes them.
   */
  blank: { tabId: string; host: ChatHost }[];
  /** Live hosts to watch again, the tabs that were on screen first. */
  attach: { tabId: string; host: ChatHost; isActive: boolean }[];
  /** Hosts of tabs the window has already: it follows them again. */
  kept: { tabId: string; host: ChatHost }[];
  /** Hosts of closed tabs, and spare ended ones for a tab that has another: they end. */
  closing: ChatHost[];
  /** Ended ones beside a live one nothing ever ran in: the tab's conversation is still in those. */
  left: { tabId: string; host: ChatHost }[];
}

export interface RestoreContext {
  appVersion: string;
  /** The account slot of an account id; null for an account that is gone. */
  slotOf: (instance: string) => number | null;
  tabs: Readonly<Record<string, TerminalTab>>;
}

/** Why a host's tab cannot be watched again; null while its `claude` runs for this app. */
export function heldEndOf(host: ChatHost, appVersion: string): HeldEnd | null {
  if (host.state.kind === 'ended') return host.state.endedBy;
  if (host.appVersion !== appVersion) return 'otherVersion';
  // On the daemon's engine the daemon starts `claude` itself: until it has, the tab waits for it.
  if (host.engine === 'daemon' && host.terminal === null) return null;
  return isRoleRunning(host.terminal) ? null : 'exited';
}

/**
 * The app went between a tab's bridge starting and its `claude`: the bridge runs, `claude` never
 * started. The tab starts it as a new tab does, the rejoined bridge giving its arguments.
 */
export function isClaudeUnstarted(host: ChatHost, appVersion: string): boolean {
  return (
    host.state.kind === 'live' &&
    host.engine !== 'daemon' &&
    host.appVersion === appVersion &&
    host.terminal === null &&
    isRoleRunning(host.bridge)
  );
}

interface Found {
  record: TabRecord;
  host: ChatHost;
  isBlank: boolean;
}

/**
 * An ended new conversation nothing was ever said in, with nothing left in its box. Anything less
 * than sure is put back, and so is what closing asks about or gives back: a worktree, and a
 * conversation a phone or a plugin began.
 */
function isBlank(host: ChatHost, record: HostRecord): boolean {
  if (host.isBlank !== true || record.origin || record.tab.parent || record.tab.worktree) {
    return false;
  }
  const { record: chat, waiting } = readDaemonRecord(record.chat);
  return chat.draft === '' && !chat.hasAttachments && waiting.length === 0;
}

function tabOf(
  found: Found,
  slot: number,
  parent: string | null,
  end: HeldEnd | null,
  startsClaude: boolean,
) {
  const { record, host } = found;
  const tab: TerminalTab = {
    id: record.id,
    slot,
    kind: 'claude',
    cwd: host.cwd,
    chat: true,
    ...saidProvider(host.provider ?? record.provider),
    ...(record.resume ? { resume: record.resume } : {}),
    ...(record.resume && record.fork ? { fork: true } : {}),
    ...(record.newSession ? { newSession: record.newSession } : {}),
    ...(record.standIn ? { standIn: record.standIn } : {}),
    // An older version's record may name full access that was left since.
    ...(record.mode ? { mode: modeToStartAgain(record.mode, host) } : {}),
    ...(record.worktree ? { worktree: record.worktree } : {}),
    ...(parent ? { parent } : {}),
    title: record.title || baseName(host.cwd),
    phase: end === null ? 'connecting' : 'exited',
    exitCode: null,
    endedByStop: end === 'instance_stopping',
    error: null,
    // Out of sight, the tab still starts its `claude` (`BackgroundSessions`).
    ...(startsClaude
      ? { isBackground: true as const }
      : { held: end === null ? { kind: 'attaching' } : { kind: 'ended', reason: end } }),
  };
  return tab;
}

/** Parent links that hold: to a tab of the same account, without a loop. */
function parentsOf(found: readonly Found[], others: ReadonlySet<string>): Map<string, string> {
  const ids = new Set(found.map((entry) => entry.record.id));
  const links = new Map<string, string>();
  for (const { record } of found) {
    if (record.parent && (ids.has(record.parent) || others.has(record.parent))) {
      links.set(record.id, record.parent);
    }
  }
  for (const id of [...links.keys()]) {
    const seen = new Set([id]);
    for (let up = links.get(id); up !== undefined; up = links.get(up)) {
      if (seen.has(up)) {
        links.delete(id);
        break;
      }
      seen.add(up);
    }
  }
  return links;
}

/** The tabs in their recorded order, each conversation followed by its own sub-sessions. */
function treeOrder(found: readonly Found[], parents: ReadonlyMap<string, string>): Found[] {
  const sorted = [...found].sort(
    (one, other) =>
      one.record.order - other.record.order || one.record.id.localeCompare(other.record.id),
  );
  const ids = new Set(sorted.map((entry) => entry.record.id));
  const children = new Map<string, Found[]>();
  const roots: Found[] = [];
  for (const entry of sorted) {
    const parent = parents.get(entry.record.id);
    if (parent !== undefined && ids.has(parent)) {
      children.set(parent, [...(children.get(parent) ?? []), entry]);
    } else roots.push(entry);
  }
  const ordered: Found[] = [];
  const visit = (entry: Found) => {
    ordered.push(entry);
    for (const child of children.get(entry.record.id) ?? []) visit(child);
  };
  for (const root of roots) visit(root);
  return ordered;
}

/**
 * Which tabs the background service's hosts put back, and how: each under its own id, in its
 * account, order, place in the tree and selection; live ones to be watched again, the rest
 * ended with the reason, but for those with nothing to go back to. Hosts this app did not write,
 * or of accounts that are gone, stay as they are.
 */
export function planRestore(hosts: readonly ChatHost[], context: RestoreContext): RestorePlan {
  const plan: RestorePlan = {
    slots: [],
    restored: [],
    blank: [],
    attach: [],
    kept: [],
    closing: [],
    left: [],
  };
  // A live host wins over an ended one for the same tab.
  const ranked = [...hosts].sort(
    (one, other) => Number(other.state.kind === 'live') - Number(one.state.kind === 'live'),
  );
  const claimed = new Map<string, ChatHost>();
  const bySlot = new Map<number, Found[]>();
  for (const host of ranked) {
    const record = readHostRecord(host.record);
    if (!record) continue;
    if (record.tab.isClosing) {
      plan.closing.push(host);
      continue;
    }
    const tabId = record.tab.id;
    const own = claimed.get(tabId);
    if (own) {
      if (host.state.kind !== 'ended') continue;
      if (isHostUnused(own)) plan.left.push({ tabId, host });
      else plan.closing.push(host);
      continue;
    }
    claimed.set(tabId, host);
    if (context.tabs[tabId]) {
      plan.kept.push({ tabId, host });
      continue;
    }
    const slot = context.slotOf(host.instance);
    if (slot === null) continue;
    const found = { record: record.tab, host, isBlank: isBlank(host, record) };
    bySlot.set(slot, [...(bySlot.get(slot) ?? []), found]);
  }
  for (const [slot, found] of [...bySlot].sort(([one], [other]) => one - other)) {
    const others = new Set(
      Object.values(context.tabs)
        .filter((tab) => tab.slot === slot)
        .map((tab) => tab.id),
    );
    const parents = parentsOf(found, others);
    const ordered = treeOrder(found, parents);
    const active = ordered.find((entry) => entry.record.isActive)?.record.id ?? null;
    const tabs = ordered.map((entry) => {
      const startsClaude = isClaudeUnstarted(entry.host, context.appVersion);
      const end = startsClaude ? null : heldEndOf(entry.host, context.appVersion);
      const tab = tabOf(entry, slot, parents.get(entry.record.id) ?? null, end, startsClaude);
      (entry.isBlank ? plan.blank : plan.restored).push({ tabId: tab.id, host: entry.host });
      if (end === null && !startsClaude) {
        plan.attach.push({ tabId: tab.id, host: entry.host, isActive: tab.id === active });
      }
      return tab;
    });
    plan.slots.push({ slot, tabs, active: active ?? tabs[0]?.id ?? null });
  }
  // The tabs that were on screen attach first.
  plan.attach.sort((one, other) => Number(other.isActive) - Number(one.isActive));
  return plan;
}
