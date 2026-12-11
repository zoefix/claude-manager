import type { UseQueryResult } from '@tanstack/react-query';
import { type ReactNode, useId, useMemo } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewClosedTitles, useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewRule, CrewRuleHit } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { commandParts } from '../task/commandText';
import { LoadProblem } from '../ui/LoadProblem';
import { useCrewNav } from '../useCrewNav';
import { useWhen } from '../useWhen';
import styles from './RulesSheet.module.css';

/** A command a rule let through, as it ran, with whatever a reader would not see named. */
function HitCommand({ command }: { command: string }) {
  const parts = useMemo(() => commandParts(command), [command]);
  return (
    <code className={styles.hitCommand}>
      {parts.map((part, index) =>
        part.isHidden ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed command.
          <mark key={index} className={styles.hidden}>
            {part.text}
          </mark>
        ) : (
          part.text
        ),
      )}
    </code>
  );
}

/** What the goal's rules let through without asking, newest first: by which task, when, by what. */
export function RuleHits({
  project,
  rules,
  query,
  onOpenTask,
}: {
  project: string;
  rules: readonly CrewRule[];
  query: UseQueryResult<CrewRuleHit[]>;
  /** Before a task opens: the sheet goes. */
  onOpenTask: () => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const go = useCrewNav();
  const titleId = useId();
  const open = useCrewOpenTasks(project);
  const hits = query.data ?? [];
  const known = new Map(open.data?.map((task) => [task.id, task.title]));
  const closed = useCrewClosedTitles(
    project,
    open.data !== undefined && hits.some((hit) => !known.has(hit.task)),
  );
  const titleOf = (task: string) => known.get(task) ?? closed.data?.get(task) ?? task;
  const kindOf = (rule: string) => rules.find((one) => one.id === rule)?.kind;
  let body: ReactNode;
  if (query.isError) {
    body = (
      <LoadProblem
        error={query.error}
        title={t('crew.rules.hitsFailed')}
        onRetry={() => void query.refetch()}
        isCompact
      />
    );
  } else if (!query.data) {
    body = (
      <div className={styles.loading}>
        <Spinner label={t('common.loading')} />
      </div>
    );
  } else if (hits.length === 0) {
    body = <p className={styles.quiet}>{t('crew.rules.noHits')}</p>;
  } else {
    body = (
      <ul className={styles.list}>
        {hits.map((hit) => {
          const kind = kindOf(hit.rule);
          return (
            <li key={`${hit.at}\u0000${hit.task}\u0000${hit.command}`} className={styles.hit}>
              <HitCommand command={hit.command} />
              <p className={styles.meta}>
                <Button
                  className={styles.taskLink}
                  onPress={() => {
                    onOpenTask();
                    go({ task: hit.task });
                  }}
                >
                  {titleOf(hit.task)}
                </Button>
                <span className={styles.dot} aria-hidden="true">
                  ·
                </span>
                <time dateTime={hit.at}>{when.clock(hit.at)}</time>
                {kind && (
                  <>
                    <span className={styles.dot} aria-hidden="true">
                      ·
                    </span>
                    <span>{t(`crew.rules.kinds.${kind}`)}</span>
                  </>
                )}
              </p>
            </li>
          );
        })}
      </ul>
    );
  }
  return (
    <section className={styles.group} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.groupTitle}>
        {t('crew.rules.recent')}
      </h3>
      {body}
    </section>
  );
}
