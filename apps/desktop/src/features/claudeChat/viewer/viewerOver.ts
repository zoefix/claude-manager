// What a conversation that is over leaves to read. The daemon settles it as it ends, but what it
// last said may never have come (the watch went with the account, or the connection did): nothing
// goes on running, waiting or streaming here, and what came before the items held is out of reach
// until the conversation goes on, but with an agent whose past can be read at any time.
import type { ChatDesktop, ChatItem, DesktopTask } from '@/gen/proto';
import { desktopTasks } from './toDesktopState';
import { unanswered } from './unanswered';
import type { ChatViewer } from './viewerTypes';

/** As the daemon settles what a conversation's end finds open. */
function settled(item: ChatItem): ChatItem {
  const { body } = item;
  switch (body.kind) {
    case 'tool':
      return body.state === 'running' ? { ...item, body: { ...body, state: 'error' } } : item;
    case 'card':
      return body.state.state === 'pending' ? { ...item, body: unanswered(body) } : item;
    case 'assistant':
    case 'thinking':
      return body.isStreaming ? { ...item, body: { ...body, isStreaming: false } } : item;
    default:
      return item;
  }
}

function withoutRunning(desktop: ChatDesktop | null, now: number): ChatDesktop | null {
  const tasks = desktopTasks(desktop);
  if (!desktop || !tasks.some((task) => task.state === 'running')) return desktop;
  const stopped = (task: DesktopTask): DesktopTask =>
    task.state === 'running'
      ? {
          ...task,
          state: 'stopped',
          endedAt: task.endedAt ?? new Date(now).toISOString(),
          isStopping: false,
        }
      : task;
  return { ...desktop, tasks: tasks.map(stopped) };
}

/** With nothing in it that goes on, as of `now` (epoch milliseconds). */
export function settleViewer(viewer: ChatViewer, now: number): ChatViewer {
  const entries = viewer.entries.map((entry) => {
    const item = settled(entry.item);
    return item === entry.item ? entry : { ...entry, item };
  });
  return {
    ...viewer,
    status: { ...viewer.status, isLive: false },
    entries,
    desktop: withoutRunning(viewer.desktop, now),
  };
}

/** The viewer once its conversation is over. `isReadOn`: what came before can still be asked for. */
export function endViewer(viewer: ChatViewer, now: number, isReadOn = false): ChatViewer {
  return {
    ...settleViewer(viewer, now),
    loadingEarlier: null,
    isEarlierFailed: false,
    pastProblem: viewer.earlier === null || isReadOn ? null : 'ended',
    isOpening: false,
    isReopening: false,
  };
}
