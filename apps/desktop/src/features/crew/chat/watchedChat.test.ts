import { expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { releaseImage } from '@/features/claudeChat/kit/imageBlobs';
import { noteProvider, tabProvider } from '@/features/claudeChat/tabProvider';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import { putDaemonChat } from '@/features/claudeChat/viewer/daemonStore';
import { chatRef } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { INITIAL_VIEW, noteSentImage } from '@/features/claudeChat/viewer/viewState';
import { holdChat, leadChatKey, taskChatKey } from './watchedChat';

vi.mock('@/features/claudeChat/kit/imageBlobs', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/kit/imageBlobs')>()),
  releaseImage: vi.fn(),
}));

it('releases a conversation’s pictures once the last view of it goes', () => {
  const key = leadChatKey('goal-1');
  const leave = [holdChat(key), holdChat(key)];
  const picture = { preview: 'blob:a', file: new Blob(['a']), ext: 'png' };
  putDaemonChat(key, createDaemonChat(chatRef(), noteSentImage(INITIAL_VIEW, 'img', picture)));
  leave[0]?.();
  expect(releaseImage).not.toHaveBeenCalled();
  leave[1]?.();
  expect(releaseImage).toHaveBeenCalledExactlyOnceWith('blob:a');
  expect(useChatStore.getState().viewers[key]).toBeUndefined();
});

it('knows whose agent a conversation is with for as long as a view shows it', () => {
  const key = taskChatKey('t00001');
  const leave = [holdChat(key), holdChat(key)];
  noteProvider(key, 'codex');
  leave[0]?.();
  expect(tabProvider(key)).toBe('codex');
  leave[1]?.();
  expect(tabProvider(key)).toBe('claude');
});
