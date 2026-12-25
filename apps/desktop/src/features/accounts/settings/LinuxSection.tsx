import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { InstanceView } from '@/ipc/types';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { ResourceFields } from '../ResourceFields';
import { EnvironmentSettings } from './EnvironmentSettings';
import styles from './sections.module.css';
import { TaskEngineGroup } from './TaskEngineGroup';
import { useInstanceUpdate } from './useInstanceUpdate';

export function LinuxSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const { id, resources } = view.instance;
  return (
    <div className={styles.section}>
      <TaskEngineGroup view={view} />
      <SettingsGroup title={t('accountSettings.resources')}>
        <ResourceFields
          value={resources}
          minimumDiskGib={resources.diskGib}
          diskDescription={t('accountSettings.diskGrowOnly')}
          onChange={(patch) => update.apply({ resources: patch })}
        />
      </SettingsGroup>
      {update.error && <ErrorNotice error={update.error} instanceId={id} />}
      <EnvironmentSettings view={view} />
    </div>
  );
}
