// The speeds of a conversation with Codex on the mock daemon: as the real one, it goes at another
// from its next turn on, and at the standard one where the model does not have it.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { ChatDesktop, DesktopAction } from '@/gen/proto';
import { toApiError } from '../../errors';
import { MOCK_CODEX_MODELS } from '../codex/models';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { command, openTab, send } from './tabTestKit';

const [FIRST, OTHER] = MOCK_CODEX_MODELS;

let connection: MockConnection;
let chat: Awaited<ReturnType<typeof openTab>>['chat'];
let frame: ChatDesktop | null = null;

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
const act = (action: DesktopAction) =>
  connection.client.call('chat.desktopCommand', { chat, key: crypto.randomUUID(), action });
const setTier = (tier: string) => act({ kind: 'setTier', tier });
const speeds = () => {
  const { tiers, tier, isSwitchingTier } = frame?.modes ?? {};
  return { tiers: tiers?.map(({ id }) => id), tier, isSwitchingTier };
};

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await pass(0);
  connection.scenarios.codex.play(2, 'signedIn');
  ({ chat } = await openTab(connection, { instance: ids.personal, provider: 'codex' }));
  connection.client.watchChat(
    { chat, place: 'tab' },
    {
      onWatching: () => {},
      onOpened: () => {},
      onEvents: () => {},
      onDesktop: (desktop) => {
        frame = desktop;
      },
      onFollowed: (followed) => {
        chat = followed.chat;
      },
      onEnd: () => {},
    },
  );
  await pass(1000);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

it('are those of the model, at the standard one until another is picked', async () => {
  const tiers = FIRST?.tiers?.map(({ id }) => id);
  expect(tiers).toHaveLength(2);
  expect(speeds()).toEqual({ tiers });
  await setTier('priority');
  expect(speeds()).toEqual({ tiers, tier: 'priority' });
  await setTier('default');
  expect(speeds()).toEqual({ tiers });
  const refusal = await setTier('ultrafast').catch(toApiError);
  expect(refusal).toMatchObject({ code: 'invalid_request', params: { reason: 'notOffered' } });
});

it('change with the next message, and with its model', async () => {
  await command(connection, chat, send('權限'));
  await pass(1000);
  await setTier('priority');
  expect(speeds()).toMatchObject({ tier: 'priority', isSwitchingTier: true });
  await command(connection, chat, { kind: 'stop' });
  expect(speeds()).toEqual({ tiers: expect.any(Array), tier: 'priority' });
  // The other has none, and the pick is still there for the first.
  await command(connection, chat, { kind: 'setModel', model: OTHER?.id ?? '' });
  expect(speeds()).toEqual({});
  await command(connection, chat, { kind: 'setModel', model: FIRST?.id ?? '' });
  expect(speeds()).toMatchObject({ tier: 'priority' });
});

it('are Codex’s alone', async () => {
  const other = await openTab(connection, { instance: ids.personal });
  await pass(1000);
  const refusal = await connection.client
    .call('chat.desktopCommand', {
      chat: other.chat,
      key: 'tier-1',
      action: { kind: 'setTier', tier: 'priority' },
    })
    .catch(toApiError);
  expect(refusal).toMatchObject({ params: { reason: 'notOffered' } });
});
