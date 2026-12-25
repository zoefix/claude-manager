import { beforeEach, describe, expect, it, vi } from 'vitest';
import { escapeChat } from './chatActions';
import type { ChatItem } from './chatModel';
import { patchChat, showChat } from './chatTestKit';
import { answerRequest, stopTurn } from './viewer/daemonChat';

vi.mock('./viewer/daemonChat', async (original) => ({
  ...(await original<typeof import('./viewer/daemonChat')>()),
  answerRequest: vi.fn(),
  stopTurn: vi.fn(),
}));

const TAB = 'tab';

type Card = Extract<ChatItem, { kind: 'request' }>;

const card = (id: string, change: Partial<Card>): Card => ({
  kind: 'request',
  id,
  request: 'permission',
  tool: 'Bash',
  input: {},
  canRemember: false,
  state: 'pending',
  summary: '',
  suggestions: [],
  ...change,
});

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB);
});

describe('Esc with no card waiting', () => {
  it('stops a turn that runs, and one that has not started yet', () => {
    patchChat(TAB, { isRunning: true, awaitingTurn: false });
    expect(escapeChat(TAB)).toBe(true);
    expect(stopTurn).toHaveBeenCalledTimes(1);
    patchChat(TAB, { isRunning: false, awaitingTurn: true });
    expect(escapeChat(TAB)).toBe(true);
    expect(stopTurn).toHaveBeenCalledTimes(2);
    expect(stopTurn).toHaveBeenLastCalledWith(TAB);
  });

  it('is left alone while nothing is under way', () => {
    patchChat(TAB, { isRunning: false, awaitingTurn: false });
    expect(escapeChat(TAB)).toBe(false);
    expect(stopTurn).not.toHaveBeenCalled();
  });
});

describe('Esc past what was asked in passing', () => {
  const asked = card('asked', { request: 'question', isInPassing: true });

  it('refuses the permission the turn waits for', () => {
    patchChat(TAB, { isRunning: true, items: [asked, card('asks', {})] });
    expect(escapeChat(TAB)).toBe(true);
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith(TAB, 'asks', 'deny', undefined);
    expect(stopTurn).not.toHaveBeenCalled();
  });

  it('stops the turn, and does nothing once that is over', () => {
    patchChat(TAB, { isRunning: true, items: [asked] });
    expect(escapeChat(TAB)).toBe(true);
    expect(stopTurn).toHaveBeenCalledExactlyOnceWith(TAB);
    patchChat(TAB, { isRunning: false });
    expect(escapeChat(TAB)).toBe(false);
    expect(answerRequest).not.toHaveBeenCalled();
  });
});
