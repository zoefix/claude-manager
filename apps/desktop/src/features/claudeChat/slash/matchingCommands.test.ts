import { describe, expect, it } from 'vitest';
import { matchingCommands } from './matchingCommands';

const commands = ['review-pr', 'tools:review', 'review', 'context', 'preview'].map((name) => ({
  name,
  description: '',
}));
const names = (typed: string) => matchingCommands(commands, typed).map((item) => item.name);

describe('matchingCommands', () => {
  it('puts the very name first, then what starts with it, then a plugin’s own name', () => {
    expect(names('review')).toEqual(['review', 'review-pr', 'tools:review']);
    expect(names('REV')).toEqual(['review-pr', 'review', 'tools:review']);
    expect(names('tools:rev')).toEqual(['tools:review']);
  });

  it('goes on with a longer name after a space', () => {
    const longer = ['review commit', 'review', 'reviewer', 'review branch'].map((name) => ({
      name,
      description: '',
    }));
    const found = (typed: string) => matchingCommands(longer, typed).map((item) => item.name);
    expect(found('review ')).toEqual(['review', 'review commit', 'review branch']);
    expect(found('review b')).toEqual(['review branch']);
  });

  it('lists them all, in their order, before anything is typed', () => {
    expect(names('')).toEqual(commands.map((item) => item.name));
    expect(names('nothing')).toEqual([]);
  });
});
