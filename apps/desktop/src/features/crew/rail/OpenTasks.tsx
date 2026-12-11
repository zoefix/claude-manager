import { ChevronRight } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewTask } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { agentsOf } from '../agents/fields';
import { isTrouble, type RailGroup, type SharedRow, type StatusGroupId } from '../model/rail';
import type { RailEntry } from '../model/railList';
import { markOf } from '../model/selection';
import { waitWords } from '../model/taskWords';
import { MemberAvatar } from '../people/MemberAvatar';
import { TaskFace } from '../people/TaskFace';
import { WorkerFace } from '../people/WorkerFace';
import { GroupHead, type HeadTone, PickAll } from './GroupHead';
import styles from './OpenTasks.module.css';
import { RailTaskRow, type RowSetting } from './RailTaskRow';
import { StartAnyway } from './StartAnyway';

const TONE: Readonly<Record<Exclude<StatusGroupId, 'stopped'>, HeadTone>> = {
  working: 'live',
  verify: 'ok',
  asking: 'lead',
  waiting: 'quiet',
};

type Entry<K extends RailEntry['kind']> = Extract<RailEntry, { kind: K }>;

/**
 * The folding groups as one list: a task that moves to another group slides there instead of
 * going here and coming there. Tasks that wait for the same thing share a row, which opens to
 * each of them.
 */
