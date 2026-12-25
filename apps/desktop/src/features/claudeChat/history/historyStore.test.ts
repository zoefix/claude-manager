import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import type { HistoryItem, SessionSummary } from './historyProtocol';
import {
  abandonHistoryRequests,
  answerPreview,
  beginHistoryRequest,
  beginImageRequest,
  dropRequest,
  forgetHistory,
  NO_HISTORY,
  type PreviewAnswer,
  receiveHistory,
  stopWith,
  useHistoryStore,
} from './historyStore';

const TAB = 'tab';
const SESSION: SessionSummary = {
  id: '11111111-2222-4333-8444-555555555555',
  title: 'Title',
  prompt: 'First',
  updatedAt: 1,
};
const USER: HistoryItem = { k: 'user', text: 'hi', images: 0, ref: null };

const history = () => useHistoryStore.getState().tabs[TAB] ?? NO_HISTORY;

function startPreview(): string {
  const requestId = beginHistoryRequest(TAB, 'preview');
  useHistoryStore.getState().update(TAB, (current) => ({
    ...current,
    preview: { session: SESSION, requestId, state: 'loading', items: [], isPartial: false },
  }));
  return requestId;
}

beforeEach(() => {
  vi.useFakeTimers();
  showChat(TAB);
});

afterEach(() => {
  forgetHistory(TAB);
  useChatStore.getState().remove(TAB);
  vi.useRealTimers();
});

describe('the list', () => {
  it('fills in, newest first', () => {
    const requestId = beginHistoryRequest(TAB, 'list');
    const older = { ...SESSION, id: 'older', updatedAt: 1 };
    const newer = { ...SESSION, id: 'newer', updatedAt: 2 };
    receiveHistory(TAB, {
      type: 'history_list',
      requestId,
      sessions: [older, newer],
      isPartial: true,
    });
    expect(history().sessions.map((item) => item.id)).toEqual(['newer', 'older']);
    expect(history()).toMatchObject({ listState: 'ready', isListPartial: true });
  });

  it('fails when nothing is known, and keeps showing what is', () => {
    receiveHistory(TAB, { type: 'history_failed', requestId: beginHistoryRequest(TAB, 'list') });
    expect(history().listState).toBe('failed');
    const requestId = beginHistoryRequest(TAB, 'list');
    receiveHistory(TAB, {
      type: 'history_list',
      requestId,
      sessions: [SESSION],
      isPartial: false,
    });
    receiveHistory(TAB, { type: 'history_failed', requestId: beginHistoryRequest(TAB, 'list') });
    expect(history()).toMatchObject({ listState: 'ready', sessions: [SESSION] });
  });

  it('gives up on a bridge that went quiet', () => {
    beginHistoryRequest(TAB, 'list');
    vi.advanceTimersByTime(30_000);
    expect(history().listState).toBe('failed');
  });
});

describe('a preview', () => {
  it('assembles its chunks', () => {
    const requestId = startPreview();
    receiveHistory(TAB, { type: 'history_chunk', requestId, items: [USER] });
    receiveHistory(TAB, { type: 'history_chunk', requestId, items: [{ k: 'text', text: 'yo' }] });
    expect(history().preview?.state).toBe('loading');
    receiveHistory(TAB, { type: 'history_end', requestId, chunks: 2, isPartial: false });
    expect(history().preview).toMatchObject({ state: 'ready', isPartial: false });
    expect(history().preview?.items.map((item) => item.kind)).toEqual(['user', 'assistant']);
  });

  it('counts itself partial when a chunk went missing on the way', () => {
    const requestId = startPreview();
    receiveHistory(TAB, { type: 'history_chunk', requestId, items: [USER] });
    receiveHistory(TAB, { type: 'history_end', requestId, chunks: 2, isPartial: false });
    expect(history().preview?.isPartial).toBe(true);
  });

  it('ignores answers to the one it replaced', () => {
    const stale = startPreview();
    const current = startPreview();
    receiveHistory(TAB, { type: 'history_chunk', requestId: stale, items: [USER] });
    receiveHistory(TAB, { type: 'history_end', requestId: stale, chunks: 1, isPartial: false });
    expect(history().preview).toMatchObject({ requestId: current, state: 'loading', items: [] });
  });

  it('ignores an answer for another tab', () => {
    const requestId = startPreview();
    receiveHistory('other', { type: 'history_end', requestId, chunks: 0, isPartial: false });
    expect(history().preview?.state).toBe('loading');
  });

  it('fails when the bridge says so, when it goes quiet, and when it ends', () => {
    receiveHistory(TAB, { type: 'history_failed', requestId: startPreview() });
    expect(history().preview?.state).toBe('failed');
    startPreview();
    vi.advanceTimersByTime(30_000);
    expect(history().preview?.state).toBe('failed');
    startPreview();
    abandonHistoryRequests(TAB);
    expect(history().preview?.state).toBe('failed');
  });
});

