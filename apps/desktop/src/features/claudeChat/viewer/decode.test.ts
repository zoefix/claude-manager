import { describe, expect, it } from 'vitest';
import { readKept, readMode, readQueue, readStatus } from './decode';
import { readCard } from './decodeCard';
import { toDesktopFields } from './toDesktopState';

describe('readMode', () => {
  it('reads the mode that does not ask, and one it does not know as unknown', () => {
    expect(readMode('dontAsk')).toBe('dontAsk');
    expect(readMode('somethingNewer')).toBe('unknown');
  });
});

describe('readKept', () => {
  const until = '2026-11-21T08:00:00Z';

  it('reads until when what was kept goes, and whether its beginning is missing', () => {
    expect(readKept({ until })).toEqual({ until });
    expect(readKept({ until, isCut: true })).toEqual({ until, isCut: true });
    expect(readKept({ until, isCut: 'yes' })).toEqual({ until });
  });

  it('takes what says no time for the conversation’s own record', () => {
    for (const value of [undefined, null, {}, { until: 'yesterday' }, { until: 7 }, 'kept']) {
      expect(readKept(value)).toBeNull();
    }
  });
});

describe('readStatus', () => {
  it('reads every reason a send would not be taken, and an unknown one as unknown', () => {
    const status = (cannotSend: unknown) =>
      readStatus({ state: 'finished', isLive: false, turnTokens: 0, cannotSend })?.cannotSend;
    expect(status('inUse')).toBe('inUse');
    expect(status('notRunning')).toBe('notRunning');
    expect(status('somethingNewer')).toBe('unknown');
    expect(readStatus({ state: 'idle', isLive: true })?.cannotSend).toBeUndefined();
  });

  it('reads why a conversation that is over cannot go on, and an unknown reason as unknown', () => {
    const status = (cannotResume: unknown) =>
      readStatus({ state: 'finished', isLive: false, turnTokens: 0, cannotResume })?.cannotResume;
    expect(status('archived')).toBe('archived');
    expect(status('missing')).toBe('missing');
    expect(status('folderGone')).toBe('folderGone');
    expect(status('somethingNewer')).toBe('unknown');
    expect(status(undefined)).toBeUndefined();
  });

  it('tells a card that moved to the terminal by itself from one handed there', () => {
    const need = (value: unknown) =>
      readStatus({ state: 'needsAnswer', isLive: true, turnTokens: 0, need: value })?.need;
    expect(need({ kind: 'terminal', reason: 'question', isExpired: true })).toEqual({
      kind: 'terminal',
      reason: 'question',
      isExpired: true,
    });
    for (const isExpired of [false, 'true', undefined]) {
      expect(need({ kind: 'terminal', reason: 'permission', isExpired })).toEqual({
        kind: 'terminal',
        reason: 'permission',
      });
    }
  });

  it('reads what a menu of the CLI’s own shows, leaving out what is no option', () => {
    const need = (prompt: unknown) =>
      readStatus({
        state: 'needsAnswer',
        isLive: true,
        turnTokens: 0,
        need: { kind: 'terminal', reason: 'menu', prompt },
      })?.need;
    expect(
      need({
        title: 'Select model',
        options: [
          { number: 1, text: 'Default', isSelected: true },
          { number: 2, text: 'Haiku', isSelected: 'yes' },
          { number: -1, text: 'Broken' },
          'stray',
        ],
      }),
    ).toEqual({
      kind: 'terminal',
      reason: 'menu',
      prompt: {
        title: 'Select model',
        options: [
          { number: 1, text: 'Default', isSelected: true },
          { number: 2, text: 'Haiku' },
        ],
      },
    });
    expect(need({ title: 'Settings', options: [] })).toEqual({
      kind: 'terminal',
      reason: 'menu',
      prompt: { title: 'Settings' },
    });
    expect(need({ options: [] })).toEqual({ kind: 'terminal', reason: 'menu' });
  });
});

