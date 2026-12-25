import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { ClaudeLaunchOption } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { classNames } from '@/ui/classNames';
import { InfoTip } from '@/ui/InfoTip';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import styles from './launchOptions.module.css';
import { additionsText, optionText } from './optionText';

export interface LaunchOptionRowProps {
  option: ClaudeLaunchOption;
  isOn: boolean;
  /** While a change is on its way: the switch keeps focus and shows it, but won't move. */
  isReadOnly: boolean;
  onChange: (isOn: boolean) => void;
}

/**
 * One option of the catalog: its name and what it adds, what it does, and its switch. What is
 * worth knowing before turning it on is behind the ⓘ at its name.
 */
export function LaunchOptionRow({ option, isOn, isReadOnly, onChange }: LaunchOptionRowProps) {
  const { t } = useTranslation();
  const labelId = useId();
  const experimentalId = useId();
  const descriptionId = useId();
  const additionsId = useId();
  const text = optionText(option, t);
  const describedBy = [
    option.isExperimental && experimentalId,
    text.description && descriptionId,
    !text.isUnknown && additionsId,
  ]
    .filter(Boolean)
    .join(' ');
  return (
    <SettingsRow>
      <div className={styles.option}>
        <div className={styles.text}>
          <div className={styles.label}>
            <span id={labelId} className={text.isUnknown ? styles.rawLabel : undefined}>
              {text.label}
            </span>
            {option.isExperimental && (
              <span id={experimentalId} className={styles.experimental}>
                {t('accountSettings.launchOptions.experimental')}
              </span>
            )}
            {!text.isUnknown && (
              <code id={additionsId} className={classNames(styles.additions, 'selectable')}>
                {additionsText(option)}
              </code>
            )}
            {text.note.length > 0 && (
              <InfoTip
                label={tightenPunctuation(
                  t('accountSettings.launchOptions.about', { option: spacedName(text.label) }),
                )}
                className={styles.about}
              >
                <ul className={styles.note}>
                  {text.note.map((line) => (
                    <li key={line} className={styles.noteLine}>
                      {line}
                    </li>
                  ))}
                </ul>
              </InfoTip>
            )}
          </div>
          {text.description && (
            <div id={descriptionId} className={styles.description}>
              {text.description}
            </div>
          )}
        </div>
        <Switch
          aria-labelledby={labelId}
          aria-describedby={describedBy || undefined}
          isSelected={isOn}
          isReadOnly={isReadOnly}
          onChange={onChange}
        />
      </div>
    </SettingsRow>
  );
}
