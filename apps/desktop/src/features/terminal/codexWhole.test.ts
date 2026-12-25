// A tab with Codex from end to end on the mock: it opens as its view opens it, talks and asks,
// and is still there after the app quit, after the background service restarted and after a start
// that failed. It never has a terminal, so nothing may wait for one.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { answerRequest } from '@/features/claudeChat/chatActions';
import { switchEffort } from '@/features/claudeChat/effortSwitch';
import { switchModel } from '@/features/claudeChat/modelSwitch';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { MOCK_CODEX_MODELS } from '@/ipc/mock/codex/models';
import type { Provider } from '@/ipc/types';
import { chatHostOf } from './chatHosts';
import {
  cards,
  chat,
  expectSameStart,
  playHeldChats,
  replies,
  SLOT,
  settle,
  tabOf,
  until,
  userTexts,
} from './heldChatPlay';

vi.mock('@xterm/xterm', async () => ({ Terminal: (await import('./heldTestKit')).FakeTerminal }));
vi.mock('@xterm/addon-fit', async () => ({ FitAddon: (await import('./heldTestKit')).FakeFit }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const app = playHeldChats();
const TIMEOUT = 60_000;
const CODEX: { provider: Provider } = { provider: 'codex' };

beforeEach(async () => {
  await app.setUp();
  app.connection().scenarios.codex.play(SLOT, 'signedIn');
});
afterEach(async () => {
  await app.tearDown();
  forgetFolderPrefs();
});

const back = (tabId: string) =>
  until(() => tabOf(tabId).phase === 'ready' && chat(tabId).phase === 'active');
const turnOver = (tabId: string) => until(() => !chat(tabId).isRunning);
const pending = (tabId: string) => cards(tabId).filter((card) => card.state === 'pending');

describe('a tab with Codex', () => {
  it(
    'is there without a terminal, and answers',
    async () => {
      const tabId = await app.openChat(CODEX);
      expect(chatHostOf(tabId)).toMatchObject({
        terminal: null,
        bridge: { state: { kind: 'running' } },
      });
      expect(chat(tabId).pane).toBe('chat');
      expect(await app.say(tabId, '這個專案在做什麼？')).toBe('sent');
      expect(chat(tabId).isRunning).toBe(true);
      await turnOver(tabId);
      expect(userTexts(tabId)).toEqual(['這個專案在做什麼？']);
      expect(replies(tabId)).not.toBe('');
      expect(tabOf(tabId).phase).toBe('ready');
    },
    TIMEOUT,
  );

  it(
    'asks before it runs what it may not, and does as it is told',
    async () => {
      const tabId = await app.openChat(CODEX);
      await app.say(tabId, '兩張卡片都來');
      await until(() => pending(tabId).length === 2);
      const [command, change] = pending(tabId);
      answerRequest(tabId, command?.id ?? '', 'allow');
      answerRequest(tabId, change?.id ?? '', 'deny');
      await turnOver(tabId);
      expect(cards(tabId).map(({ state }) => state)).toEqual(['allowed', 'denied']);
      expect(replies(tabId)).toContain('npm test');
      expect(replies(tabId)).not.toContain('auth.rs');
    },
    TIMEOUT,
  );

  it(
    'takes another model and effort while it works, for what is said next and in the folder',
    async () => {
      const [first, other] = MOCK_CODEX_MODELS.map(({ id }) => id) as [string, string];
      const tabId = await app.openChat(CODEX);
      await app.say(tabId, '跑一下權限內的測試');
      await until(() => pending(tabId).length === 1);
      expect(await settle(switchModel(tabId, other))).toEqual({ status: 'done' });
      expect(await settle(switchEffort(tabId, 'low'))).toEqual({ status: 'done' });
      expect(chat(tabId)).toMatchObject({
        model: first,
        effort: 'medium',
        switchingModel: other,
        switchingEffort: 'low',
      });
      answerRequest(tabId, pending(tabId)[0]?.id ?? '', 'allow');
      await turnOver(tabId);
      const now = { model: other, effort: 'low', switchingModel: null, switchingEffort: null };
      expect(chat(tabId)).toMatchObject(now);

      expect(chat(await app.openChat(CODEX))).toMatchObject(now);
      expect(chat(await app.openChat()).model).not.toBe(other);
    },
    TIMEOUT,
  );

  it(
    'is with Codex still when the app opens again, mid-turn too, and goes on',
    async () => {
      const tabId = await app.openChat(CODEX);
      await app.say(tabId, '跑一下權限內的測試');
      await until(() => pending(tabId).length === 1);
      const before = chat(tabId).items;

      await app.relaunch();
      await back(tabId);
      expect(tabOf(tabId).provider).toBe('codex');
      expectSameStart(before, chat(tabId).items);
      answerRequest(tabId, pending(tabId)[0]?.id ?? '', 'allow');
      await turnOver(tabId);
      expect(cards(tabId).map(({ state }) => state)).toEqual(['allowed']);
      expect(await app.say(tabId, '謝謝')).toBe('sent');
      await turnOver(tabId);
      expect(userTexts(tabId)).toEqual(['跑一下權限內的測試', '謝謝']);
    },
    TIMEOUT,
  );

  it(
    'is over when the background service restarted, and goes on in its conversation when asked',
    async () => {
      const tabId = await app.openChat(CODEX);
      await app.say(tabId, '這個專案在做什麼？');
      await turnOver(tabId);
      const { sessionId } = chat(tabId);
      expect(sessionId).not.toBeNull();

      await app.relaunch('serviceRestarted');
      expect(tabOf(tabId)).toMatchObject({
        provider: 'codex',
        phase: 'exited',
        held: { kind: 'ended', reason: 'daemon_restarted' },
      });
      await app.carryOn(tabId);
      await back(tabId);
      expect(tabOf(tabId).provider).toBe('codex');
      expect(chatHostOf(tabId)?.terminal).toBeNull();
      expect(chat(tabId).sessionId).toBe(sessionId);
      expect(await app.say(tabId, '接著說')).toBe('sent');
      await turnOver(tabId);
      expect(userTexts(tabId).at(-1)).toBe('接著說');
    },
    TIMEOUT,
  );

  it(
    'says why it did not open, and opens once it can',
    async () => {
      const { codex } = app.connection().scenarios;
      codex.failChats('serverFailed');
      const tabId = app.open(CODEX);
      await until(() => tabOf(tabId).phase === 'failed');
      expect(tabOf(tabId).error?.code).toBe('codex_server_failed');

      codex.failChats(null);
      await app.carryOn(tabId);
      await back(tabId);
      expect(tabOf(tabId)).toMatchObject({ provider: 'codex', phase: 'ready' });
      expect(await app.say(tabId, '現在可以了嗎？')).toBe('sent');
      await turnOver(tabId);
      expect(replies(tabId)).not.toBe('');
    },
    TIMEOUT,
  );
});
