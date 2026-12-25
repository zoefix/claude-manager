// A tab with Codex stays one: in what its host keeps, after the app went and came back, and in
// whose conversation it is again once the tab closes. Nothing of a tab with Claude is told apart.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatHost, ChatHostRoleStatus, NewChatHost } from '@/ipc/types';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { endChatHost, goesBackTo } from './hostEnd';
import { resetHostRecords } from './hostRecord';
import { isConversationRunning } from './hostRuns';
import { prepareChatHost } from './hostStart';
import { planRestore } from './restorePlan';
import { currentTabRecord, readTabRecord } from './tabRecord';
import { type TerminalTab, useTerminalStore } from './terminalStore';

vi.mock('@/ui/Toast', () => ({ showToast: vi.fn(() => 'toast') }));

const CWD = '/Users/me/Developer/app';
const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const CONTEXT = { appVersion: '1.0.0', slotOf: () => 1, tabs: {} };

const bridge = (kind: 'running' | 'failed'): ChatHostRoleStatus => ({
  state:
    kind === 'running'
      ? { kind }
      : { kind, error: { code: 'codex_server_failed', message: 'it went away' } },
  first: 0,
  next: 0,
  size: null,
  hasViewer: false,
});

/** A host with Codex in it: no terminal, and a link that runs. */
const codexHost = (tab: Record<string, unknown> & { id: string }, over: Partial<ChatHost> = {}) =>
  liveHost(tab, {
    provider: 'codex',
    engine: 'daemon',
    terminal: null,
    bridge: bridge('running'),
    chat: { instance: 'work', session: SESSION },
    ...over,
  });

const store = () => useTerminalStore.getState();
const open = (options: Parameters<ReturnType<typeof store>['openTab']>[3] = {}) =>
  store().openTab(1, 'claude', CWD, { chat: true, provider: 'codex', ...options });
const tab = (id: string) => store().tabs[id] as TerminalTab;

beforeEach(() => vi.useFakeTimers());

afterEach(() => {
  store().closeAll();
  resetHostRecords();
  resetChatHosts();
  vi.useRealTimers();
});

describe('a new tab with Codex', () => {
  it('makes up no id for its conversation, which Codex names', () => {
    expect(tab(open())).toMatchObject({ provider: 'codex', chat: true });
    expect(tab(open())).not.toHaveProperty('newSession');
    const claude = tab(store().openTab(1, 'claude', CWD, { chat: true, provider: 'claude' }));
    expect(claude.newSession).toMatch(/^[0-9a-f-]{36}$/);
    expect(claude).not.toHaveProperty('provider');
  });

  it('has its host made for Codex, and one with Claude as ever', async () => {
    const created: NewChatHost[] = [];
    const { client } = fakeClient((method, params) => {
      if (method === 'chatHost.list') return [];
      if (method !== 'chatHost.create') return null;
      created.push(params as NewChatHost);
      return liveHost({ id: 'new' }, { id: `made-${created.length}` });
    });
    const target = { client, instance: 'work', appVersion: '1.0.0' };
    await prepareChatHost(open(), target);
    await prepareChatHost(store().openTab(1, 'claude', CWD, { chat: true }), target);
    expect(created.map(({ provider }) => provider)).toEqual(['codex', undefined]);
    expect(created[1]).not.toHaveProperty('provider');
  });
});

