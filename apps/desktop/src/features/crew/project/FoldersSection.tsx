import { Folder, Plus, Star, X } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useFolderPick } from '@/features/workspace/useFolderPick';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { ApiError, CrewProject, InstanceView } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { baseName, tildePath } from '@/lib/paths';
import { IconButton } from '@/ui/IconButton';
import { showToast } from '@/ui/Toast';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { MAX_FOLDERS } from '../lineup/model/limits';
import { accountOf } from '../model/workers';
import styles from './ProjectSheet.module.css';
import { Section } from './Section';

function AddFolder({
  pick,
  isDisabled,
  onPicked,
}: {
  pick: () => Promise<string | null>;
  isDisabled: boolean;
  onPicked: (path: string) => void;
}) {
  const { t } = useTranslation();
  const [isPicking, setPicking] = useState(false);
  return (
    <IconButton
      label={t('crewLineup.project.addFolder')}
      icon={<Plus />}
      size="small"
      isDisabled={isDisabled}
      isPending={isPicking}
      onPress={async () => {
        setPicking(true);
        try {
          const path = await pick();
          if (path) onPicked(path);
        } finally {
          setPicking(false);
        }
      }}
    />
  );
}

/** Shares the folder with the account first when it is not yet. */
function AddShared({
  view,
  ...props
}: {
  view: InstanceView;
  isDisabled: boolean;
  onPicked: (path: string) => void;
}) {
  return <AddFolder {...props} pick={useFolderPick(view)} />;
}

function AddPlain(props: { isDisabled: boolean; onPicked: (path: string) => void }) {
  const host = useHost();
  return <AddFolder {...props} pick={() => host.pickFolder()} />;
}

/** The project's folders, the one goals start in first. */
export function FoldersSection({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const { folders } = project;
  const rows = useListMotion(folders, (folder) => folder);
  const lead = project.members.find((member) => member.isLead);
  const holder = (lead && accountOf(lead.worker)) ?? project.fromAccount;
  const view = instances?.find((each) => each.instance.id === holder);
  const isFull = folders.length >= MAX_FOLDERS;
  const save = (next: string[]) => {
    setRefusal(null);
    void edits.update({ folders: next }, (error) => setRefusal(toApiError(error)));
  };
  const add = (path: string) => {
    if (!folders.includes(path)) save([...folders, path]);
  };
  const remove = (folder: string) => {
    const before = folders;
    save(folders.filter((each) => each !== folder));
    showToast({
      title: t('crewLineup.project.folderRemoved', { name: baseName(folder) }),
      action: { label: t('crewLineup.undo'), onAction: () => save([...before]) },
    });
  };
  const props = { isDisabled: isFull, onPicked: add };
  return (
    <Section
      title={t('crewLineup.project.folders')}
      about={t('crewLineup.project.foldersAbout')}
      action={view ? <AddShared view={view} {...props} /> : <AddPlain {...props} />}
    >
      {refusal && (
        <div role="alert">
          <ErrorNotice error={refusal} title={t('crewLineup.project.foldersRefused')} />
        </div>
      )}
      <ul className={styles.list} {...rows.listProps}>
        {rows.entries.map((entry) => {
          const folder = entry.key;
          const name = baseName(folder);
          const isMain = folder === folders[0];
          return (
            <li key={folder} className={styles.item} {...rows.rowProps(entry)}>
              <div className={styles.row}>
                <Folder className={styles.rowIcon} aria-hidden="true" />
                <span className={styles.rowText}>
                  <span className={styles.rowName}>{name}</span>
                  <span className={styles.rowSub} title={tildePath(folder)}>
                    {tildePath(folder)}
                  </span>
                </span>
                {isMain ? (
                  <span className={styles.mark}>
                    <Star aria-hidden="true" />
                    {t('crewLineup.project.main')}
                  </span>
                ) : (
                  <span className={styles.rowActions}>
                    <IconButton
                      label={t('crewLineup.project.makeMain', { name })}
                      icon={<Star />}
                      size="small"
                      onPress={() => save([folder, ...folders.filter((each) => each !== folder)])}
                    />
                  </span>
                )}
                {folders.length > 1 && (
                  <span className={styles.rowActions}>
                    <IconButton
                      label={t('crewLineup.project.removeFolder', { name })}
                      icon={<X />}
                      size="small"
                      onPress={() => remove(folder)}
                    />
                  </span>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </Section>
  );
}
