// A tab with Claude that the background service turns away before anything ran, end to end on the
// mock: it says why at once, and asked again it goes on in another host, never in the dead one.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LANGUAGES } from '@/i18n';
import { describeError, hasCatalogEntry, placeholderNames } from '@/i18n/errorText';
import { apiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';
import { chatHostOf } from './chatHosts';
import { CWD, chat, playHeldChats, replies, tabOf, until } from './heldChatPlay';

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

beforeEach(() => app.setUp());
afterEach(() => app.tearDown());

const REFUSED: [string, ApiError][] = [
  ['nobody is signed in', apiError('auth_required', 'sign in first')],
  ['its folder is gone', apiError('folder_missing', 'the folder is gone', { path: CWD })],
  [
    'its folder is not shared any more',
    apiError('folder_not_shared', 'the folder is not shared', { path: CWD, account: 'claude2' }),
  ],
];

/** The next start is taken, then turned away for `error` with nothing opened in its host. */
function turnAway(error: ApiError): void {
  const { hosts } = app.connection().chatHosts;
  const adopt = hosts.adopt.bind(hosts);
  vi.spyOn(hosts, 'adopt').mockImplementationOnce((host, conversation) => {
    adopt(host, conversation);
    queueMicrotask(() => hosts.endUnstarted(host, error));
  });
}

describe('a tab with Claude that is turned away', () => {
  it.each(REFUSED)(
    'says so at once when %s, and starts in another host once asked again',
    async (_why, error) => {
      turnAway(error);
      const tabId = app.open();
      await until(() => tabOf(tabId).phase === 'failed', 5_000);
      expect(tabOf(tabId).error).toEqual(error);
      const [dead] = app.hosts();
      expect(dead?.state).toEqual({ kind: 'ended', endedBy: 'exited' });

      await app.carryOn(tabId);
      await until(() => tabOf(tabId).phase === 'ready' && chat(tabId).phase === 'active');
      expect(chatHostOf(tabId)?.id).not.toBe(dead?.id);
      expect(await app.say(tabId, '現在可以了嗎？')).toBe('sent');
      await until(() => !chat(tabId).isRunning);
      expect(replies(tabId)).not.toBe('');
    },
    TIMEOUT,
  );

  it.each(REFUSED)('has words for it in every language when %s', (_why, error) => {
    for (const language of LANGUAGES) {
      expect(hasCatalogEntry(error.code, language), language).toBe(true);
      const { title, hint } = describeError(error, language);
      expect(placeholderNames(title + hint), language).toEqual([]);
    }
  });
});
