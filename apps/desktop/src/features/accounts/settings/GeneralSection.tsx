import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ApiError, InstanceView } from '@/ipc/types';
import { instanceNameProblem } from '@/lib/validation';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { TextField } from '@/ui/TextField';
import { commandsOf } from '../accountCommands';
import { AvatarSetting, PictureProblem } from '../avatar/AvatarSetting';
import { ColorPicker } from '../ColorPicker';
import fields from '../fields.module.css';
import { CommandRow } from './CommandRow';
import { IconBadgeSetting } from './IconBadgeSetting';
import { ProvidersSettings } from './providers/ProvidersSettings';
import styles from './sections.module.css';
import { TaskLimitGroup } from './taskLimit/TaskLimitGroup';
import { useInstanceUpdate } from './useInstanceUpdate';

export function GeneralSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const nameId = useId();
  const [name, setName] = useState(view.instance.name);
  const [nameError, setNameError] = useState<string | null>(null);
  const [pictureProblem, setPictureProblem] = useState<ApiError | null>(null);

  useEffect(() => setName(view.instance.name), [view.instance.name]);

  const commitName = () => {
    const trimmed = name.trim();
    if (trimmed === view.instance.name) return;
    const problem = instanceNameProblem(trimmed);
    if (problem) {
      setNameError(t(`accountForm.nameErrors.${problem}`));
      return;
    }
    setNameError(null);
    update.apply({ name: trimmed });
  };

  const serverNameError =
    update.error?.code === 'name_taken'
      ? t('accountForm.nameErrors.taken', { name: update.error.params?.name ?? name })
      : update.error?.code === 'invalid_name'
        ? t('accountForm.nameErrors.only_digits')
        : null;

  return (
    <div className={styles.section}>
      <SettingsGroup>
        <AvatarSetting view={view} onProblem={setPictureProblem} />
        <SettingsRow label={t('accountForm.name')} labelId={nameId} className={fields.fieldRow}>
          <TextField
            aria-labelledby={nameId}
            value={name}
            onChange={(value) => {
              setName(value);
              setNameError(null);
              update.clearError();
            }}
            onBlur={commitName}
            onKeyDown={(event) => {
              // Enter and Esc in a Chinese or Japanese candidate belong to the input method.
              if (isComposing(event)) return;
              if (event.key === 'Enter') commitName();
              if (event.key === 'Escape') setName(view.instance.name);
            }}
            errorMessage={nameError ?? serverNameError ?? undefined}
            className={fields.control}
          />
        </SettingsRow>
        <SettingsRow label={t('accountForm.color')}>
          <ColorPicker
            showLabel={false}
            value={view.instance.color}
            onChange={(color) => update.apply({ color })}
            className={fields.control}
          />
        </SettingsRow>
        <IconBadgeSetting instance={view.instance} />
        <CommandRow commands={commandsOf(view)} />
      </SettingsGroup>
      {pictureProblem && <PictureProblem error={pictureProblem} instanceId={view.instance.id} />}
      <ProvidersSettings view={view}>
        <TaskLimitGroup view={view} onChange={(taskLimit) => update.apply({ taskLimit })} />
        {update.error && !serverNameError && (
          <ErrorNotice error={update.error} instanceId={view.instance.id} />
        )}
      </ProvidersSettings>
    </div>
  );
}
