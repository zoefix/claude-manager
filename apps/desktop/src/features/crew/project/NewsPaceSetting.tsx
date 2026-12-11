import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { DEFAULT_NEWS_MINUTES, MAX_NEWS_MINUTES, MOST_ASKS_MINUTES } from '../lineup/model/limits';
import { SeatsStepper } from '../lineup/SeatsStepper';
import { InfoTip } from '../ui/InfoTip';
import styles from './NewsPaceSetting.module.css';

/**
 * How often the project's pilots hear news that can wait (`docs/crew.md`〈規則〉 7), and what that
 * means as it stands: the person's alone, as a daemon that says nothing means five minutes.
 */
export function NewsPaceSetting({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const minutes = project.newsMinutes ?? DEFAULT_NEWS_MINUTES;
  const asks = Math.min(minutes, MOST_ASKS_MINUTES);
  const name = t('crewLineup.project.newsPace');
  const unit = t('crewLineup.project.newsPaceUnit');
  let said = t('crewLineup.project.newsPacePaced', { asks, minutes });
  if (minutes === 0) said = t('crewLineup.project.newsPaceNow');
  else if (asks === minutes) said = t('crewLineup.project.newsPaceEven', { minutes });
  return (
    <div className={styles.group}>
      <div className={styles.row}>
        <div className={styles.text}>
          <span className={styles.name}>{name}</span>
          <span className={styles.said} aria-live="polite">
            {said}
          </span>
        </div>
        <SeatsStepper
          label={t('crewLineup.project.newsPaceField')}
          value={minutes}
          min={0}
          max={MAX_NEWS_MINUTES}
          steps={{
            less: t('crewLineup.project.newsPaceLess'),
            more: t('crewLineup.project.newsPaceMore'),
          }}
          onChange={(newsMinutes) => void edits.update({ newsMinutes })}
        />
        <span className={styles.unit} aria-hidden="true">
          {unit}
        </span>
        <InfoTip label={name}>{t('crewLineup.project.newsPaceAbout')}</InfoTip>
      </div>
    </div>
  );
}
