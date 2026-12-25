import { Archive, ArchiveRestore } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { hasCodex } from '@/features/codexAccount/codexModel';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { missingDisk } from '../accountStatus';
import { isExportRestricted, useCopyRestrictionText } from '../copyRestriction';
import { SandboxPlaceRows } from '../disk/SandboxPlaceRows';
import { CreateAccountArchiveSheet } from '../transfer/CreateAccountArchiveSheet';
import { ImportAccountArchiveSheet } from '../transfer/ImportAccountArchiveSheet';
import styles from './sections.module.css';

const IDLE = ['stopped', 'failed'];

export function TransferSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const [exporting, setExporting] = useState(false);
  const [importing, setImporting] = useState(false);
  const restriction = useCopyRestrictionText();
  // The company's rule outranks the account's state: stopping it would not help.
  const restricted = isExportRestricted(view.status);
  const { state, sessions } = view.status;
  const missing = missingDisk(view.status);
  const idle = IDLE.includes(state.kind) && sessions === 0;
  const ready = idle && !restricted && !missing;
  const note = () => {
    if (restricted) return restriction.passage;
    if (missing) return t(`disks.missing.${missing.cause}.status`);
    if (state.kind === 'moving') return t('disks.account.exportLater');
    if (!ready) return t('accountTransfer.stopFirst');
    return t(hasCodex(view) ? 'accountTransfer.codex.exportHint' : 'accountTransfer.exportHint');
  };
  return (
    <div className={styles.section}>
      <SettingsGroup>
        <SandboxPlaceRows view={view} />
      </SettingsGroup>
      <SettingsGroup>
        <SettingsRow label={t('accountTransfer.exportTitle')} description={note()}>
          <Button
            size="small"
            icon={<Archive />}
            isDisabled={!ready}
            onPress={() => setExporting(true)}
          >
            {t('accountTransfer.export')}
          </Button>
        </SettingsRow>
        <SettingsRow
          label={t('accountTransfer.importTitle')}
          description={t('accountTransfer.importHint')}
        >
          <Button size="small" icon={<ArchiveRestore />} onPress={() => setImporting(true)}>
            {t('accountTransfer.importEllipsis')}
          </Button>
        </SettingsRow>
      </SettingsGroup>
      {exporting && (
        <CreateAccountArchiveSheet
          isOpen
          onOpenChange={setExporting}
          instanceId={view.instance.id}
        />
      )}
      {importing && <ImportAccountArchiveSheet isOpen onOpenChange={setImporting} />}
    </div>
  );
}
