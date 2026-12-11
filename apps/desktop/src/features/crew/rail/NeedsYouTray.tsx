import { ListChecks } from 'lucide-react';
import { useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { waitsForApproval } from '../model/approval';
import { pickableOf, type TrayEntry } from '../model/inbox';
import { markOf } from '../model/selection';
import { useScrollEdges } from '../ui/scrollEdges';
import { PickAll } from './GroupHead';
import type { CardSetting } from './inbox/cardSetting';
import { InboxCard } from './inbox/InboxCard';
import styles from './NeedsYouTray.module.css';
import { RailTaskRow } from './RailTaskRow';

/**
 * 「等你決定」: everything of the project that waits for the person, pinned above the groups so
 * it never scrolls out of sight and never folds away; it is gone once nothing waits. A thing with
 * its own answer is a card, a task with nothing else said of it its row. Commands waiting for an
 * OK may be picked as rows are, and with two or more a press picks them all to decide at once.
 */
export function NeedsYouTray({
  entries,
  setting,
}: {
  entries: readonly TrayEntry[];
  setting: CardSetting;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { selection } = setting;
  const motion = useListMotion(entries, (entry) => entry.key);
  const edges = useScrollEdges('y');
  const name = t('crewRail.groups.you');
  const tray = useRef<HTMLElement>(null);
  const picked = entries.map((entry) => ({ entry, task: pickableOf(entry) }));
  const rows = picked.flatMap(({ task }) => (task ? [task.id] : []));
  const approvals = picked.flatMap(({ entry, task }) =>
    entry.kind === 'item' && task && waitsForApproval(task) ? [task.id] : [],
  );
  const decideTogether = () => {
    selection.setMany(approvals, true);
    // The press goes as picking starts: the keyboard goes on to the yes, which shows them first.
    requestAnimationFrame(() =>
      tray.current
        ?.closest('aside')
        ?.querySelector<HTMLElement>('[data-approvals] [data-approve]')
        ?.focus(),
    );
  };
  return (
    <Collapse isOpen={entries.length > 0} className={styles.box}>
      <section
        ref={tray}
        className={styles.tray}
        aria-label={t('crewRail.tray.label', { group: name, count: entries.length })}
      >
        <div className={styles.head}>
          {selection.isOn && rows.length > 0 && (
            <PickAll
              className={styles.check}
              check={{
                label: t('crewRail.select.group', { group: name }),
                mark: markOf(rows, selection.ids),
                onChange: (isSelected) => selection.setMany(rows, isSelected),
              }}
            />
          )}
          <h3 className={styles.title}>
            <span className={styles.dot} aria-hidden="true" />
            {name}
            <span className={styles.count}>{format.number(entries.length)}</span>
          </h3>
          {!selection.isOn && approvals.length > 1 && (
            <Button className={styles.together} onPress={decideTogether}>
              <ListChecks aria-hidden="true" />
              {t('crewRail.approvals.pickAll', { count: approvals.length })}
            </Button>
          )}
        </div>
        <ul ref={edges} className={styles.list} {...motion.listProps}>
          {motion.entries.map((entry) => {
            const one = entry.item;
            return (
              <li key={entry.key} {...motion.rowProps(entry)} data-card-entry={one.kind}>
                {one.kind === 'task' ? (
                  <RailTaskRow task={one.task} setting={setting} isOnCard />
                ) : (
                  <InboxCard item={one.item} task={one.task} setting={setting} />
                )}
              </li>
            );
          })}
        </ul>
      </section>
    </Collapse>
  );
}