describe('readQueue', () => {
  it('reads all that waits, also past what a send may queue', () => {
    const queue = Array.from({ length: 45 }, (_, index) => ({
      id: `queued-${index}`,
      key: `k${index}`,
      text: `message ${index}`,
    }));
    expect(readQueue(queue)?.map((entry) => entry.id)).toEqual(queue.map((entry) => entry.id));
    expect(readQueue([{ key: 'no-id', text: 'stray' }])).toEqual([]);
  });
});

describe('a card that moved to the terminal', () => {
  const card = (state: unknown) =>
    readCard({ ask: { kind: 'permission', tool: 'Bash', subject: 'ls', detail: 'ls' }, state })
      ?.state;

  it('says whether it waited too long, and older daemons say nothing of it', () => {
    expect(card({ state: 'inTerminal', isExpired: true })).toEqual({
      state: 'inTerminal',
      isExpired: true,
    });
    expect(card({ state: 'inTerminal' })).toEqual({ state: 'inTerminal' });
    expect(card({ state: 'inTerminal', isExpired: 'yes' })).toEqual({ state: 'inTerminal' });
  });

  it('keeps the terminal’s wait as the desktop frame tells it', () => {
    const attention = (value: unknown) => toDesktopFields({ attention: value }).attention;
    expect(attention({ reason: 'question', message: 'Which?', isExpired: true })).toEqual({
      reason: 'question',
      message: 'Which?',
      isExpired: true,
    });
    expect(attention({ reason: 'plan', message: '' })).toEqual({ reason: 'plan', message: '' });
  });
});

describe('the engine a conversation works with', () => {
  const read = (engine: unknown) => toDesktopFields({ engine }).engine;

  it('is what its claude was started with, and what it chose', () => {
    expect(read({ choice: 'desktop', engine: 'cli', isSwitching: true })).toEqual({
      choice: 'desktop',
      inUse: 'cli',
      isSwitching: true,
    });
    expect(read({ engine: 'desktop' })).toEqual({
      choice: null,
      inUse: 'desktop',
      isSwitching: false,
    });
  });

  it('lacks its tools only where the daemon says so', () => {
    expect(toDesktopFields({ lacksTools: true }).lacksTools).toBe(true);
    expect(toDesktopFields({ lacksTools: 'yes' }).lacksTools).toBe(false);
    expect(toDesktopFields({}).lacksTools).toBe(false);
  });

  it('is nothing before its claude runs, or for one this app does not know', () => {
    expect(read(undefined)).toBeNull();
    expect(read({ choice: 'cli' })).toBeNull();
    expect(read({ engine: 'somethingNewer' })).toBeNull();
  });
});

describe('a question’s card', () => {
  const question = { text: 'Which key?', options: [], isMulti: false };
  const ask = (fields: Record<string, unknown>) =>
    readCard({ ask: { kind: 'question', ...fields }, state: { state: 'pending' } })?.ask;

  it('says that nobody waits for it, or that its answer is a secret, only when told so', () => {
    expect(ask({ questions: [question] })).toEqual({ kind: 'question', questions: [question] });
    expect(
      ask({ questions: [{ ...question, isSecret: true }, question], isInPassing: true }),
    ).toEqual({
      kind: 'question',
      questions: [{ ...question, isSecret: true }, question],
      isInPassing: true,
    });
    for (const odd of [false, null, 'true', 1]) {
      expect(ask({ questions: [{ ...question, isSecret: odd }], isInPassing: odd })).toEqual({
        kind: 'question',
        questions: [question],
      });
    }
  });

  it('keeps the lines on it only where the daemon itself asks', () => {
    const asks = { kind: 'question', questions: [question] };
    const words = (given: unknown) =>
      readCard({ ask: asks, state: { state: 'pending' }, words: given })?.words;
    const own = { code: 'sub_session_go_on', text: '继续' };
    expect(words([own])).toEqual([{ ...own, params: {}, place: 'said' }]);
    // What it says on one of the agent's comes in the desktop's frame.
    const theirs = { code: 'codex_card_asks', params: { agent: 'Ada' }, text: '子代理「Ada」问：' };
    for (const given of [[theirs], [own, theirs], [{ text: '继续' }], [], undefined, 'words']) {
      expect(words(given)).toBeUndefined();
    }
  });
});
