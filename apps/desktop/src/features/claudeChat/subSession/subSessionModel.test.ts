import { describe, expect, it } from 'vitest';
import { parseBridgeLine } from '../protocol';
import { startAskOf } from './subSessionModel';
import { taskMessage } from './taskBrief';

const SESSION = '5f1c0e7a-2b3d-4c5e-8f9a-0b1c2d3e4f5a';

describe('what a start card asks', () => {
  it('reads as the daemon’s card gave it, and what became of it', () => {
    expect(
      startAskOf({ title: 'Fix login', prompt: 'Fix it.', folder: null, worktree: false }),
    ).toEqual({
      title: 'Fix login',
      prompt: 'Fix it.',
      folder: null,
      worktree: false,
      session: null,
      refusal: null,
      limit: null,
    });
    expect(
      startAskOf({
        title: 'Docs',
        prompt: 'Write them.',
        folder: '/work/docs',
        worktree: true,
        session: SESSION,
      }),
    ).toMatchObject({ folder: '/work/docs', worktree: true, session: SESSION, refusal: null });
    expect(startAskOf({ title: 'A', prompt: 'B', refusal: 'limit' })?.refusal).toBe('limit');
    expect(startAskOf({ title: 'A', prompt: 'B', refusal: 'chatLimit', limit: 32 })).toMatchObject({
      refusal: 'chatLimit',
      limit: 32,
    });
  });

  it('names the agent it is with only where the card does, and when that one has room again', () => {
    const asked = { title: 'A', prompt: 'B' };
    expect(startAskOf({ ...asked, provider: 'codex' })?.provider).toBe('codex');
    expect(startAskOf({ ...asked, provider: 'claude' })?.provider).toBe('claude');
    for (const provider of [undefined, null, 'unknown', 'later', 7]) {
      expect(startAskOf({ ...asked, provider })).not.toHaveProperty('provider');
    }
    const refused = { ...asked, provider: 'codex', refusal: 'nearLimit' };
    const resetsAt = '2026-12-26T00:00:00Z';
    expect(startAskOf({ ...refused, resetsAt })).toMatchObject({ refusal: 'nearLimit', resetsAt });
    for (const wrong of [undefined, 7, 'soon']) {
      expect(startAskOf({ ...refused, resetsAt: wrong })).not.toHaveProperty('resetsAt');
    }
  });

  it('takes nothing it cannot use', () => {
    expect(startAskOf(null)).toBeNull();
    expect(startAskOf({ title: 7, prompt: 'B' })).toBeNull();
    expect(startAskOf({ title: 'A', prompt: 'B', session: '../etc' })?.session).toBeNull();
    expect(startAskOf({ title: 'A', prompt: 'B', refusal: 'newer' })?.refusal).toBe('unknown');
    // Its words need the number.
    for (const limit of [undefined, 0, -1, 1.5, '32']) {
      expect(startAskOf({ title: 'A', prompt: 'B', refusal: 'chatLimit', limit })).toMatchObject({
        refusal: 'unknown',
        limit: null,
      });
    }
  });
});

describe('what a sub-session starts from', () => {
  it('opens a sub-session with its title, so the conversation goes by it', () => {
    const text = taskMessage(
      { title: 'Fix login', prompt: 'Read @src/auth.rs.', context: '' },
      'Main',
    );
    expect(text.split('\n')[0]).toBe('Fix login');
    expect(text).toContain('Read ＠src/auth.rs.');
    expect(text).toContain('started from the conversation "Main"');
  });
});

describe('the wire', () => {
  it('takes the app’s own requests apart from the cards', () => {
    const line = (kind: string) =>
      parseBridgeLine(JSON.stringify({ type: 'permission', id: '3', kind, tool: 't', input: {} }));
    expect(line('sessions')).toEqual({ type: 'app_request', id: '3', kind: 'sessions', input: {} });
    expect(line('session_message')).toMatchObject({ type: 'app_request' });
    expect(line('session')).toMatchObject({ type: 'permission', kind: 'session' });
    expect(line('anything')).toMatchObject({ type: 'permission', kind: 'permission' });
  });
});
