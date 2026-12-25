import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { Disclosure } from '@/ui/Disclosure';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Spinner } from '@/ui/Spinner';
import { Switch } from '@/ui/Switch';
import { TextField } from '@/ui/TextField';
import styles from './AccountFormFields.module.css';
import { ColorPicker } from './ColorPicker';
import { ClaudeVersionRows } from './claudeVersion/ClaudeVersionRows';
import { useClaudeVersionPlaceholder } from './claudeVersion/claudeVersionText';
import fields from './fields.module.css';
import { LocaleField } from './LocaleField';
import { ProxySelect } from './ProxySelect';
import { ProviderChoice } from './providers/ProviderChoice';
import { ResourceFields } from './ResourceFields';
import { TimezoneField } from './TimezoneField';
import type { AccountDraftState } from './useAccountDraft';

export interface AccountFormFieldsProps {
  state: AccountDraftState;
  /** Opens the proxy editor; offered when there is no proxy to choose. */
  onAddProxy?: () => void;
  size?: 'regular' | 'large';
}

/** Name, color, agents, and proxy up front; Linux resources, locale and Claude Code under 「進階」. */
export function AccountFormFields({ state, onAddProxy, size = 'regular' }: AccountFormFieldsProps) {
  const { t } = useTranslation();
  const { draft, update, errors } = state;
  const nameId = useId();
  const timezoneId = useId();
  const localeId = useId();
  const versionPlaceholder = useClaudeVersionPlaceholder();
  const [isAdvancedOpen, setAdvancedOpen] = useState(false);
  // What the form refuses is never hidden behind a closed 「進階」: it opens to show the problem
  // and stays open until that is fixed.
  const hasAdvancedProblem = Boolean(errors.claudeVersion || errors.timezone);
  useEffect(() => {
    if (hasAdvancedProblem) setAdvancedOpen(true);
  }, [hasAdvancedProblem]);
  const awaitsProxy = draft.followRegion
    ? t('accountSettings.environmentEditor.awaitsProxy')
    : undefined;
  return (
    <div className={styles.form}>
      {errors.general && <ErrorNotice error={errors.general} />}
      <SettingsGroup>
        <SettingsRow label={t('accountForm.name')} labelId={nameId} className={fields.fieldRow}>
          <TextField
            aria-labelledby={nameId}
            placeholder={t('accountForm.namePlaceholder')}
            errorMessage={errors.name}
            isInvalid={Boolean(errors.name)}
            value={draft.name}
            onChange={(name) => update({ name })}
            onBlur={() => {
              if (draft.name.length > 0) state.markTouched();
            }}
            size={size}
            className={fields.control}
            autoFocus
            isRequired
            maxLength={80}
          />
        </SettingsRow>
        <SettingsRow label={t('accountForm.color')}>
          <ColorPicker
            showLabel={false}
            value={draft.color}
            onChange={(color) => update({ color })}
            className={fields.control}
          />
        </SettingsRow>
        <ProviderChoice value={draft.providers} onChange={(providers) => update({ providers })} />
        <SettingsRow label={t('accountForm.proxy')} className={fields.fieldRow}>
          <ProxySelect
            label={null}
            description={
              state.exitNote && (
                <span className={styles.exitNote}>
                  {state.isTestingExit && <Spinner size="small" />}
                  {state.exitNote}
                </span>
              )
            }
            value={draft.proxyId}
            onChange={(next) => update({ proxyId: next })}
            onAddProxy={onAddProxy}
            className={fields.control}
          />
        </SettingsRow>
      </SettingsGroup>
      <Disclosure
        title={t('accountForm.advanced')}
        isExpanded={isAdvancedOpen}
        onExpandedChange={(isOpen) => setAdvancedOpen(isOpen || hasAdvancedProblem)}
        className={styles.advanced}
      >
        <div className={styles.advancedGroups}>
          <SettingsGroup>
            <ResourceFields
              value={draft}
              onChange={(patch) => update(patch)}
              diskDescription={t('accountForm.diskGrowOnly')}
            />
          </SettingsGroup>
          <SettingsGroup>
            <SettingsRow
              label={t('accountForm.followProxy')}
              description={
                draft.followRegion && !draft.proxyId
                  ? t('accountForm.followProxyPending')
                  : undefined
              }
            >
              <Switch
                aria-label={t('accountForm.followProxy')}
                isSelected={draft.followRegion}
                onChange={(followRegion) => update({ followRegion })}
              />
            </SettingsRow>
            <SettingsRow label={t('accountForm.timezone')} labelId={timezoneId}>
              <TimezoneField
                aria-labelledby={timezoneId}
                value={draft.timezone}
                placeholder={awaitsProxy}
                errorMessage={errors.timezone}
                onChange={(timezone) => update({ timezone })}
                isDisabled={draft.followRegion}
                className={fields.control}
              />
            </SettingsRow>
            <SettingsRow label={t('accountForm.locale')} labelId={localeId}>
              <LocaleField
                aria-labelledby={localeId}
                value={draft.locale}
                placeholder={awaitsProxy}
                onChange={(locale) => update({ locale })}
                isDisabled={draft.followRegion}
                className={fields.control}
              />
            </SettingsRow>
          </SettingsGroup>
          {state.takesVersion && (
            <SettingsGroup>
              <ClaudeVersionRows
                label={t('accountForm.claudeVersion.label')}
                choice={draft.claudeVersionChoice}
                onChoiceChange={(claudeVersionChoice) => update({ claudeVersionChoice })}
                text={draft.claudeVersion}
                onTextChange={(claudeVersion) => update({ claudeVersion })}
                onCommit={() => {
                  if (draft.claudeVersion.trim().length > 0) state.markVersionTouched();
                }}
                errorMessage={errors.claudeVersion}
                placeholder={versionPlaceholder}
                size={size}
              />
            </SettingsGroup>
          )}
        </div>
      </Disclosure>
    </div>
  );
}
