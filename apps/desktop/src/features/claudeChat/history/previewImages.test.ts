import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatItem, PastImage } from '../chatModel';
import { forgetHistory, NO_HISTORY, type SessionPreview, useHistoryStore } from './historyStore';
import { isPreviewImageRead, showPreviewImage } from './previewImages';

const TAB = 'tab';
const PAST = '44444444-2222-4333-8444-555555555555';
const OTHER = '55555555-2222-4333-8444-555555555555';

const picture = (id: string): PastImage => ({ id, url: null, session: PAST });
const message = (id: string, ...pictures: string[]): ChatItem => ({
  kind: 'user',
  id,
  text: 'see this',
  images: [],
  ...(pictures.length > 0 ? { pastImages: pictures.map(picture) } : {}),
});

const update = useHistoryStore.getState().update;
const items = () => useHistoryStore.getState().tabs[TAB]?.preview?.items ?? [];
const urls = () =>
  items().map((item) => (item.kind === 'user' ? item.pastImages?.map(({ url }) => url) : null));

function look(requestId: string, change: Partial<SessionPreview> = {}): void {
  const session = { id: PAST, title: 'Title', prompt: 'First', updatedAt: 1 };
  const shown = [message('u1', 'one', 'two'), message('u2'), message('u3', 'three')];
  const read = { session, requestId, state: 'ready', items: shown, isPartial: false } as const;
  update(TAB, (history) => ({ ...history, preview: { ...read, ...change } }));
}

beforeEach(() => {
  URL.revokeObjectURL = vi.fn();
  look('r1');
});

afterEach(() => forgetHistory(TAB));

describe('a picture of a conversation that is previewed', () => {
  it('takes its own place, and no other message is drawn again for it', () => {
    const [first, second, third] = items();
    expect(isPreviewImageRead(TAB, PAST, 'two')).toBe(false);
    expect(showPreviewImage(TAB, PAST, 'two', 'blob:two')).toBe(true);
    expect(urls()).toEqual([[null, 'blob:two'], undefined, [null]]);
    expect(isPreviewImageRead(TAB, PAST, 'two')).toBe(true);
    expect(isPreviewImageRead(TAB, PAST, 'one')).toBe(false);
    expect(items()[0]).not.toBe(first);
    expect(items()[1]).toBe(second);
    expect(items()[2]).toBe(third);
  });

  it.each<[string, () => boolean]>([
    ['it is not one of its pictures', () => showPreviewImage(TAB, PAST, 'four', 'blob:late')],
    ['another conversation is looked at', () => showPreviewImage(TAB, OTHER, 'two', 'blob:late')],
    ['it is there already', () => showPreviewImage(TAB, PAST, 'one', 'blob:late')],
    ['the tab is gone', () => showPreviewImage('gone', PAST, 'two', 'blob:late')],
  ])('is not taken in where %s', (_, show) => {
    showPreviewImage(TAB, PAST, 'one', 'blob:one');
    const before = useHistoryStore.getState().tabs;
    expect(show()).toBe(false);
    expect(useHistoryStore.getState().tabs).toBe(before);
  });

  it.each<[string, () => void]>([
    ['the person goes back', () => update(TAB, (history) => ({ ...history, preview: null }))],
    ['another one is looked at', () => look('r2', { state: 'loading', items: [] })],
    ['it is asked for again', () => look('r3', { state: 'loading', items: [] })],
    ['the tab is closed', () => forgetHistory(TAB)],
  ])('is let go once %s, and not before', (_, leave) => {
    showPreviewImage(TAB, PAST, 'one', 'blob:one');
    showPreviewImage(TAB, PAST, 'three', 'blob:three');
    update(TAB, (history) => ({ ...history, listState: 'loading' }));
    update('other', () => NO_HISTORY);
    expect(URL.revokeObjectURL).not.toHaveBeenCalled();
    leave();
    expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:one'], ['blob:three']]);
    useHistoryStore.getState().remove('other');
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(2);
  });
});
