// Test support for chat tabs the background service holds, end to end on the mock: tabs open the
// way their views open them (a host, the bridge, then `claude`), the person's words go in through
// the message box, and the app quits and comes back around the mock daemon as the developer page
// plays it. Every store and module is the app's own; only xterm.js is the test kit's terminal,
// which each test file mocks itself.
import { QueryClient } from '@tanstack/react-query';
import { expect, vi } from 'vitest';
import type { ChatItem, ChatMode, ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { PendingImage } from '@/features/claudeChat/composerFiles';
import { sendDraft } from '@/features/claudeChat/composerSend';
import { addDraftImages, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { APP as CWD } from '@/ipc/mock/chats/tabTestKit';
import { ids } from '@/ipc/mock/fixtures';
import type { ChatHost, Provider } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { installChatHosting } from './chatHosting';
import { applyChatHostEvent, resetChatHosts } from './chatHosts';
import { reopenChatTab } from './chatTabReopen';
import { startChatTab } from './chatTabStart';
import { type RelaunchKind, simulateRelaunch } from './devRelaunch';
import type { FakeTerminal } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { resetHostRestore, restoreHeldTabs } from './hostRestore';
import { keepTabRecords } from './tabRecordSync';
import { entries } from './terminalEntries';
import { disposeTerminal, mountTerminal, type SessionTarget } from './terminalRegistry';
import { type TerminalTab, useTerminalStore } from './terminalStore';

export { CWD };

export const VIEW = sampleInstance('work');
export const SLOT = VIEW.instance.slot;

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

/** What a new chat tab may be opened with: Claude's in the CLI's own mode, unless it says so. */
interface NewChat {
  mode?: ChatMode;
  provider?: Provider;
}

export const terminal = () => useTerminalStore.getState();

export function chat(tabId: string): ChatState {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error(`no chat for ${tabId}`);
  return found;
}

export function tabOf(tabId: string): TerminalTab {
  const found = terminal().tabs[tabId];
  if (!found) throw new Error(`no tab ${tabId}`);
  return found;
}

/** Everything the tab's terminal has drawn since it last started over. */
export function screenOf(tabId: string): string {
  return (entries.get(tabId)?.terminal as unknown as FakeTerminal | undefined)?.screen ?? '';
}

/** The tab's rows; none while it has no chat yet. */
const itemsOf = (tabId: string): readonly ChatItem[] =>
  useChatStore.getState().chats[tabId]?.items ?? [];

export const cards = (tabId: string) =>
  itemsOf(tabId).filter((item): item is RequestItem => item.kind === 'request');
export const userTexts = (tabId: string) =>
  itemsOf(tabId).flatMap((item) => (item.kind === 'user' ? [item.text] : []));
export const replies = (tabId: string) =>
  itemsOf(tabId)
    .flatMap((item) => (item.kind === 'assistant' ? [item.text] : []))
    .join('\n');

/** A small PNG, as one pasted into the box: its bytes start the way a PNG's do. */
export function picture(): PendingImage {
  const bytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4]);
  const file = new Blob([bytes], { type: 'image/png' });
  return { id: crypto.randomUUID(), ext: 'png', preview: URL.createObjectURL(file), file };
}

export async function pass(milliseconds: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(milliseconds);
  await vi.dynamicImportSettled();
}

/** Lets time pass until `promise` settles, and gives what it settled to. */
export async function settle<T>(promise: Promise<T>): Promise<T> {
  let result: { value: T } | null = null;
  void promise.then((value) => {
    result = { value };
  });
  await until(() => result !== null);
  return (result as unknown as { value: T }).value;
}

/** Lets time pass, a little at a time, until `check` holds. */
export async function until(check: () => boolean, limit = 30_000): Promise<void> {
  for (let waited = 0; !check(); waited += 250) {
    if (waited >= limit) throw new Error('it never came to pass');
    await pass(250);
  }
}

/**
 * The app on the mock: a window that installs the seam as it starts (unless `seam` is false),
 * opens chat tabs, and quits and comes back. Set up before each test and taken down after.
 */
