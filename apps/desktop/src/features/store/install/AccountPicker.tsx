import { useId } from 'react';
import { Button, CheckboxGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isActive, stateLabel, stateTone } from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { someGetToolsOnly } from '@/features/plugins/toolsOnly';
import type { InstanceView } from '@/ipc/types';
import { Checkbox } from '@/ui/Checkbox';
import { StatusDot } from '@/ui/StatusDot';
import styles from './AccountPicker.module.css';

export interface AccountPickerProps {
  accounts: readonly InstanceView[];
  value: readonly string[];
  onChange: (value: string[]) => void;
  isDisabled?: boolean;
}

/** 安裝到哪些帳號: an account plugin works only in the accounts picked here. */
export function AccountPicker({ accounts, value, onChange, isDisabled }: AccountPickerProps) {
  const { t } = useTranslation();
  const headingId = useId();
  const all = accounts.map((view) => view.instance.id);
  const isAll = all.length > 0 && all.every((id) => value.includes(id));
  return (
    <section className={styles.picker} aria-labelledby={headingId}>
      <div className={styles.head}>
        <h3 id={headingId} className={styles.heading}>
          {t('store.install.accounts')}
        </h3>
        {accounts.length > 1 && (
          <Button
            className={styles.all}
            isDisabled={isDisabled}
            onPress={() => onChange(isAll ? [] : all)}
          >
            {isAll ? t('store.install.selectNone') : t('store.install.selectAll')}
          </Button>
        )}
      </div>
      <CheckboxGroup
        aria-labelledby={headingId}
        value={[...value]}
        onChange={onChange}
        isDisabled={isDisabled}
        className={styles.rows}
      >
        {accounts.map((view) => (
          <Checkbox key={view.instance.id} value={view.instance.id} className={styles.row}>
            <span className={styles.account}>
              <AccountAvatar instance={view.instance} />
              <span className={styles.name}>{view.instance.name}</span>
              <span className={styles.state}>
                <StatusDot tone={stateTone(view.status.state)} size="small" />
                {stateLabel(view.status.state, t)}
              </span>
            </span>
          </Checkbox>
        ))}
      </CheckboxGroup>
      {accounts.some((view) => !isActive(view.status.state)) && (
        <p className={styles.footnote}>{t('store.install.stoppedNote')}</p>
      )}
      {someGetToolsOnly(accounts, value) && (
        <p className={styles.footnote} role="status">
          {t('plugins.accounts.toolsOnly')}
        </p>
      )}
    </section>
  );
}
