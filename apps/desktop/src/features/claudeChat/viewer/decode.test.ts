import { describe, expect, it } from 'vitest';
import { readStatus } from './decode';
import { readCard } from './decodeCard';
import { toDesktopFields } from './toDesktopState';

describe('readStatus', () => {
  it('reads every reason a send would not be taken, and an unknown one as unknown', () => {
    const status = (cannotSend: unknown) =>
      readStatus({ state: 'finished', isLive: false, turnTokens: 0, cannotSend })?.cannotSend;
    expect(status('inUse')).toBe('inUse');
    expect(status('notRunning')).toBe('notRunning');
    expect(status('somethingNewer')).toBe('unknown');
    expect(readStatus({ state: 'idle', isLive: true })?.cannotSend).toBeUndefined();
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

  // X8DD9AT2.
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

  it('is nothing before its claude runs, or for one this app does not know', () => {
    expect(read(undefined)).toBeNull();
    expect(read({ choice: 'cli' })).toBeNull();
    expect(read({ engine: 'somethingNewer' })).toBeNull();
  });
});
