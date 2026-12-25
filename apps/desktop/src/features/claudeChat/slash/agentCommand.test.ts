import { describe, expect, it } from 'vitest';
import { isAgentCommand, namesSkill } from './agentCommand';

describe('isAgentCommand', () => {
  it('is any name behind a slash where the agent’s program takes commands', () => {
    for (const text of ['/compact', ' /clear', '/model opus', '/']) {
      expect(isAgentCommand(undefined, text), text).toBe(true);
    }
    for (const text of ['/tmp/a.log is full', 'look at /compact', '']) {
      expect(isAgentCommand(undefined, text), text).toBe(false);
    }
  });

  it('is one of the app’s own where it takes none; whatever else is words', () => {
    for (const text of ['/compact', ' /compact\n', '/review', '/review the last change']) {
      expect(isAgentCommand('codex', text), text).toBe(true);
    }
    for (const text of [
      '/',
      '/clear',
      '/compact but keep the interface',
      '/Compact',
      '/compacted',
      '/reviews',
      '/review/notes.md',
      '/home/me/app',
      'please /compact',
      '',
    ]) {
      expect(isAgentCommand('codex', text), text).toBe(false);
    }
  });
});

it('knows a message that begins with a skill', () => {
  const listed = [
    { name: 'compact', description: '' },
    { name: 'tidy', description: '', isSkill: true },
    { name: 'team:deck', description: '', isSkill: true },
  ];
  for (const text of ['/tidy', ' /tidy the form', '/tidy\nthe form', '/team:deck now']) {
    expect(namesSkill(listed, text), text).toBe(true);
  }
  for (const text of ['/compact', '/tidyup', '/Tidy', '/tidy/up', '$tidy', 'see /tidy', '/', '']) {
    expect(namesSkill(listed, text), text).toBe(false);
  }
  expect(namesSkill([], '/tidy')).toBe(false);
});
