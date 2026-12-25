import { describe, expect, it } from 'vitest';
import { oneAtATime } from './oneAtATime';

/** Work that ends when the test says so. */
function held() {
  const begun: string[] = [];
  const ends = new Map<string, () => void>();
  const work = (name: string) => () =>
    new Promise<string>((resolve) => {
      begun.push(name);
      ends.set(name, () => resolve(name));
    });
  const settle = () => new Promise((resolve) => setTimeout(resolve));
  const end = async (name: string) => {
    ends.get(name)?.();
    await settle();
  };
  return { begun, work, settle, end };
}

describe('one at a time', () => {
  it('waits for what came before by the same key, and for no other', async () => {
    const { begun, work, settle, end } = held();
    const inTurn = oneAtATime<object>();
    const [one, other] = [{}, {}];
    const first = inTurn(one, work('first'));
    const second = inTurn(one, work('second'));
    void inTurn(other, work('elsewhere'));
    await settle();
    expect(begun).toEqual(['first', 'elsewhere']);
    await end('first');
    expect(begun).toEqual(['first', 'elsewhere', 'second']);
    await end('second');
    await expect(Promise.all([first, second])).resolves.toEqual(['first', 'second']);
  });

  it('goes on after one that failed, which hears of it', async () => {
    const inTurn = oneAtATime<object>();
    const key = {};
    const failed = inTurn(key, () => Promise.reject(new Error('no')));
    const next = inTurn(key, async () => 'done');
    await expect(failed).rejects.toThrow('no');
    await expect(next).resolves.toBe('done');
  });
});
