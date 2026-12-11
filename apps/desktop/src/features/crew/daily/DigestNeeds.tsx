import type { TFunction } from 'i18next';
import { ChevronRight } from 'lucide-react';
import { useId } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewInboxItem, CrewProject } from '@/ipc/types';
import { takeInProblem } from '../model/handIn';
import type { TrayEntry } from '../model/inbox';
import { oneLine, taskLine, type WordContext } from '../model/taskWords';
import { useTray } from '../rail/inbox/useTray';
import { useWhen } from '../useWhen';
import { useWordContext } from '../useWordContext';
import styles from './Daily.module.css';
import { inboxWords } from './inboxWords';

/** Where a thing is answered; without a goal, on the lineup. */
export type Place = Pick<CrewInboxItem, 'goal' | 'task'> & {
  /** A thread of the board passed to the person. */
  thread?: string | undefined;
};

interface Words {
  title: string;
  about: (string | undefined)[];
  place: Place;
}

/** A task with nothing else said of it says its own line. */
function wordsOf(entry: TrayEntry, context: WordContext, t: TFunction): Words {
  if (entry.kind === 'item') {
    const { item } = entry;
    return {
      title: inboxWords(t, item),
      about: [item.title, item.detail ?? item.text],
      place: item.kind === 'thread' ? { goal: item.goal, thread: item.id } : item,
    };
  }
  const { task } = entry;
  return {
    title: taskLine(task, context, t, true).text,
    about: [task.title, oneLine(takeInProblem(task))],
    place: { goal: task.goal, task: task.id },
  };
}

/** What waits for the person right now, as the tray lists it, each leading to where it is answered. */
export function DigestNeeds({
  project,
  now,
  onOpen,
}: {
  project: CrewProject;
  now: number;
  onOpen: (place: Place) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const titleId = useId();
  const { entries } = useTray(project.id);
  const context = useWordContext(project);
  if (entries.length === 0) return null;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {t('crewPanels.daily.needs')}
        <span className={styles.count}>{entries.length}</span>
      </h3>
      <ul className={styles.list} data-needs>
        {entries.map((entry) => {
          const words = wordsOf(entry, context, t);
          const about = words.about.filter(Boolean).join(' · ');
          return (
            <li key={entry.key}>
              <Button className={styles.entry} onPress={() => onOpen(words.place)}>
                <span className={styles.entryText}>
                  <span className={styles.entryTitle}>{words.title}</span>
                  {about && <span className={styles.entryDetail}>{about}</span>}
                </span>
                <span className={styles.time}>{when.ago(entry.at, now)}</span>
                <ChevronRight className={styles.chevron} aria-hidden="true" />
              </Button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
