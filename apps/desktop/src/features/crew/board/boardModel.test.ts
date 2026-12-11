import { describe, expect, it } from 'vitest';
import type { CrewInboxItem } from '@/ipc/types';
import {
  forYouIn,
  isFiltered,
  NO_FILTER,
  pathsOf,
  queryFilter,
  shownState,
  splitLine,
  subjectOf,
} from './boardModel';
import { ignoredProblem, normalIgnored } from './ignoredFiles';
import { GOAL, sampleThreads } from './testKit';

const threads = new Map(sampleThreads().map((thread) => [thread.id, thread]));
const of = (id: string) => {
  const thread = threads.get(id);
  if (!thread) throw new Error(id);
  return thread;
};

describe('how a thread stands', () => {
  it('says the person’s move first, then how a question stands', () => {
    expect(shownState(of('h3wake'))).toBe('you');
    expect(shownState(of('h1ask'))).toBe('open');
    expect(shownState(of('h6done'))).toBe('answered');
    expect(shownState(of('h4dec'))).toBe('decided');
    expect(shownState(of('h7closed'))).toBe('closed');
  });

  it('says nothing of a warning or a note that waits on no one', () => {
    expect(shownState(of('h2warn'))).toBeNull();
    expect(shownState(of('h5sys'))).toBeNull();
  });

  it('does not offer a settled thread to the person again', () => {
    expect(shownState({ ...of('h4dec'), isForYou: true })).toBe('decided');
  });
});

describe('the filters', () => {
  it('ask the daemon only for what narrows', () => {
    expect(isFiltered(NO_FILTER)).toBe(false);
    expect(queryFilter(NO_FILTER)).toEqual({});
    expect(queryFilter({ kind: 'warning', member: null })).toEqual({ kind: 'warning' });
    expect(queryFilter({ kind: 'all', member: 'm3back' })).toEqual({ member: 'm3back' });
    expect(isFiltered({ kind: 'all', member: 'm3back' })).toBe(true);
  });
});

describe('the tab’s number', () => {
  it('counts only the threads passed to the person in this goal', () => {
    const item = (kind: string, goal: string): CrewInboxItem =>
      ({ key: `${kind}${goal}`, kind, goal, at: '' }) as unknown as CrewInboxItem;
    const items = [item('thread', GOAL), item('thread', 'other'), item('question', GOAL)];
    expect(forYouIn(items, GOAL)).toBe(1);
    expect(forYouIn(items, null)).toBe(0);
  });
});

describe('paths', () => {
  it('splits a line off a path, and leaves one without', () => {
    expect(splitLine('src/api/login.ts:42')).toEqual({ path: 'src/api/login.ts', line: 42 });
    expect(splitLine('src/api/login.ts:42:7')).toEqual({ path: 'src/api/login.ts', line: 42 });
    expect(splitLine('src/api/')).toEqual({ path: 'src/api/' });
  });

  it('names each once across the thread, and the task whose files they are', () => {
    expect(pathsOf(of('h6done'))).toEqual(['src/auth/reset.rs:18']);
    const [question, answer] = of('h6done').posts;
    expect(question && subjectOf(question)).toBe('t00001');
    expect(answer && subjectOf(answer)).toBe('t00003');
    const [note] = of('h5sys').posts;
    expect(note && subjectOf(note)).toBe('t00003');
  });
});

describe('files that never count', () => {
  it('takes paths relative to the repository, each once, beside the built-in ones', () => {
    expect(normalIgnored('  ./src/gen/api.ts ')).toBe('src/gen/api.ts');
    expect(ignoredProblem('src/gen/api.ts', [])).toBeNull();
    expect(ignoredProblem('', [])).toBeNull();
    expect(ignoredProblem('/srv/app/api.ts', [])).toBe('absolute');
    expect(ignoredProblem('~/api.ts', [])).toBe('absolute');
    expect(ignoredProblem('C:\\app\\api.ts', [])).toBe('absolute');
    expect(ignoredProblem('src/../../etc/passwd', [])).toBe('parent');
    expect(ignoredProblem('Cargo.lock', [])).toBe('builtIn');
    expect(ignoredProblem('./src/gen/api.ts', ['src/gen/api.ts'])).toBe('taken');
    expect(ignoredProblem('x'.repeat(200), [])).toBeNull();
    expect(ignoredProblem('x'.repeat(201), [])).toBe('tooLong');
    const full = Array.from({ length: 32 }, (_, index) => `gen/${index}.ts`);
    expect(ignoredProblem('gen/new.ts', full)).toBe('full');
  });
});
