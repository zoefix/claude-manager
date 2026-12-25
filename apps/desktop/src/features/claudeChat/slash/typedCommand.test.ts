import { describe, expect, it } from 'vitest';
import type { OfferedCommand } from './offeredCommands';
import { typedCommandAt } from './typedCommand';

const command = (name: string, more: Partial<OfferedCommand> = {}): OfferedCommand => ({
  name,
  description: '',
  ...more,
});
const OFFERED = [
  command('review'),
  command('review branch', { needsWords: true }),
  command('review commit', { needsWords: true }),
  command('skills'),
  command('changelog', { isSkill: true }),
];
const at = (text: string, caret = text.length) => typedCommandAt(text, caret, OFFERED);

describe('typedCommandAt', () => {
  it('has the first word, and takes a command in its place', () => {
    const typed = at('/re the last change', 3);
    expect(typed).toMatchObject({ word: 're', among: OFFERED, hasMore: true, isPicking: false });
    expect(typed?.take('review')).toEqual({ text: '/review the last change', caret: 8 });
    expect(at('/review')).toMatchObject({ word: 'review', hasMore: false });
  });

  it('goes on over a space where a longer name does', () => {
    expect(at('/review ')).toMatchObject({ word: 'review ', hasMore: false });
    expect(at('/review  Bra')).toMatchObject({ word: 'review bra' });
    const taken = at('/review bra')?.take('review branch');
    expect(taken).toEqual({ text: '/review branch ', caret: 15 });
    expect(at('/review branch ')).toMatchObject({ word: 'review branch ' });
  });

  it('has none in other words', () => {
    for (const text of ['/review it', '/review branch main', '/changelog ', '/skills a b']) {
      expect(at(text), text).toBeNull();
    }
    expect(at('review ')).toBeNull();
  });

  it('has none behind the first word but at the very end', () => {
    expect(at('/review bra', 9)).toBeNull();
    expect(typedCommandAt('/review bra', null, OFFERED)).toBeNull();
  });

  it('looks among the skills alone behind /skills, to be picked and not run', () => {
    const typed = at('/skills cha');
    expect(typed).toMatchObject({ word: 'cha', isPicking: true, among: [{ name: 'changelog' }] });
    expect(typed?.take('changelog')).toEqual({ text: '/changelog ', caret: 11 });
    expect(at('/skills ')).toMatchObject({ word: '', isPicking: true });
  });

  it('looks for none where none are told apart, as with Claude Code', () => {
    const own = [command('skills'), command('review')];
    expect(typedCommandAt('/skills ', 8, own)).toBeNull();
    expect(typedCommandAt('/review ', 8, own)).toBeNull();
  });
});
