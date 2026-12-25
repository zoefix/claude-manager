// A conversation that runs nowhere, read from its end: what is said while it comes, and what keeps
// it, or what lies further back, away.
import { describe, expect, it } from 'vitest';
import type { ErrorCode } from '@/gen/proto';
import {
  type ChatViewer,
  createViewer,
  type PastProblem,
  pastOf,
  requestEarlier,
} from './chatViewer';
import { chatRef, DaemonLog } from './fixtures/daemonLog';
import { userBody } from './fixtures/messages';
import { feed, ids, opened } from './fixtures/viewerSteps';

const OLDER = 'hb.user-1';
const BLOCKS = [
  ['codex_conversation_archived', 'archived'],
  ['codex_conversation_missing', 'missing'],
] as const satisfies readonly (readonly [ErrorCode, string])[];

const spoken = () => {
  const log = new DaemonLog();
  log.add('user-1', userBody('hello'));
  return log;
};
/** What was last said is held, and the rest a page away. */
const held = () => opened(spoken(), 200, OLDER).viewer;
const unopened = (code: ErrorCode, viewer = createViewer(chatRef())) =>
  feed(viewer, { kind: 'opening' }, { kind: 'unopened', code }).viewer;
/** The page before what is held is asked for, and fails with `code`. */
const missed = (viewer: ChatViewer, code: ErrorCode, isOver = true) => {
  const asked = requestEarlier(viewer).viewer;
  return feed(asked, {
    kind: 'earlierFailed',
    cursor: asked.loadingEarlier ?? '',
    code,
    ...(isOver ? { isOver } : {}),
  }).viewer;
};

describe('a conversation that runs nowhere', () => {
  it('is on its way from the moment it is asked for until it comes', () => {
    const { viewer } = feed(createViewer(chatRef()), { kind: 'opening' });
    expect(pastOf(viewer)).toBe('loading');
    expect(feed(viewer, { kind: 'opening' }).viewer).toBe(viewer);
    const came = feed(viewer, { kind: 'opened', opened: spoken().opened() }).viewer;
    expect(came.isOpening).toBe(false);
    expect(pastOf(came)).toBeNull();
    expect(ids(came)).toEqual(['user-1']);
  });

  it.each<[ErrorCode, PastProblem]>([
    ['instance_not_running', 'asleep'],
    ['codex_conversation_archived', 'gone'],
    ['codex_conversation_missing', 'gone'],
    ['not_found', 'nothing'],
    ['guest_unreachable', 'waiting'],
  ])('that cannot be had, with %s, is %s from the first time on', (code, problem) => {
    const viewer = unopened(code);
    expect(viewer.isOpening).toBe(false);
    expect(pastOf(viewer)).toBe(problem);
  });

  it('that could not be read is said to be so only the second time', () => {
    const once = unopened('internal');
    expect(pastOf(once)).toBe('loading');
    expect(pastOf(unopened('internal', once))).toBe('unread');
  });

  it('is whatever the copy on this computer holds, until its own record comes', () => {
    const until = '2026-11-21T08:00:00Z';
    const copy = { ...spoken().opened(), epoch: 'record', kept: { until, isCut: true } };
    const read = feed(createViewer(chatRef()), { kind: 'opened', opened: copy }).viewer;
    expect(read.kept).toEqual({ until, isCut: true });
    const own = feed(read, { kind: 'opened', opened: spoken().opened() }).viewer;
    expect(own.kept).toBeNull();
    expect(ids(own)).toEqual(['user-1']);
  });

  it.each(BLOCKS)('says after %s why it cannot go on, and keeps what is held', (code, why) => {
    expect(unopened(code).status.cannotResume).toBe(why);
    const refused = feed(held(), { kind: 'refused', code }).viewer;
    for (const viewer of [refused, unopened(code, held())]) {
      expect(viewer).toMatchObject({ pastProblem: null, status: { cannotResume: why } });
      expect(ids(viewer)).toEqual(['user-1']);
      expect(requestEarlier(viewer).actions).toHaveLength(1);
    }
  });
});

describe('what came before the words held of it', () => {
  it.each<[ErrorCode]>([['instance_not_running'], [BLOCKS[0][0]], [BLOCKS[1][0]]])(
    'is out of reach after %s, and asked for no more',
    (code) => {
      const viewer = missed(held(), code);
      expect(pastOf(viewer)).toBe('ended');
      expect(ids(viewer)).toEqual(['user-1']);
      expect(requestEarlier(viewer)).toEqual({ viewer, actions: [] });
    },
  );

  it('is only a page that did not come where the conversation goes on, or for a passing reason', () => {
    for (const viewer of [
      missed(held(), 'instance_not_running', false),
      missed(held(), 'guest_unreachable'),
      missed(held(), 'internal'),
    ]) {
      expect(pastOf(viewer)).toBe('unread');
      expect(requestEarlier(viewer).actions).toEqual([{ kind: 'loadEarlier', cursor: OLDER }]);
    }
  });

  it.each<[ErrorCode, PastProblem]>([
    ['instance_not_running', 'asleep'],
    ['codex_conversation_missing', 'gone'],
  ])('keeps all of it away, with %s, where none was held', (code, problem) => {
    // Its snapshot held nothing of what was said: a page of that was asked for at once.
    const { viewer } = opened(new DaemonLog(), 200, 'hn');
    expect(pastOf(missed(viewer, code))).toBe(problem);
  });

  it('can be asked for again once the account runs', () => {
    const out = feed(missed(held(), 'instance_not_running'), { kind: 'reachable' }).viewer;
    expect(pastOf(out)).toBeNull();
    expect(requestEarlier(out).actions).toEqual([{ kind: 'loadEarlier', cursor: OLDER }]);
    const asleep = unopened('instance_not_running');
    expect(pastOf(feed(asleep, { kind: 'reachable' }).viewer)).toBeNull();
  });

  it.each(BLOCKS)('stays out of reach after %s, whether the account runs or not', (code) => {
    for (const viewer of [missed(held(), code), unopened(code)]) {
      expect(feed(viewer, { kind: 'reachable' }).viewer).toBe(viewer);
    }
  });

  it('is not touched by the account running where nothing kept it away', () => {
    const viewer = held();
    expect(feed(viewer, { kind: 'reachable' }).viewer).toBe(viewer);
  });
});
