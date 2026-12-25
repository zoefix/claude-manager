import { describe, expect, it } from 'vitest';
import type { ChatItem } from '../chatModel';
import { nextTurnAfter, turnStartAt } from './nextTurn';

const message = (id: string, ref?: string): ChatItem => ({
  kind: 'user',
  id,
  text: `say ${id}`,
  images: [],
  ...(ref ? { ref } : {}),
});
const reply = (id: string): ChatItem => ({ kind: 'assistant', id, text: id });
const yes = (id: string, ref?: string): ChatItem => ({
  kind: 'notice',
  id,
  code: 'codex_plan_go_ahead',
  detail: '',
  ...(ref ? { params: { ref } } : {}),
});

describe('a turn', () => {
  it('begins with a message, or with the yes to a plan, which has no words', () => {
    expect(turnStartAt(message('a', 'r1'))).toEqual({
      id: 'a',
      opening: 'message',
      ref: 'r1',
      text: 'say a',
    });
    expect(turnStartAt(yes('y', 'r2'))).toEqual({ id: 'y', opening: 'plan', ref: 'r2', text: '' });
  });

  it('begins with nothing else, nor with a yes put into one that ran', () => {
    expect(turnStartAt(reply('b'))).toBeNull();
    expect(turnStartAt(yes('y'))).toBeNull();
    expect(turnStartAt(undefined)).toBeNull();
    const other: ChatItem = {
      kind: 'notice',
      id: 'n',
      code: 'codex_retrying',
      detail: '',
      params: { ref: 'r1' },
    };
    expect(turnStartAt(other)).toBeNull();
  });
});

describe('the turn after a row', () => {
  const items = [
    message('a', 'r1'),
    reply('plan'),
    yes('y', 'r2'),
    reply('b'),
    yes('put in'),
    message('steered'),
    reply('c'),
  ];

  it('is the first that begins below it', () => {
    expect(nextTurnAfter(items, 'plan')).toMatchObject({ id: 'y', ref: 'r2' });
    expect(nextTurnAfter(items, 'y')).toMatchObject({ id: 'steered', ref: undefined });
    expect(nextTurnAfter(items, 'b')).toMatchObject({ id: 'steered', ref: undefined });
  });

  it('is none after the last, and none after a row that is not there', () => {
    expect(nextTurnAfter(items, 'c')).toBeNull();
    expect(nextTurnAfter(items, 'gone')).toBeNull();
  });
});
