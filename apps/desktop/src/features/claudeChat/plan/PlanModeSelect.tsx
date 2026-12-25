import { ChevronDown } from 'lucide-react';
import { useId } from 'react';
import { Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ChatButton } from '../kit/ChatButton';
import { ChatMenuItem, ChatPopover, menuClass } from '../kit/ChatMenu';
import { ICON_XS } from '../kit/icons';
import { modeDetail } from '../modeDetails';
import styles from '../PermissionCard.module.css';
import { useTabProvider } from '../tabProvider';
import type { PlanFollowMode } from './planFollowUp';

/** Which mode the work goes on in once the plan is approved, picked beside the button that does. */
export function PlanModeSelect({
  tabId,
  modes,
  mode,
  onChange,
}: {
  tabId: string;
  /** Those the plan's card offers. */
  modes: readonly PlanFollowMode[];
  mode: PlanFollowMode;
  onChange: (mode: PlanFollowMode) => void;
}) {
  const { t } = useTranslation();
  const provider = useTabProvider(tabId);
  const label = useId();
  const value = useId();
  return (
    <MenuTrigger>
      <span id={label} hidden>
        {t('chat.planApproval.thenLabel')}
      </span>
      <ChatButton variant="ghost" aria-labelledby={`${label} ${value}`}>
        <span className={styles.thenLead}>{t('chat.planApproval.then')}</span>
        <span id={value}>{t(`chat.mode.${mode}`)}</span>
        <ChevronDown {...ICON_XS} />
      </ChatButton>
      <ChatPopover placement="top end" offset={6} width={280}>
        <Menu
          aria-label={t('chat.planApproval.thenLabel')}
          className={menuClass}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={[mode]}
          onAction={(key) => {
            const picked = modes.find((entry) => entry === key);
            if (picked) onChange(picked);
          }}
        >
          {modes.map((entry) => (
            <ChatMenuItem
              key={entry}
              id={entry}
              label={t(`chat.mode.${entry}`)}
              description={t(modeDetail(provider, entry))}
            />
          ))}
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}
