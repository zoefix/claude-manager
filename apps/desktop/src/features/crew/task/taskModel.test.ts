import { describe, expect, it } from 'vitest';
import type { CrewQuestion, CrewQuestionKind, CrewTask, TeamMemberRef } from '@/ipc/types';
import { chatOf, programPrompt } from './taskModel';

const CLAUDE: TeamMemberRef = { account: 'a1' };
const CODEX: TeamMemberRef = { codex: 'a1' };
const OWN: TeamMemberRef = { agent: 'x1' };

describe('a prompt of the program’s own', () => {
  const asked = (kind?: CrewQuestionKind): CrewQuestion => ({
    id: 'q1',
    text: 'Which first?',
    to: 'you',
    at: '2026-12-11T08:00:00Z',
    ...(kind ? { kind } : {}),
  });

  it.each<[CrewQuestionKind | undefined, string | null]>([
    ['permission', 'permission'],
    ['plan', 'plan'],
    ['question', 'question'],
    ['terminal', 'terminal'],
    // These are answered in words of ours.
    ['command', null],
    [undefined, null],
  ])('is known by its kind: %s', (kind, prompt) => {
    expect(programPrompt(asked(kind), CLAUDE)).toBe(prompt);
  });

  it('is a question in the conversation where who asks has no terminal', () => {
    const waits = asked('terminal');
    expect(programPrompt(waits, CODEX)).toBe('question');
    for (const other of [OWN, undefined]) expect(programPrompt(waits, other)).toBe('terminal');
  });
});

describe('the conversation on a task', () => {
  const task = (patch: Partial<CrewTask>) => ({ session: 's1', ...patch }) as CrewTask;

  it('is read in the account, be it with its Claude or its Codex', () => {
    for (const worker of [CLAUDE, CODEX]) {
      expect(chatOf(task({ worker }))).toEqual({ instance: 'a1', session: 's1' });
      expect(chatOf(task({ worker, session: undefined }))).toBeUndefined();
    }
    expect(chatOf(task({ worker: OWN }))).toBeUndefined();
  });

  it('is the one that runs, where one does', () => {
    const chat = { instance: 'a1', session: 's2' };
    expect(chatOf(task({ worker: CODEX, chat }))).toEqual(chat);
  });
});
