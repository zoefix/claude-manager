import { useSyncExternalStore } from 'react';

/** The two ways to use an account: 桌面版 (Claude Desktop in its Linux) or 終端機版 (this app). */
export type StartSide = 'desktop' | 'terminal';

// Interface-only preferences that the daemon doesn't need to know about. Every page of the
// app reads the same storage, and each hears the others' changes.
export interface UiPreferences {
  /** Opaque surfaces even when the system allows transparency. */
  reduceTransparency: boolean;
  /** The sidebar is hidden; the page takes the whole window. */
  sidebarCollapsed: boolean;
  /** Width of the full sidebar in CSS pixels, where the person dragged it. */
  sidebarWidth: number | null;
  /** The conversation list beside an account's conversation is hidden. */
  conversationsCollapsed: boolean;
  /** Width of the conversation list, where the person dragged it. */
  conversationsWidth: number | null;
  /** 協作's goals column is hidden. */
  crewGoalsCollapsed: boolean;
  /** Width of 協作's goals column, where the person dragged it. */
  crewGoalsWidth: number | null;
  /** 協作's right column is hidden; it still comes out for a task or thread opened at the side. */
  crewPanelCollapsed: boolean;
  /** Width of 協作's task rail, where the person dragged it. */
  crewRailWidth: number | null;
  /** Width of 協作's side panel while it shows a task's conversation. */
  crewTaskWidth: number | null;
  /** Width of the background tasks panel beside a conversation, where the person dragged it. */
  chatTasksWidth: number | null;
  /**
   * Accounts whose time zone and language follow their proxy's location, from older versions:
   * the background service keeps it now, and takes each record over once.
   */
  followProxyRegion: Record<string, boolean>;
  /** Announcements the person closed, by id, newest last. */
  dismissedAnnouncements: string[];
  /** The person closed the suggestion to move the app into the Applications folder, for good. */
  locationBannerDismissed: boolean;
  /** The person closed the tip on listing other conversations in Claude Desktop, for good. */
  desktopListTipDismissed: boolean;
  /**
   * Accounts whose reminder to sign Claude Code in the terminal in to the company seat the
   * person closed, for good (for example, an account no longer the company's).
   */
  desktopSeatNoticeDismissed: Record<string, boolean>;
  /** Accounts that open one side when the person starts them, without asking; absent asks. */
  startWith: Record<string, StartSide>;
  /** Accounts whose reminder that both sides would run at once the person turned off. */
  bothSidesReminderOff: Record<string, boolean>;
  /** The person closed the tip on using one side at a time, for good. */
  oneSideTipDismissed: boolean;
  /** Whose settings the person last looked at, in accounts with several agents. */
  settingsProvider: Record<string, string>;
  /** The agents picked for the last account the person made here; none before the first. */
  newAccountProviders: string[];
}

const KEY = 'cm:ui-preferences';
/** Enough closed announcements to outlast any the server still shows. */
export const MAX_DISMISSED_ANNOUNCEMENTS = 50;
/** How narrow and wide the full sidebar can be dragged; narrower than that folds it. */
export const SIDEBAR_WIDTHS = { min: 180, default: 224, max: 320 } as const;
/** The same for the conversation list inside an account's page. */
export const CONVERSATION_WIDTHS = { min: 176, default: 264, max: 400 } as const;
/** The same for 協作's goals column and task rail. */
export const CREW_GOALS_WIDTHS = { min: 220, default: 260, max: 400 } as const;
export const CREW_RAIL_WIDTHS = { min: 300, default: 340, max: 520 } as const;
/** The same for the side panel while it shows a task's conversation. */
export const CREW_TASK_WIDTHS = { min: 360, default: 500, max: 900 } as const;
/** The same for the background tasks panel beside a conversation, which never hides. */
export const CHAT_TASKS_WIDTHS = { min: 300, default: 380, max: 560 } as const;
const DEFAULTS: UiPreferences = {
  reduceTransparency: false,
  sidebarCollapsed: false,
  sidebarWidth: null,
  conversationsCollapsed: false,
  conversationsWidth: null,
  crewGoalsCollapsed: false,
  crewGoalsWidth: null,
  crewPanelCollapsed: false,
  crewRailWidth: null,
  crewTaskWidth: null,
  chatTasksWidth: null,
  followProxyRegion: {},
  dismissedAnnouncements: [],
  locationBannerDismissed: false,
  desktopListTipDismissed: false,
  desktopSeatNoticeDismissed: {},
  startWith: {},
  bothSidesReminderOff: {},
  oneSideTipDismissed: false,
  settingsProvider: {},
  newAccountProviders: [],
};
const listeners = new Set<() => void>();

function booleanMap(value: unknown): Record<string, boolean> {
  if (typeof value !== 'object' || value === null) return {};
  return Object.fromEntries(
    Object.entries(value).filter(
      (entry): entry is [string, boolean] => typeof entry[1] === 'boolean',
    ),
  );
}

function wordMap(value: unknown): Record<string, string> {
  if (typeof value !== 'object' || value === null) return {};
  return Object.fromEntries(
    Object.entries(value).filter(
      (entry): entry is [string, string] => typeof entry[1] === 'string',
    ),
  );
}

function sideMap(value: unknown): Record<string, StartSide> {
  if (typeof value !== 'object' || value === null) return {};
  return Object.fromEntries(
    Object.entries(value).filter(
      (entry): entry is [string, StartSide] => entry[1] === 'desktop' || entry[1] === 'terminal',
    ),
  );
}