export function playHeldChats() {
  let connection: MockConnection;
  let stops: (() => void)[] = [];
  let isSeamInstalled = true;
  const started = new Set<string>();

  const target = (): SessionTarget => ({
    client: connection.client,
    instance: ids.work,
    appVersion: connection.host.appVersion,
    openLink: () => {},
    copyText: () => {},
    copyFromLinux: () => {},
  });

  /** The window starts: as `useHeldTabs` does, joined to the hosts, then following them. */
  const startWindow = () => {
    stops = [
      ...(isSeamInstalled
        ? [installChatHosting(connection.client, connection.host.appVersion)]
        : []),
      connection.client.subscribe(applyChatHostEvent),
      keepTabRecords(),
    ];
  };

  const stopWindow = () => {
    for (const stop of stops.reverse()) stop();
    stops = [];
  };

  /** Shows the tab's terminal, as its view does on screen or out of sight. */
  const show = (tabId: string) => {
    const container = document.createElement('div');
    document.body.append(container);
    mountTerminal(tabId, container, { fontSize: 13, theme: {}, screenReader: false });
  };

  /** What the views do once tabs are there: each is laid out, and a new one starts. */
  const mountViews = () => {
    for (const tab of Object.values(terminal().tabs)) {
      if (entries.get(tab.id)?.element.isConnected !== true) show(tab.id);
      if (tab.phase !== 'connecting' || tab.held || started.has(tab.id)) continue;
      started.add(tab.id);
      void startChatTab(tab, target(), {
        ...(tab.resume ? { resume: tab.resume } : {}),
        ...(tab.fork ? { fork: tab.fork } : {}),
        ...(tab.newSession ? { newSession: tab.newSession } : {}),
        ...(tab.worktree ? { worktree: tab.worktree } : {}),
      });
    }
  };

  /** Opens a chat tab, which its view starts. */
  const open = (options: NewChat = {}): string => {
    const tabId = terminal().openTab(SLOT, 'claude', CWD, { chat: true, ...options });
    mountViews();
    return tabId;
  };

  const restore = () =>
    restoreHeldTabs({
      client: connection.client,
      appVersion: connection.host.appVersion,
      instances: [VIEW],
      targetFor: () => target(),
    });

  return {
    connection: () => connection,
    target,
    hosts: (): ChatHost[] => connection.chatHosts.hosts.list(),

    async setUp(options: { seam?: boolean } = {}): Promise<void> {
      vi.useFakeTimers();
      vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
      vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
      let nextUrl = 1;
      URL.createObjectURL = vi.fn(() => `blob:picture-${nextUrl++}`);
      URL.revokeObjectURL = vi.fn();
      isSeamInstalled = options.seam ?? true;
      connection = createMockConnection({ live: false, latency: 0 });
      startWindow();
      await pass(10);
    },

    async tearDown(): Promise<void> {
      for (const id of Object.keys(terminal().tabs)) disposeTerminal(id);
      terminal().closeAll();
      started.clear();
      stopWindow();
      resetHostRestore();
      resetHostRecords();
      resetChatHosts();
      await pass(100);
      connection.dispose();
      useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
      document.body.replaceChildren();
      vi.useRealTimers();
    },

    open,

    /** Opens a chat tab and waits for its conversation to be there. */
    async openChat(options: NewChat = {}): Promise<string> {
      const tabId = open(options);
      await until(
        () =>
          tabOf(tabId).phase === 'ready' &&
          useChatStore.getState().chats[tabId]?.phase === 'active',
      );
      await pass(500);
      return tabId;
    },

    /** Starts the tabs that wait to start, as their views do: a sub-session out of sight. */
    mountViews,

    /** The person writes `text` in the box and sends it: it goes, or waits behind the turn. */
    async say(tabId: string, text: string, images: readonly PendingImage[] = []) {
      setDraftText(tabId, text);
      if (images.length > 0) addDraftImages(tabId, images);
      const outcome = await settle(sendDraft(tabId));
      await pass(300);
      return outcome;
    },

    /**
     * The app quits and opens again around the mock daemon, as the developer page plays it, and
     * the window puts its tabs back once connected; `kind` says what happened meanwhile.
     */
    async relaunch(kind: RelaunchKind = 'plain'): Promise<void> {
      started.clear();
      await settle(simulateRelaunch(kind, connection.client, new QueryClient()));
      await settle(restore());
      mountViews();
      await pass(100);
    },

    /**
     * The window's connection breaks and comes back without the app quitting: the window puts
     * its tabs back once connected, as it does each time it connects.
     */
    async breakConnection(): Promise<void> {
      connection.chatHosts.breakConnection();
      await pass(600);
      await settle(restore());
      await pass(100);
    },

    /** ［繼續］ or ［接回］ under the tab, as its status bar runs it. */
    async carryOn(tabId: string): Promise<void> {
      const tab = tabOf(tabId);
      await settle(reopenChatTab(tab, target(), { kind: 'claude', cwd: tab.cwd }));
      await pass(100);
    },
  };
}

/**
 * The tab's conversation after a relaunch matches the one before it, row for row, so far: a reply
 * that was streaming may have gone on meanwhile.
 */
export function expectSameStart(before: readonly ChatItem[], after: readonly ChatItem[]): void {
  const shape = (item: ChatItem, then?: ChatItem) =>
    item.kind === 'request'
      ? { kind: item.kind, id: item.id, state: item.state }
      : item.kind === 'assistant' && then?.kind === 'assistant' && item.text.startsWith(then.text)
        ? { kind: item.kind, text: then.text }
        : item.kind === 'assistant' || item.kind === 'user'
          ? { kind: item.kind, text: item.text }
          : { kind: item.kind };
  const kept = after.slice(0, before.length);
  expect(kept.map((item, index) => shape(item, before[index]))).toEqual(
    before.map((item) => shape(item)),
  );
}
