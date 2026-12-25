import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { meterSentence } from '@/features/quota/barWords';
import { barsOf, cardWindows } from '@/features/quota/quotaBars';
import type { CrewDigestQuota } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { CardQuota } from '../lineup/quota/CardQuota';
import { useStartAnyway } from '../lineup/useStartAnyway';
import { workerKey } from '../model/workers';
import { WorkerName } from '../people/WorkerName';
import { useWhen } from '../useWhen';
import styles from './Daily.module.css';

/** The usage of each sign-in the project's members work on, and what holds new tasks. */
export function DigestQuota({ quota, now }: { quota: readonly CrewDigestQuota[]; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const when = useWhen();
  const startAnyway = useStartAnyway();
  const titleId = useId();
  if (quota.length === 0) return null;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {t('crewPanels.daily.quota')}
      </h3>
      <ul className={styles.workers}>
        {quota.map((each) => {
          const windows = cardWindows(barsOf(each, now));
          const bars = [...windows.main, ...windows.extra];
          const sentence = bars
            .map((bar) =>
              meterSentence(t, bar, now, format.locale, (at) =>
                when.ago(new Date(at).toISOString(), now),
              ),
            )
            .join(t('crewLineup.join'));
          return (
            <li key={workerKey(each.worker)} className={styles.worker}>
              <div className={styles.workerHead}>
                <WorkerName worker={each.worker} name={each.name} className={styles.workerName} />
                {each.holdsNewStarts && (
                  <Button
                    size="small"
                    aria-label={t('crewPanels.quota.startAnywayFor', { name: each.name })}
                    isPending={startAnyway.isStarting(each.worker)}
                    onPress={() => startAnyway.start(each.worker)}
                  >
                    {t('crewPanels.quota.startAnyway')}
                  </Button>
                )}
              </div>
              {each.holdsNewStarts && <p className={styles.hold}>{t('crewPanels.quota.hold')}</p>}
              {bars.length > 0 ? (
                <>
                  <CardQuota windows={windows} now={now} />
                  <span className="visually-hidden">{sentence}</span>
                </>
              ) : (
                <p className={styles.noReading}>{t('crewPanels.daily.noReading')}</p>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