describe('the app opens again', () => {
  it('puts the tab back as one with Codex, in its conversation', () => {
    const id = open({ resume: SESSION });
    const record = currentTabRecord(id);
    expect(record).toMatchObject({ provider: 'codex', resume: SESSION });
    const kept = { v: 1, tab: JSON.parse(JSON.stringify(record)) };
    const [slot] = planRestore([codexHost({ id }, { record: kept })], CONTEXT).slots;
    expect(slot?.tabs[0]).toMatchObject({ id, provider: 'codex', resume: SESSION, chat: true });
  });

  it('knows what its conversation goes by until Codex names it', () => {
    const id = open();
    store().updateTab(id, { standIn: SESSION });
    const kept = { v: 1, tab: JSON.parse(JSON.stringify(currentTabRecord(id))) };
    const [slot] = planRestore([codexHost({ id }, { record: kept })], CONTEXT).slots;
    expect(slot?.tabs[0]).toMatchObject({ id, standIn: SESSION });
    store().updateTab(id, { standIn: undefined });
    expect(currentTabRecord(id)).not.toHaveProperty('standIn');
  });

  it('goes by the host where the record does not say, and keeps nothing of Claude', () => {
    const plan = planRestore([codexHost({ id: 'a' }), liveHost({ id: 'b', order: 1 })], CONTEXT);
    const [codex, claude] = plan.slots[0]?.tabs ?? [];
    expect(codex?.provider).toBe('codex');
    expect(claude).not.toHaveProperty('provider');
    const id = store().openTab(1, 'claude', CWD, { chat: true });
    expect(currentTabRecord(id)).not.toHaveProperty('provider');
    const read = readTabRecord({ id: 'c', order: 0, provider: 'someone else' });
    expect(read).not.toBeNull();
    expect(read).not.toHaveProperty('provider');
  });

  it('joins the ones that still run, and says why another ended', () => {
    const ended = {
      state: { kind: 'ended', endedBy: 'daemon_restarted' },
      bridge: null,
    } satisfies Partial<ChatHost>;
    const plan = planRestore(
      [codexHost({ id: 'runs' }), codexHost({ id: 'ended', order: 1 }, ended)],
      CONTEXT,
    );
    expect(plan.attach.map(({ tabId }) => tabId)).toEqual(['runs']);
    expect(plan.slots[0]?.tabs[1]).toMatchObject({
      phase: 'exited',
      held: { kind: 'ended', reason: 'daemon_restarted' },
      provider: 'codex',
    });
  });
});

describe('closing a tab with Codex', () => {
  const close = (record: Record<string, unknown>, over: Partial<ChatHost> = {}) => {
    const id = open({ resume: SESSION });
    const { client } = fakeClient((_method, params) => ({
      ...codexHost({ id }),
      ...(params ?? {}),
    }));
    const host = codexHost({ id }, over);
    holdChatHost(id, { ...host, record: { ...host.record, ...record } }, client);
    const goes = goesBackTo(id);
    endChatHost(id);
    return { goes, calls: client.call.mock.calls.map(([method]) => method) };
  };

  it('leaves one a phone started running, for the phone', () => {
    const { goes, calls } = close({ origin: 'phone' });
    expect(goes).toBe('phone');
    expect(calls).not.toContain('chatHost.end');
  });

  it('leaves it running too while its link is made again', () => {
    const at = '2026-01-01T00:00:00Z';
    const { goes, calls } = close(
      { origin: 'phone' },
      {
        bridge: bridge('failed'),
        recovery: { state: 'rebuilding', cause: 'bridgeEnded', attempt: 1, at },
      },
    );
    expect(goes).toBe('phone');
    expect(calls).not.toContain('chatHost.end');
  });

  it('ends one that was started here', () => {
    const { goes, calls } = close({});
    expect(goes).toBeNull();
    expect(calls).toEqual(['chatHost.end']);
  });
});

describe('whether the conversation in a host runs', () => {
  it('is told by its link where there is no terminal, by its terminal where there is one', () => {
    expect(isConversationRunning(codexHost({ id: 'a' }))).toBe(true);
    expect(isConversationRunning(codexHost({ id: 'a' }, { bridge: bridge('failed') }))).toBe(false);
    expect(isConversationRunning(codexHost({ id: 'a' }, { bridge: null }))).toBe(false);
    const over = { state: { kind: 'ended', endedBy: 'idle' } } as const;
    expect(isConversationRunning(codexHost({ id: 'a' }, over))).toBe(false);
    expect(isConversationRunning(liveHost({ id: 'a' }))).toBe(true);
    expect(isConversationRunning(liveHost({ id: 'a' }, { terminal: null }))).toBe(false);
    expect(chatHostOf('a')).toBeNull();
  });
});