function idList(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter((id): id is string => typeof id === 'string' && id.length > 0 && id.length <= 200)
    .slice(-MAX_DISMISSED_ANNOUNCEMENTS);
}

/** A remembered width, or nothing when it can't have come from a drag. */
function widthOf(value: unknown, limits: { min: number; max: number }): number | null {
  return typeof value === 'number' &&
    Number.isFinite(value) &&
    value >= limits.min &&
    value <= limits.max
    ? value
    : null;
}

/** Only the known preferences: keys earlier versions stored are left behind. */
function read(): UiPreferences {
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<UiPreferences> & {
      /** Earlier versions kept the same choices under these names. */
      sidebarHidden?: unknown;
      teamsGoalsWidth?: unknown;
      teamsRailWidth?: unknown;
    };
    return {
      reduceTransparency: stored.reduceTransparency === true,
      sidebarCollapsed: stored.sidebarCollapsed === true || stored.sidebarHidden === true,
      sidebarWidth: widthOf(stored.sidebarWidth, SIDEBAR_WIDTHS),
      conversationsCollapsed: stored.conversationsCollapsed === true,
      conversationsWidth: widthOf(stored.conversationsWidth, CONVERSATION_WIDTHS),
      crewGoalsCollapsed: stored.crewGoalsCollapsed === true,
      crewGoalsWidth: widthOf(stored.crewGoalsWidth ?? stored.teamsGoalsWidth, CREW_GOALS_WIDTHS),
      crewPanelCollapsed: stored.crewPanelCollapsed === true,
      crewRailWidth: widthOf(stored.crewRailWidth ?? stored.teamsRailWidth, CREW_RAIL_WIDTHS),
      crewTaskWidth: widthOf(stored.crewTaskWidth, CREW_TASK_WIDTHS),
      chatTasksWidth: widthOf(stored.chatTasksWidth, CHAT_TASKS_WIDTHS),
      followProxyRegion: booleanMap(stored.followProxyRegion),
      dismissedAnnouncements: idList(stored.dismissedAnnouncements),
      locationBannerDismissed: stored.locationBannerDismissed === true,
      desktopListTipDismissed: stored.desktopListTipDismissed === true,
      desktopSeatNoticeDismissed: booleanMap(stored.desktopSeatNoticeDismissed),
      startWith: sideMap(stored.startWith),
      bothSidesReminderOff: booleanMap(stored.bothSidesReminderOff),
      oneSideTipDismissed: stored.oneSideTipDismissed === true,
      settingsProvider: wordMap(stored.settingsProvider),
      newAccountProviders: idList(stored.newAccountProviders),
    };
  } catch {
    return DEFAULTS;
  }
}

let current = typeof localStorage === 'undefined' ? DEFAULTS : read();

function notify(): void {
  for (const listener of listeners) listener();
}

// Another page of the app (such as a second tab of the browser preview) changed them.
if (typeof window !== 'undefined') {
  window.addEventListener('storage', (event) => {
    if (event.key !== KEY && event.key !== null) return;
    current = read();
    notify();
  });
}

export function getUiPreferences(): UiPreferences {
  return current;
}

export function setUiPreferences(patch: Partial<UiPreferences>): void {
  current = { ...current, ...patch };
  try {
    localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Without storage the choice lasts until the window reloads.
  }
  notify();
}

/** Remembers that the person closed an announcement, keeping only the latest ones. */
export function dismissAnnouncement(id: string): void {
  const others = current.dismissedAnnouncements.filter((existing) => existing !== id);
  setUiPreferences({
    dismissedAnnouncements: [...others, id].slice(-MAX_DISMISSED_ANNOUNCEMENTS),
  });
}

export function dismissLocationBanner(): void {
  setUiPreferences({ locationBannerDismissed: true });
}

export function dismissDesktopListTip(): void {
  setUiPreferences({ desktopListTipDismissed: true });
}

export function dismissDesktopSeatNotice(account: string): void {
  setUiPreferences({
    desktopSeatNoticeDismissed: withAccount(current.desktopSeatNoticeDismissed, account, true),
  });
}

/** The side the account opens with when started; `undefined` asks each time. */
export function setStartWith(account: string, side: StartSide | undefined): void {
  setUiPreferences({ startWith: withAccount(current.startWith, account, side) });
}

export function setBothSidesReminder(account: string, isOn: boolean): void {
  setUiPreferences({
    bothSidesReminderOff: withAccount(
      current.bothSidesReminderOff,
      account,
      isOn ? undefined : true,
    ),
  });
}

export function rememberSettingsProvider(account: string, provider: string): void {
  setUiPreferences({ settingsProvider: withAccount(current.settingsProvider, account, provider) });
}

export function rememberNewAccountProviders(providers: readonly string[]): void {
  setUiPreferences({ newAccountProviders: [...providers] });
}

export function dismissOneSideTip(): void {
  setUiPreferences({ oneSideTipDismissed: true });
}

/** Sets or, with `undefined`, forgets the value of one account in a per-account map. */
export function withAccount<T>(
  map: Record<string, T>,
  account: string,
  value: T | undefined,
): Record<string, T> {
  const { [account]: _previous, ...rest } = map;
  return value === undefined ? rest : { ...rest, [account]: value };
}

export function useUiPreferences(): UiPreferences {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current,
    () => DEFAULTS,
  );
}
