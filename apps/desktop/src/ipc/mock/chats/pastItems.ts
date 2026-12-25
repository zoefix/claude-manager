// What a record holds, as the items `chat.items` reads out of it.
import type { ChatImage, ChatItem, ItemBody } from '@/gen/proto';

export const said = (text: string, images: ChatImage[] = []): ItemBody => ({
  kind: 'user',
  text,
  images,
  fromQueue: false,
});
export const answered = (text: string): ItemBody => ({
  kind: 'assistant',
  text,
  isStreaming: false,
});

/** Where a record's line starts: before all that a tab adds to it. */
export const orderAt = (at: number): number => 480_000_000 + at * 1024;

/** A record's item: its id by kind and place, its order where its line starts. */
export function recorded(at: number, kind: string, body: ItemBody): ChatItem {
  return {
    id: `${kind}-${at}`,
    order: orderAt(at),
    at: new Date(Date.now() - 2 * 86_400_000 + at * 60_000).toISOString(),
    body,
  };
}
