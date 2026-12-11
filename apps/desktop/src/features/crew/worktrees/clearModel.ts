import type { CrewClearedWorktrees, CrewKeptWorktree, CrewWorktreeStays } from '@/ipc/types';

/** Said in this order, the ones the person can act on first. */
const ORDER: readonly CrewWorktreeStays[] = [
  'uncommitted',
  'unmerged',
  'in_use',
  'kept',
  'keeps_merged',
  'other',
];

export interface StayGroup {
  why: CrewWorktreeStays;
  count: number;
  /** For `other`: each with what the daemon said. */
  items: readonly CrewKeptWorktree[];
}

/** What stayed, a line per reason; `other` keeps its items, whose words differ. */
export function stayGroups(result: CrewClearedWorktrees): StayGroup[] {
  const groups = ORDER.map((why) => {
    const items = result.kept.filter((each) => each.why === why);
    return { why, count: items.length, items: why === 'other' ? items : [] };
  }).filter((group) => group.count > 0);
  // Past the ones listed, the rest are counted as said elsewhere.
  const unlisted = result.keptTotal - result.kept.length;
  const other = groups.find((group) => group.why === 'other');
  if (unlisted > 0 && other) other.count += unlisted;
  else if (unlisted > 0) groups.push({ why: 'other', count: unlisted, items: [] });
  return groups;
}
