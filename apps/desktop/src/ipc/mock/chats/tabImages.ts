// The pictures a chat tab's messages carry in the preview: `chat.addImage` takes one whole or in
// parts, a `send` names it, and `chat.image` gives the original back.
import type {
  AddChatImage,
  ChatImage,
  ChatImageAdded,
  ChatImageChunk,
  ImageType,
} from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import { imageType } from '../chatHostLimits';

interface Kept {
  image: ChatImage;
  /** The decoded bytes so far, as a binary string. */
  bytes: string;
  total: number;
}

/** The bytes of base64 `data`, as a binary string. */
export function decoded(data: string): string {
  try {
    return atob(data);
  } catch {
    throw new DaemonError(apiError('invalid_request', 'not base64'));
  }
}

export class TabImages {
  private readonly kept = new Map<string, Kept>();

  add({ data, upload, total }: AddChatImage): ChatImageAdded {
    const part = decoded(data);
    const earlier = upload ? this.kept.get(upload) : undefined;
    if (upload && !earlier) throw new DaemonError(apiError('not_found', 'no such upload'));
    if (!earlier) {
      const mediaType = imageType(data) as ImageType | null;
      if (!mediaType) throw new DaemonError(apiError('invalid_request', 'not a picture'));
      const id = crypto.randomUUID();
      const whole = total ?? part.length;
      this.kept.set(id, { image: { id, mediaType, bytes: whole }, bytes: part, total: whole });
      return this.added(id);
    }
    earlier.bytes += part;
    return this.added(earlier.image.id);
  }

  /** The images a message names, as its item shows them. */
  take(ids: readonly string[]): ChatImage[] {
    return ids.flatMap((id) => {
      const kept = this.kept.get(id);
      return kept && kept.bytes.length >= kept.total ? [kept.image] : [];
    });
  }

  has(id: string): boolean {
    return this.kept.has(id);
  }

  read(id: string): ChatImageChunk {
    const kept = this.kept.get(id);
    if (!kept) throw new DaemonError(apiError('not_found', 'no such image', { what: 'image' }));
    return { mediaType: kept.image.mediaType, data: btoa(kept.bytes) };
  }

  private added(id: string): ChatImageAdded {
    const kept = this.kept.get(id) as Kept;
    const isWhole = kept.bytes.length >= kept.total;
    return { id, image: kept.image, ...(isWhole ? {} : { next: kept.bytes.length }) };
  }
}
