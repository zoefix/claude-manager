// Items of every kind and shape, and a seeded generator to make them with, for the fuzz test.

const APPROVE = {
  kind: 'approve',
  // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
  then: 'auto',
};

/** A small seeded generator, so a failure plays again. */
export function random(seed: number) {
  let state = seed >>> 0;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let value = state;
    value = Math.imul(value ^ (value >>> 15), value | 1);
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61);
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
  };
  const below = (count: number) => Math.floor(next() * count);
  const pick = <T>(list: readonly T[]): T => list[below(list.length)] as T;
  return { next, below, pick };
}

export type Random = ReturnType<typeof random>;

const ODD = [null, undefined, 0, -1, 1.5, '', 'x', true, [], {}, [null], { kind: 7 }, Number.NaN];

export function odd(r: Random): unknown {
  return r.pick(ODD);
}

export function maybe<T>(r: Random, value: T): T | unknown {
  return r.next() < 0.85 ? value : odd(r);
}

export const IDS = [
  'user-1',
  'user-2',
  'text-t-0',
  'think-t-1',
  'a',
  'b',
  'request-1',
  'request-2',
  'summary-3',
];

function body(r: Random): unknown {
  switch (r.below(14)) {
    case 0:
      return {
        kind: 'user',
        text: maybe(r, 'hi [Image #1]'),
        images: maybe(r, [{ id: 'i', mediaType: 'image/png', bytes: 1, thumbnail: 'AA' }]),
        fromQueue: maybe(r, false),
      };
    case 1:
      return {
        kind: 'assistant',
        text: maybe(r, 'words'),
        isStreaming: maybe(r, true),
        textTotal: maybe(r, 9),
      };
    case 2:
      return { kind: 'thinking', text: maybe(r, 'hm'), isStreaming: maybe(r, true) };
    case 3:
      return {
        kind: 'tool',
        call: maybe(r, r.pick(IDS)),
        name: maybe(r, r.pick(['Bash', 'Edit', 'Agent', 'mcp__team__delegate'])),
        category: maybe(r, 'command'),
        group: 'g',
        state: maybe(r, r.pick(['running', 'done', 'error', 'stopped', 'paused'])),
        isBlocked: maybe(r, false),
        input: maybe(r, { command: 'ls', run_in_background: r.next() < 0.3 }),
        output: maybe(r, '{"job":"j1"}'),
        detail: maybe(
          r,
          r.pick([
            { kind: 'patch', path: 'a', hunks: [{ lines: ['+a'] }] },
            { kind: 'image', mediaType: 'image/png' },
            { kind: 'agent', model: 'm' },
            { kind: 'x' },
          ]),
        ),
      };
    case 4:
      return {
        kind: 'card',
        ask: maybe(
          r,
          r.pick([
            {
              kind: 'permission',
              tool: 'Bash',
              subject: maybe(r, 'ls'),
              options: maybe(r, [
                {
                  index: maybe(r, 1),
                  kind: 'rule',
                  scope: maybe(r, 'local'),
                  subjects: ['Bash(ls)'],
                },
              ]),
              detail: maybe(r, 'ls'),
            },
            {
              kind: 'question',
              questions: maybe(r, [
                {
                  text: 'Q?',
                  options: [{ label: 'A' }],
                  isMulti: maybe(r, true),
                  isSecret: maybe(r, true),
                },
              ]),
              isInPassing: maybe(r, true),
            },
            // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
            { kind: 'planReview', plan: maybe(r, '# P'), then: maybe(r, ['auto']) },
            { kind: 'subSession', title: 'T', prompt: 'P' },
            { kind: 'future' },
          ]),
        ),
        state: maybe(
          r,
          r.pick([
            { state: 'pending' },
            {
              state: 'answered',
              answer: maybe(r, {
                kind: 'question',
                answers: maybe(r, [{ labels: ['A'], other: 'o' }]),
              }),
              by: 'phone',
              at: 'x',
            },
            {
              state: 'answered',
              answer: { kind: 'plan', decision: maybe(r, APPROVE) },
              by: 'desktop',
              at: 'x',
            },
            {
              state: 'settled',
              answer: { kind: 'permission', decision: 'allow', option: maybe(r, 1) },
              outcome: maybe(r, 'ask'),
              reason: 'r',
            },
            { state: 'inTerminal' },
            { state: 'expired' },
          ]),
        ),
      };
    case 5:
      return {
        kind: 'notice',
        code: maybe(r, r.pick(['turn_error', 'events_lost', 'new_code'])),
        params: maybe(r, { detail: 'd', lost: '2' }),
      };
    case 6:
      return {
        kind: 'turnEnd',
        reason: maybe(r, 'done'),
        files: maybe(r, [{ path: 'a', added: 1, removed: 0, isCreated: false }]),
        durationMs: maybe(r, 5),
      };
    case 7:
      return { kind: 'command', name: 'compact', text: maybe(r, 'ok') };
    case 8:
      return { kind: 'worktree', change: maybe(r, 'entered'), name: 'w' };
    case 9:
      return {
        kind: 'taskResult',
        task: maybe(r, 'a'),
        title: 't',
        state: maybe(r, 'done'),
        summary: 's',
      };
    default:
      return odd(r);
  }
}

export function item(r: Random): unknown {
  if (r.next() < 0.05) return odd(r);
  return {
    id: maybe(r, r.pick(IDS)),
    order: maybe(r, r.below(40)),
    at: maybe(r, r.pick(['2027-01-15T08:00:00Z', 'not a time'])),
    fallback: maybe(r, r.next() < 0.5 ? 'plain words' : undefined),
    body: body(r),
  };
}
