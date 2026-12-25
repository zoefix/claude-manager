import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { Clipped } from '@/features/store/community/Clipped';
import type { InstalledPlugin, InstanceId, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { someGetToolsOnly } from '../toolsOnly';
import styles from './AccountsSheet.module.css';
import { useSetPluginAccounts } from './usePlugins';

/** Picks the accounts an account plugin runs for; at least one. */
export function AccountsSheet({
  plugin,
  accounts,
  ...props
}: ModalProps & { plugin: InstalledPlugin; accounts: readonly InstanceView[] | undefined }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const save = useSetPluginAccounts((error) => showError(error));
  const [picked, setPicked] = useState<ReadonlySet<InstanceId>>(() => new Set(plugin.accounts));
  const [openedWith, setOpenedWith] = useState(props.isOpen);
  // Each opening starts from what the plugin has now.
  if (props.isOpen !== openedWith) {
    setOpenedWith(props.isOpen);
    if (props.isOpen) setPicked(new Set(plugin.accounts));
  }
  const before = new Set(plugin.accounts);
  const isChanged = picked.size !== before.size || [...picked].some((id) => !before.has(id));
  const toggle = (id: InstanceId, isSelected: boolean) =>
    setPicked((current) => {
      const next = new Set(current);
      if (isSelected) next.add(id);
      else next.delete(id);
      return next;
    });

  return (
    <Sheet
      {...props}
      size="small"
      title={<Clipped>{t('plugins.accounts.title', { name: plugin.name })}</Clipped>}
      description={t('plugins.accounts.description')}
      isDismissable={!isChanged}
      footer={(close) => (
        <>
          {picked.size === 0 && <p className={styles.hint}>{t('plugins.accounts.pickOne')}</p>}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isDisabled={picked.size === 0 || !isChanged}
            onPress={() => {
              save.mutate({ plugin: plugin.id, accounts: [...picked] });
              close();
            }}
          >
            {t('common.save')}
          </Button>
        </>
      )}
    >
      {accounts && accounts.length > 0 ? (
        <ul className={styles.list} aria-label={t('plugins.accounts.list')}>
          {accounts.map((view) => (
            <li key={view.instance.id} className={styles.item}>
              <Checkbox
                isSelected={picked.has(view.instance.id)}
                onChange={(isSelected) => toggle(view.instance.id, isSelected)}
                className={styles.checkbox}
              >
                <span className={styles.account}>
                  <AccountAvatar instance={view.instance} size="small" />
                  <span className={styles.name}>{view.instance.name}</span>
                </span>
              </Checkbox>
            </li>
          ))}
        </ul>
      ) : (
        <p className={styles.empty}>{t('plugins.accounts.none')}</p>
      )}
      {accounts && someGetToolsOnly(accounts, [...picked]) && (
        <p className={styles.note} role="status">
          {t('plugins.accounts.toolsOnly')}
        </p>
      )}
    </Sheet>
  );
}
