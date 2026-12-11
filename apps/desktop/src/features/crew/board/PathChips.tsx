import { FileCode, Folder } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewProject, CrewTask } from '@/ipc/types';
import { splitLine } from './boardModel';
import styles from './PathChips.module.css';
import { usePathOpen } from './usePathOpen';

interface Shown {
  named: string;
  name: string;
  isFolder: boolean;
}

const partsOf = (named: string) => splitLine(named).path.split('/').filter(Boolean);

/**
 * 「login.ts:42」 for `src/api/login.ts:42`, 「api/」 for a folder; the whole path in its tooltip.
 * Paths that end alike keep as many folders as tell them apart: 「src/auth/limits.rs」,
 * 「tests/auth/limits.rs」.
 */
function shownOf(named: string, all: readonly string[]): Shown {
  const { path, line } = splitLine(named);
  const isFolder = path.endsWith('/');
  const parts = partsOf(named);
  const others = all.filter((other) => other !== named).map(partsOf);
  let kept = 1;
  const tail = (of: readonly string[], count: number) => of.slice(-count).join('/');
  while (kept < parts.length && others.some((other) => tail(other, kept) === tail(parts, kept))) {
    kept += 1;
  }
  const name = parts.length > 0 ? tail(parts, kept) : path;
  return {
    named,
    name: `${name}${isFolder ? '/' : ''}${line === undefined ? '' : `:${line}`}`,
    isFolder,
  };
}

function Inside({ shown }: { shown: Shown }) {
  const Icon = shown.isFolder ? Folder : FileCode;
  return (
    <>
      <Icon className={styles.icon} aria-hidden="true" />
      <span className={styles.name} title={shown.named}>
        {shown.name}
      </span>
    </>
  );
}

function Openable({
  project,
  goal,
  task,
  shown,
}: {
  project: CrewProject;
  goal: Pick<CrewGoal, 'folder'> | undefined;
  task: CrewTask;
  shown: readonly Shown[];
}) {
  const { t } = useTranslation();
  const open = usePathOpen(project, goal, task);
  return shown.map((one) => (
    <Button
      key={one.named}
      className={styles.chip}
      data-opens=""
      aria-label={t('crew.board.paths.open', { path: one.named })}
      onPress={() => open(one.named)}
    >
      <Inside shown={one} />
    </Button>
  ));
}

/**
 * The files and folders a post names, as small chips; pressed one opens in the 改動 view of the
 * task it is about, or in the editor. Past `limit` they are counted.
 */
export function PathChips({
  project,
  goal,
  task,
  paths,
  limit = Number.POSITIVE_INFINITY,
}: {
  project: CrewProject;
  goal: Pick<CrewGoal, 'folder'> | undefined;
  /** The task whose files they are; without one they only say what they are. */
  task: CrewTask | undefined;
  paths: readonly string[];
  limit?: number;
}) {
  const { t } = useTranslation();
  if (paths.length === 0) return null;
  const shown = paths.slice(0, limit).map((named) => shownOf(named, paths));
  const rest = paths.length - shown.length;
  return (
    <span className={styles.chips}>
      {task ? (
        <Openable project={project} goal={goal} task={task} shown={shown} />
      ) : (
        shown.map((one) => (
          <span key={one.named} className={styles.chip}>
            <Inside shown={one} />
          </span>
        ))
      )}
      {rest > 0 && (
        <span className={styles.more}>{t('crew.board.paths.more', { count: rest })}</span>
      )}
    </span>
  );
}
