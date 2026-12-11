// Where a goal's branch starts (docs/crew.md〈git〉): the branch its folder is on when its first
// task starts, or a local branch chosen for it, until that task makes the goal's branch.
import { ChevronDown, GitBranch } from 'lucide-react';
import { useState } from 'react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewBranches } from '@/ipc/crewQueries';
import type { CrewGoal } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { Menu, MenuItem } from '@/ui/Menu';
import { Select, SelectItem } from '@/ui/Select';
import { useGoalChange } from '../crewMutations';
import { useRefusal } from '../useRefusal';
import styles from './GoalBase.module.css';

/** No branch chosen: the folder's own. No branch name holds a colon. */
const FOLDERS = 'folder:current';

/** The folder's current branch, and the local branches with the one chosen among them. */
function useChoices(
  project: string,
  folder: string | null,
  chosen: string | null,
  isWanted: boolean,
) {
  const { data } = useCrewBranches(project, folder, isWanted);
  const branches = data?.branches ?? [];
  // One chosen that the repository no longer lists still shows as chosen.
  const listed = chosen && !branches.includes(chosen) ? [chosen, ...branches] : branches;
  return { current: data?.current, listed };
}

/** What a new goal of `project` starts from; null is the folder's branch. */
export function BasePicker({
  project,
  value,
  onChange,
}: {
  project: string;
  value: string | null;
  onChange: (base: string | null) => void;
}) {
  const { t } = useTranslation();
  const { current, listed } = useChoices(project, null, value, true);
  return (
    <div className={styles.picker}>
      <span className={styles.lead} aria-hidden="true">
        <GitBranch size={13} strokeWidth={1.8} />
        {t('crew.base.startsFrom')}
      </span>
      <Select<string>
        aria-label={t('crew.base.label')}
        value={value ?? FOLDERS}
        onChange={(next) => onChange(next === FOLDERS ? null : next)}
        width="auto"
        className={styles.select}
      >
        <SelectItem id={FOLDERS} textValue={t('crew.base.folders')} detail={current}>
          {t('crew.base.folders')}
        </SelectItem>
        {listed.map((branch) => (
          <SelectItem key={branch} id={branch}>
            {branch}
          </SelectItem>
        ))}
      </Select>
    </div>
  );
}

/**
 * The goal's branch in its head: where it starts, chosen from a menu until its first task makes
 * the branch; after that, where it started and lands.
 */
export function GoalBranch({ goal, className }: { goal: CrewGoal; className?: string }) {
  const { t } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  const update = useGoalChange('crew.updateGoal');
  const refuse = useRefusal();
  const chosen = goal.workBranch ?? null;
  const { current, listed } = useChoices(goal.project, goal.folder, chosen, isOpen);
  if (goal.branch !== undefined) {
    if (!chosen) return null;
    return (
      <span
        className={classNames(styles.chip, className)}
        data-made
        title={t('crew.base.madeFrom', { branch: chosen })}
      >
        <GitBranch size={14} strokeWidth={1.7} aria-hidden="true" />
        <span className={styles.name}>{chosen}</span>
      </span>
    );
  }
  const shown = chosen ?? t('crew.base.folders');
  const choose = (base: string | null) => {
    if (base === chosen) return;
    update.mutate({ goal: goal.id, base: base ?? '' }, { onError: refuse });
  };
  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={setOpen}>
      <Button
        className={classNames(styles.chip, className)}
        aria-label={t('crew.base.change', { branch: shown })}
        isDisabled={update.isPending}
      >
        <GitBranch size={14} strokeWidth={1.7} aria-hidden="true" />
        <span className={styles.name}>{shown}</span>
        <ChevronDown size={12} strokeWidth={2} aria-hidden="true" className={styles.chevron} />
      </Button>
      <Menu
        aria-label={t('crew.base.label')}
        placement="bottom end"
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[chosen ?? FOLDERS]}
        onSelectionChange={(keys) => {
          if (keys === 'all') return;
          const [key] = keys;
          if (key !== undefined) choose(key === FOLDERS ? null : String(key));
        }}
      >
        <MenuItem id={FOLDERS} textValue={t('crew.base.folders')} detail={current}>
          {t('crew.base.folders')}
        </MenuItem>
        {listed.map((branch) => (
          <MenuItem key={branch} id={branch}>
            {branch}
          </MenuItem>
        ))}
      </Menu>
    </MenuTrigger>
  );
}
