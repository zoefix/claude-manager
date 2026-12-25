import { useTranslation } from 'react-i18next';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView } from '@/ipc/types';
import { ProviderFace } from '../providers/ProviderFace';
import { ProviderTab, type ProviderTabProps, ProviderTabs } from '../providers/ProviderTabs';
import { useShownProvider } from '../providers/useShownProvider';
import sections from '../sections.module.css';
import { InstructionsGroup } from './InstructionsGroup';
import { draftKey, useInstructionDrafts } from './instructionDrafts';

/** What the account's agents are told in all of its conversations, one of them at a time. */
export function PersonalizationSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const { shown, choose } = useShownProvider(view);
  return (
    <div className={sections.section}>
      {providersOf(view.instance).length > 1 ? (
        <ProviderTabs
          view={view}
          label={t('accountSettings.personalization.whose')}
          shown={shown}
          onShow={choose}
          tab={InstructionsTab}
        >
          {(of) => <InstructionsGroup view={view} of={of} isInTab />}
        </ProviderTabs>
      ) : (
        <InstructionsGroup key={shown} view={view} of={shown} />
      )}
    </div>
  );
}

/** Whose instructions, and that edits to those out of sight are not saved yet. */
function InstructionsTab(tab: ProviderTabProps) {
  const { t } = useTranslation();
  const { id: of, view, isShown } = tab;
  const hasDraft = useInstructionDrafts(
    ({ drafts }) => drafts[draftKey(view.instance.id, of)] !== undefined,
  );
  const name = providerName(of);
  const waits = hasDraft && !isShown;
  const text = t('accountSettings.personalization.unsaved');
  return (
    <ProviderTab
      tab={tab}
      label={waits ? t('accountSettings.provider.standing', { name, state: text }) : name}
    >
      <ProviderFace
        provider={of}
        name={name}
        standing={waits ? { state: { text, tone: 'warn' } } : undefined}
      />
    </ProviderTab>
  );
}