export function OpenTasks({
  entries,
  setting,
  onToggleGroup,
  onToggleFold,
  onMore,
}: {
  entries: readonly RailEntry[];
  setting: RowSetting;
  onToggleGroup: (group: RailGroup) => void;
  onToggleFold: (key: string) => void;
  /** Draws more of a group; answers the key of the first row it adds. */
  onMore: (group: string) => string | undefined;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { project, context, selection } = setting;
  const motion = useListMotion(entries, (entry) => entry.key);
  const list = useRef<HTMLUListElement>(null);
  // The keyboard goes on to the first of the rows that were asked for.
  const [focusOn, setFocusOn] = useState<string | null>(null);
  useEffect(() => {
    if (focusOn === null) return;
    const row = [...(list.current?.querySelectorAll<HTMLElement>('[data-entry]') ?? [])].find(
      (each) => each.dataset.entry === focusOn,
    );
    row?.querySelector<HTMLElement>('[data-task-open], [data-fold-open]')?.focus();
    setFocusOn(null);
  }, [focusOn]);

  const head = ({ group, isOpen }: Entry<'head'>): ReactNode => {
    const name = group.by === 'status' ? t(`crewRail.groups.${group.status}`) : group.name;
    const ids = group.tasks.map((task) => task.id);
    const stopped =
      group.by === 'member' ? group.tasks.filter((task) => task.state === 'stopped').length : 0;
    const [first] = group.tasks;
    const agents = group.tasks.reduce((sum, task) => sum + (agentsOf(task)?.running ?? 0), 0);
    const tone: HeadTone =
      group.by !== 'status'
        ? 'quiet'
        : group.status === 'stopped'
          ? group.tasks.some(isTrouble)
            ? 'danger'
            : 'quiet'
          : TONE[group.status];
    return (
      <GroupHead
        id={group.key}
        name={name}
        label={[
          stopped > 0
            ? t('crewRail.group.labelStopped', {
                group: name,
                count: group.tasks.length,
                stopped,
              })
            : t('crewRail.group.label', { group: name, count: group.tasks.length }),
          agents > 0 ? t('crew.agents.running', { count: agents }) : null,
        ]
          .filter(Boolean)
          .join(t('common.listSeparator'))}
        count={format.number(group.tasks.length)}
        isOpen={isOpen}
        tone={tone}
        face={
          group.by !== 'member' ? undefined : group.member ? (
            <MemberAvatar
              project={project.id}
              member={group.member}
              size={18}
              className={styles.face}
            />
          ) : (
            first && (
              <WorkerFace
                worker={first.worker}
                name={first.workerName}
                size={18}
                className={styles.face}
              />
            )
          )
        }
        aside={stopped > 0 ? t('crewRail.group.stopped', { count: stopped }) : undefined}
        note={
          agents > 0 ? t('crew.agents.groupAside', { count: format.number(agents) }) : undefined
        }
        check={
          selection.isOn
            ? {
                label: t('crewRail.select.group', { group: name }),
                mark: markOf(ids, selection.ids),
                onChange: (isSelected) => selection.setMany(ids, isSelected),
              }
            : undefined
        }
        onToggle={() => onToggleGroup(group)}
      />
    );
  };

  /** What a shared row says: what its tasks wait for, or that they compare one spec. */
  const sharedWords = (row: SharedRow, first: CrewTask) => {
    if (row.kind === 'variants') {
      const of = first.variant?.of ?? row.tasks.length;
      return {
        title: first.title,
        line:
          of > row.tasks.length
            ? t('crewRail.variants.some', { count: row.tasks.length, of })
            : t('crewRail.variants.all', { count: of }),
      };
    }
    const soonest = row.tasks.flatMap((task) => task.wait?.eta ?? []).toSorted()[0];
    const line = waitWords(first, context, t);
    return {
      title: t('crew.rail.fold', { count: row.tasks.length }),
      line:
        soonest === undefined
          ? line
          : `${line} · ${t('crewRail.wait.soonest', { time: context.clock(soonest) })}`,
    };
  };

  const fold = ({ fold: row, isOpen }: Entry<'fold'>): ReactNode => {
    const [first] = row.tasks;
    if (!first) return null;
    const ids = row.tasks.map((task) => task.id);
    const { title, line } = sharedWords(row, first);
    return (
      <>
        <div className={styles.foldRow}>
          {selection.isOn && (
            <PickAll
              className={styles.foldCheck}
              check={{
                label: t('crewRail.select.fold', { count: row.tasks.length }),
                mark: markOf(ids, selection.ids),
                onChange: (isSelected) => selection.setMany(ids, isSelected),
              }}
            />
          )}
          <Button
            className={styles.fold}
            data-fold-open=""
            aria-expanded={isOpen}
            onPress={() => onToggleFold(row.key)}
          >
            <span className={styles.stack} aria-hidden="true">
              <TaskFace
                project={project.id}
                member={context.memberOf(first.member)}
                task={first}
                className={styles.stackFace}
              />
            </span>
            <span className={styles.foldWords}>
              <span className={styles.foldTitle}>{title}</span>
              <span className={styles.foldLine} title={line}>
                {line}
              </span>
            </span>
            <ChevronRight
              className={styles.chevron}
              data-open={isOpen || undefined}
              aria-hidden="true"
            />
          </Button>
        </div>
        {row.kind === 'fold' && row.reason === 'quota' && !selection.isOn && (
          <StartAnyway worker={first.worker} name={first.workerName} />
        )}
      </>
    );
  };

  const draw = (entry: RailEntry): ReactNode => {
    switch (entry.kind) {
      case 'head':
        return head(entry);
      case 'task':
        return <RailTaskRow task={entry.task} setting={setting} isNested={entry.isNested} />;
      case 'fold':
        return fold(entry);
      case 'more':
        return (
          <Button className={styles.more} onPress={() => setFocusOn(onMore(entry.group) ?? null)}>
            {t('crew.rail.more', { count: entry.left })}
          </Button>
        );
    }
  };

  if (motion.entries.length === 0) return null;
  return (
    <ul ref={list} className={styles.list} {...motion.listProps}>
      {motion.entries.map((entry) => (
        <li
          key={entry.key}
          {...motion.rowProps(entry)}
          data-entry={entry.key}
          data-group={entry.item.kind === 'head' ? entry.item.group.key : entry.item.group}
          data-head={entry.item.kind === 'head' || undefined}
          className={entry.item.kind === 'head' ? styles.headItem : undefined}
        >
          {draw(entry.item)}
        </li>
      ))}
    </ul>
  );
}
