import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { SlashCommand } from '../protocol';
import { appCommandOf } from './appCommand';
import { offeredCommands } from './offeredCommands';

/** What the daemon lists of a conversation with Codex: its own first, without a word on them. */
const LISTED: readonly SlashCommand[] = [
  { name: 'compact', description: '' },
  { name: 'review', description: '' },
  { name: 'changelog', description: 'Writes the entry', isSkill: true },
  { name: 'usage', description: 'Of the same name as the app’s', isSkill: true },
];
const offered = (listed: readonly SlashCommand[]) => offeredCommands('codex', listed, i18n.t);

describe('offeredCommands', () => {
  it('leaves what Claude Code lists as it is', () => {
    const listed = [{ name: 'model', description: 'Set the AI model' }, ...LISTED];
    expect(offeredCommands('claude', listed, i18n.t)).toBe(listed);
  });

  it('has the app’s own first, the harmless one on top, then the skills', () => {
    expect(offered(LISTED).map(({ name }) => name)).toEqual([
      'model',
      'review',
      'review branch',
      'review commit',
      'new',
      'compact',
      'skills',
      'mcp',
      'usage',
      'changelog',
    ]);
  });

  it('says in the person’s language what each of the app’s is for, and a skill’s own words', () => {
    const list = offered(LISTED);
    expect(list.filter(({ description }) => description === '')).toEqual([]);
    expect(list.find(({ name }) => name === 'usage')?.description).toBe('查看用量和上下文');
    expect(list.at(-1)).toEqual(LISTED[2]);
  });

  it('waits for the words of a review of a branch or a commit alone', () => {
    const waiting = offered(LISTED).filter(({ needsWords }) => needsWords);
    expect(waiting.map(({ name }) => name)).toEqual(['review branch', 'review commit']);
  });

  it('offers what the app answers by itself before the daemon listed anything', () => {
    const names = offered([]).map(({ name }) => name);
    expect(names).toEqual(['model', 'new', 'skills', 'mcp', 'usage']);
  });

  it('keeps one a newer daemon has', () => {
    const newer = { name: 'rename', description: 'Gives it another name' };
    expect(offered([newer]).at(-1)).toEqual(newer);
  });
});

describe('appCommandOf', () => {
  it('knows the app’s own alone in the box, for an agent without any of its own', () => {
    expect(appCommandOf('codex', '/usage')).toBe('usage');
    expect(appCommandOf('codex', ' /MCP ')).toBe('mcp');
    for (const typed of ['/model gpt', '/compact', '/review', '/changelog', 'model', '/', '']) {
      expect(appCommandOf('codex', typed), typed).toBeNull();
    }
    expect(appCommandOf('claude', '/usage')).toBeNull();
  });
});
