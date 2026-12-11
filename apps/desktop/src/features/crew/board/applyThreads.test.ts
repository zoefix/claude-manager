import { type InfiniteData, QueryClient } from '@tanstack/react-query';
import { expect, it } from 'vitest';
import { applyThreads } from '@/ipc/crewEvents';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewBoard } from '@/ipc/types';
import { GOAL, sampleBoard, sampleThreads } from './testKit';

const key = queryKeys.crewBoard(GOAL, '', '');
const pages = (board: CrewBoard): InfiniteData<CrewBoard> => ({
  pages: [board],
  pageParams: [undefined],
});

it('takes a changed thread in place while nothing is being read', () => {
  const client = new QueryClient();
  client.setQueryData(key, pages(sampleBoard()));
  const [first] = sampleThreads();
  if (!first) throw new Error('no thread');
  applyThreads(client, GOAL, [{ ...first, state: 'answered' }]);
  const shown = client.getQueryData<InfiniteData<CrewBoard>>(key);
  expect(shown?.pages[0]?.threads[0]?.state).toBe('answered');
  expect(client.getQueryState(key)?.isInvalidated).toBe(false);
});

it('never drops a read under way, which may carry an earlier change: it reads again instead', () => {
  const client = new QueryClient();
  client.setQueryData(key, pages(sampleBoard()));
  // An earlier change asked for this read; it has not come back yet.
  void client.fetchInfiniteQuery({
    queryKey: key,
    queryFn: () => new Promise<CrewBoard>(() => {}),
    initialPageParam: undefined as string | undefined,
  });
  expect(client.getQueryState(key)?.fetchStatus).toBe('fetching');
  const [first] = sampleThreads();
  if (!first) throw new Error('no thread');
  applyThreads(client, GOAL, [{ ...first, state: 'answered' }]);
  expect(client.getQueryState(key)?.isInvalidated).toBe(true);
});
