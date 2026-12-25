// What keeps a conversation that runs nowhere from going on, as its agent has it: put away, until
// it is brought back, or gone for good.
import type { ChatViewer } from './viewerTypes';

export type PastBlock = 'archived' | 'missing';

export function pastBlockOf(viewer: Pick<ChatViewer, 'status'> | undefined): PastBlock | null {
  const why = viewer?.status.cannotResume;
  return why === 'archived' || why === 'missing' ? why : null;
}
