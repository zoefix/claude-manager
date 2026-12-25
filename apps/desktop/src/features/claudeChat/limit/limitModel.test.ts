import { describe, expect, it } from 'vitest';
import { type ChatItem, type ChatState, INITIAL_CHAT, type QueuedPrompt } from '../chatModel';
import { isWindow, limitKeeping, limitSpan, readLimit, type UsageLimit } from './limitModel';

const LIMIT: UsageLimit = { window: 'five_hour', resetsAt: 1_000 };
const entry = (state: QueuedPrompt['state']): QueuedPrompt => ({
  id: 'q1',
  text: 'then this',
  images: [],
  state,
});
const ended = (limit?: UsageLimit): ChatItem => ({
  kind: 'notice',
  id: 'e1',
  code: 'turn_error',
  detail: '',
  ...(limit ? { limit } : {}),
});
const chat = (change: Partial<ChatState>): ChatState => ({ ...INITIAL_CHAT, ...change });

describe('a used-up limit', () => {
  it('is read with what the daemon knows of it', () => {
    const at = '2026-12-23T03:00:00Z';
    expect(readLimit({ window: 'five_hour', resetsAt: at })).toEqual({
      window: 'five_hour',
      resetsAt: Date.parse(at),
    });
    expect(readLimit({})).toEqual({ window: null, resetsAt: null });
    expect(readLimit({ window: '', resetsAt: 'soon' })).toEqual({ window: null, resetsAt: null });
    expect(readLimit(undefined)).toBeNull();
  });

  it('has a name of its own for the windows the app knows', () => {
    const windows = ['five_hour', 'seven_day', 'seven_day_opus', 'seven_day_sonnet', 'later', null];
    expect(windows.map(limitSpan)).toEqual([
      'fiveHour',
      'weekly',
      'weeklyOpus',
      'weeklySonnet',
      'other',
      'other',
    ]);
  });
});

describe('whether what ran out is a window of time', () => {
  const nothing: UsageLimit = { window: null, resetsAt: null };

  it('is always so of Claude’s', () => {
    expect(isWindow(nothing, undefined)).toBe(true);
    expect(isWindow(LIMIT, 'claude')).toBe(true);
  });

  it('is so of Codex’s once it has a name or an end: else it may be the plan or the credits', () => {
    expect(isWindow(LIMIT, 'codex')).toBe(true);
    expect(isWindow({ ...nothing, window: '30_days' }, 'codex')).toBe(true);
    expect(isWindow({ ...nothing, resetsAt: 1_000 }, 'codex')).toBe(true);
    expect(isWindow(nothing, 'codex')).toBe(false);
  });
});

describe('the limit messages wait for', () => {
  it('is the frame’s, or the last notice’s until the frame comes', () => {
    const waiting = [entry('failed')];
    expect(limitKeeping(chat({ waiting, usageLimit: LIMIT }))).toBe(LIMIT);
    expect(limitKeeping(chat({ waiting, items: [ended(LIMIT)] }))).toBe(LIMIT);
  });

  it('is none for a message that was not sent for another reason', () => {
    const waiting = [entry('failed')];
    expect(limitKeeping(chat({ waiting, items: [ended()] }))).toBeNull();
    const since: ChatItem = { kind: 'user', id: 'u2', text: 'more', images: [] };
    expect(limitKeeping(chat({ waiting, items: [ended(LIMIT), since] }))).toBeNull();
  });

  it('is none once nothing is kept, though the frame still says so for a moment', () => {
    expect(limitKeeping(chat({ usageLimit: LIMIT }))).toBeNull();
    expect(limitKeeping(chat({ waiting: [entry('waiting')], usageLimit: LIMIT }))).toBeNull();
    expect(limitKeeping(undefined)).toBeNull();
  });
});
