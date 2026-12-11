import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewDigest } from '@/ipc/crewOpsQueries';
import type { CrewDay, CrewDigest, CrewProject } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { LoadProblem } from '../ui/LoadProblem';
import { useCrewNav } from '../useCrewNav';
import { useWhen } from '../useWhen';
import styles from './Daily.module.css';
import { DigestList } from './DigestList';
import { DigestNeeds, type Place } from './DigestNeeds';
import { DigestQuota } from './DigestQuota';

interface Opening {
  onOpen: (goal: string, task?: string) => void;
  onNeed: (place: Place) => void;
}

function Figures({ digest, day }: { digest: CrewDigest; day: CrewDay }) {
  const { t } = useTranslation();
  const figures: { id: 'merged' | 'returned' | 'working' | 'waiting'; value: number }[] = [
    { id: 'merged', value: digest.merged.length },
    { id: 'returned', value: digest.returned.length },
  ];
  // Who works and who waits is about now, so only today says it.
  if (day === 'today') {
    figures.push(
      { id: 'working', value: digest.working.length },
      { id: 'waiting', value: digest.waiting.length },
    );
  }
  return (
    <dl className={styles.figures}>
      {figures.map((figure) => (
        <div key={figure.id} data-kind={figure.id} data-zero={figure.value === 0 || undefined}>
          <dt>{t(`crewPanels.daily.figure.${figure.id}`)}</dt>
          <dd>{figure.value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Day({
  project,
  digest,
  day,
  now,
  onOpen,
  onNeed,
}: { project: CrewProject; digest: CrewDigest; day: CrewDay; now: number } & Opening) {
  const { t } = useTranslation();
  const when = useWhen();
  const join = (...parts: (string | undefined)[]) => parts.filter(Boolean).join(' · ');
  const outcome = (how: CrewDigest['merged'][number]['how']) =>
    how && how !== 'merged' ? t(`crewPanels.daily.how.${how}`) : undefined;
  const isQuiet = digest.merged.length === 0 && digest.returned.length === 0;
  return (
    <>
      <Figures digest={digest} day={day} />
      {day === 'today' && <DigestNeeds project={project} now={now} onOpen={onNeed} />}
      {isQuiet && (
        <p className={styles.quiet}>
          {t(day === 'today' ? 'crewPanels.daily.quietToday' : 'crewPanels.daily.quietYesterday')}
        </p>
      )}
      <DigestList
        title={t('crewPanels.daily.figure.merged')}
        entries={digest.merged}
        detail={(entry) => join(entry.memberName, outcome(entry.how))}
        when={(entry) => when.clock(entry.at)}
        onOpen={onOpen}
      />
      <DigestList
        title={t('crewPanels.daily.figure.returned')}
        entries={digest.returned}
        detail={(entry) =>
          join(
            entry.memberName,
            outcome(entry.how),
            entry.reason && t('crewPanels.daily.reason', { reason: entry.reason }),
          )
        }
        when={(entry) => when.clock(entry.at)}
        onOpen={onOpen}
      />
      <DigestList
        title={t('crewPanels.daily.figure.working')}
        entries={digest.working}
        detail={(entry) => entry.memberName}
        when={(entry) => when.ago(entry.at, now)}
        onOpen={onOpen}
      />
      <DigestList
        title={t('crewPanels.daily.figure.waiting')}
        entries={digest.waiting}
        detail={(entry) => entry.memberName}
        when={(entry) => when.ago(entry.at, now)}
        onOpen={onOpen}
      />
      {day === 'today' && <DigestQuota quota={digest.quota} now={now} />}
    </>
  );
}

/** 今日摘要: what got done, what came back, what is under way and what waits for the person. */
export function DailySheet({ project, ...props }: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const [day, setDay] = useState<CrewDay>('today');
  const now = useNow(30_000);
  const query = useCrewDigest(project.id, day);
  const go = useCrewNav();
  const open = (goal: string, task?: string) => {
    props.onOpenChange(false);
    go({ tab: 'chat', goal, task });
  };
  const need = ({ goal, task, thread }: Place) => {
    if (goal && thread) {
      props.onOpenChange(false);
      return go({ tab: 'chat', goal, thread });
    }
    if (goal) return open(goal, task);
    // A member that cannot sign in is dealt with on its card.
    props.onOpenChange(false);
    go({ tab: 'lineup' });
  };
  return (
    <Sheet {...props} size="medium" title={t('crewPanels.daily.title')}>
      <div className={styles.page}>
        <SegmentedControl
          aria-label={t('crewPanels.daily.day')}
          segments={[
            { id: 'today', label: t('crewPanels.daily.today') },
            { id: 'yesterday', label: t('crewPanels.daily.yesterday') },
          ]}
          value={day}
          onChange={setDay}
          className={styles.days}
        />
        {query.error && !query.data ? (
          <LoadProblem
            error={query.error}
            title={t('crewPanels.daily.unread')}
            onRetry={() => void query.refetch()}
            isCompact
          />
        ) : !query.data ? (
          <div className={styles.loading}>
            <Spinner label={t('common.loading')} />
          </div>
        ) : (
          <Day
            key={day}
            project={project}
            digest={query.data}
            day={day}
            now={now}
            onOpen={open}
            onNeed={need}
          />
        )}
      </div>
    </Sheet>
  );
}
