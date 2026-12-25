import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView, TaskLimitChange } from '@/ipc/types';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { useNames } from '../useNames';
import { usePendingInstancePatch } from '../usePendingInstancePatch';
import styles from './taskLimit.module.css';
import {
  type TaskLimitChoice,
  taskLimitChange,
  taskLimitChoice,
  taskLimitNumbers,
} from './taskLimitChoices';

/**
 * How much the account runs at once by itself: the sub-sessions its agents open and the 協作
 * tasks that run in it, together. It works whether or not Linux runs, applies at once, and never
 * stops what already runs.
 */
export function TaskLimitGroup({
  view,
  onChange,
}: {
  view: InstanceView;
  onChange: (taskLimit: TaskLimitChange) => void;
}) {
  const { t } = useTranslation();
  const descriptionId = useId();
  const pending = usePendingInstancePatch()(view.instance.id);
  const choice = taskLimitChoice(pending.taskLimit, view.instance.taskLimit);
  const label = t('accountSettings.taskLimit.label');
  const names = useNames()(providersOf(view.instance).map(providerName));
  return (
    <SettingsGroup
      title={t('accountSettings.taskLimit.title')}
      description={
        <span className={styles.counted}>
          {t('accountSettings.taskLimit.description', { names })}
        </span>
      }
    >
      <SettingsRow
        label={label}
        description={
          <span className={styles.note}>{t('accountSettings.taskLimit.autoMeaning')}</span>
        }
        descriptionId={descriptionId}
      >
        <Select<TaskLimitChoice>
          aria-label={label}
          aria-describedby={descriptionId}
          value={choice}
          onChange={(next) => {
            if (next !== choice) onChange(taskLimitChange(next));
          }}
          width="auto"
          className={styles.select}
        >
          <SelectItem id="auto">{t('accountSettings.taskLimit.auto')}</SelectItem>
          {taskLimitNumbers(choice).map((limit) => (
            <SelectItem key={limit} id={limit} textValue={String(limit)}>
              {String(limit)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
    </SettingsGroup>
  );
}
