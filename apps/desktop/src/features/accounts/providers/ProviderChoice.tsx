import { useId } from 'react';
import { Checkbox, CheckboxGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { PROVIDERS, providerName } from '@/features/claudeChat/provider';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import type { Provider } from '@/ipc/types';
import { ChoiceMark } from '@/ui/ChoiceMark';
import { classNames } from '@/ui/classNames';
import { SettingsRow } from '@/ui/SettingsGroup';
import fields from '../fields.module.css';
import styles from './ProviderChoice.module.css';

/**
 * 「程式助手」 of an account being made: any of them, or all. Nothing is asked while the background
 * service has only one to offer.
 */
export function ProviderChoice({
  value,
  onChange,
}: {
  value: readonly Provider[];
  onChange: (value: readonly Provider[]) => void;
}) {
  const { t } = useTranslation();
  const labelId = useId();
  const noteId = useId();
  if (!useCodexSupport()) return null;
  const [first] = value;
  return (
    <SettingsRow
      label={t('codex.chat.agent.label')}
      labelId={labelId}
      descriptionId={noteId}
      description={
        <span aria-live="polite" className={first ? undefined : styles.missing}>
          {first
            ? t(value.length > 1 ? 'providers.choose.several' : `providers.choose.signIn.${first}`)
            : t('providers.choose.none')}
        </span>
      }
    >
      <CheckboxGroup
        aria-labelledby={labelId}
        aria-describedby={noteId}
        value={[...value]}
        onChange={(chosen) => onChange(PROVIDERS.filter((each) => chosen.includes(each)))}
        className={classNames(fields.control, styles.choices)}
      >
        {PROVIDERS.map((provider) => (
          <Checkbox key={provider} value={provider} className={styles.choice}>
            {({ isSelected }) => (
              <>
                <ProviderIcon provider={provider} isTinted />
                <span className={styles.name}>{providerName(provider)}</span>
                <ChoiceMark isSelected={isSelected} size="small" />
              </>
            )}
          </Checkbox>
        ))}
      </CheckboxGroup>
    </SettingsRow>
  );
}