describe('a preview that no bridge reads', () => {
  const READ: PreviewAnswer = {
    state: 'ready',
    items: [{ kind: 'user', id: 'u1', text: 'hi', images: [] }],
    isPartial: false,
  };

  it('is as it came, and only where it is still waited for', () => {
    const stale = startPreview();
    const current = startPreview();
    answerPreview(stale, READ);
    expect(history().preview).toMatchObject({ requestId: current, state: 'loading', items: [] });
    answerPreview(current, READ);
    expect(history().preview).toEqual({ session: SESSION, requestId: current, ...READ });
    answerPreview(current, { state: 'failed', items: [], isPartial: false });
    expect(history().preview?.state).toBe('ready');
  });

  it.each<[string, (requestId: string) => void]>([
    ['it came', (requestId) => answerPreview(requestId, READ)],
    ['nobody waits for it any more', (requestId) => dropRequest(requestId)],
    ['it took too long', () => vi.advanceTimersByTime(30_000)],
    ['the conversation of the tab ended', () => abandonHistoryRequests(TAB)],
  ])('ends what is under way for it once %s, and once only', (_why, end) => {
    const stop = vi.fn();
    const requestId = startPreview();
    stopWith(requestId, stop);
    expect(stop).not.toHaveBeenCalled();
    end(requestId);
    expect(stop).toHaveBeenCalledTimes(1);
    dropRequest(requestId);
    vi.advanceTimersByTime(30_000);
    expect(stop).toHaveBeenCalledTimes(1);
  });

  it('ends at once what is begun for one that nobody waits for', () => {
    const requestId = startPreview();
    dropRequest(requestId);
    expect(history().preview?.state).toBe('loading');
    const stop = vi.fn();
    stopWith(requestId, stop);
    expect(stop).toHaveBeenCalledTimes(1);
  });
});

describe('an image', () => {
  it('is put back together from its chunks', async () => {
    const done = vi.fn();
    const requestId = beginImageRequest(TAB, done);
    receiveHistory(TAB, { type: 'history_image_chunk', requestId, data: 'QU' });
    receiveHistory(TAB, { type: 'history_image_chunk', requestId, data: 'JD' });
    receiveHistory(TAB, {
      type: 'history_image_end',
      requestId,
      chunks: 2,
      mediaType: 'image/png',
    });
    const blob: Blob = done.mock.calls[0]?.[0];
    expect(blob.type).toBe('image/png');
    expect(blob.size).toBe(3);
  });

  it.each([
    ['a chunk went missing', ['QUJD'], 2],
    ['the data is not base64', ['not base64!'], 1],
  ])('comes to nothing when %s', (_why, parts, chunks) => {
    const done = vi.fn();
    const requestId = beginImageRequest(TAB, done);
    for (const data of parts) receiveHistory(TAB, { type: 'history_image_chunk', requestId, data });
    receiveHistory(TAB, { type: 'history_image_end', requestId, chunks, mediaType: 'image/png' });
    expect(done).toHaveBeenCalledWith(null);
  });

  it('stops at a size no real image reaches', () => {
    const done = vi.fn();
    const requestId = beginImageRequest(TAB, done);
    const data = 'A'.repeat(1024 * 1024);
    for (let index = 0; index < 17; index += 1) {
      receiveHistory(TAB, { type: 'history_image_chunk', requestId, data });
    }
    expect(done).toHaveBeenCalledTimes(1);
    expect(done).toHaveBeenCalledWith(null);
  });

  it('comes to nothing when the bridge fails, goes quiet or ends', () => {
    for (const end of [
      (requestId: string) => receiveHistory(TAB, { type: 'history_failed', requestId }),
      () => vi.advanceTimersByTime(30_000),
      () => abandonHistoryRequests(TAB),
    ]) {
      const done = vi.fn();
      end(beginImageRequest(TAB, done));
      expect(done).toHaveBeenCalledWith(null);
    }
  });
});
