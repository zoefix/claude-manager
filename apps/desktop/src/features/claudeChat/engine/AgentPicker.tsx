import { ChevronDown } from 'lucide-react';
import { Button, Focusable, Header, Menu, MenuSection, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView, Provider } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { ChatPopover, menuClass } from '../kit/ChatMenu';
import menuStyles from '../kit/ChatMenu.module.css';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM, ICON_XS } from '../kit/icons';
import footer from '../PromptFooter.module.css';
import { ProviderIcon } from '../ProviderIcon';
import { useTabPlugin } from '../pluginChat';
import { providerName, providersOf } from '../provider';
import { useTabProvider } from '../tabProvider';
import { useIsUntouchedTab } from '../unusedTab';
import { changeAgent } from './agentChange';
import { agentStanding } from './agentStanding';
import { PickerRow } from './PickerRow';
import styles from './PickerRow.module.css';

interface PickerProps {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

/** Whether the tab may still go on with another agent: it is the person's, and nothing was said. */
function useCanChangeAgent(tabId: string): boolean {
  const isSupported = useCodexSupport();
  const isUntouched = useIsUntouchedTab(tabId);
  const isWorking = useChatStore((state) => isBusy(state.chats[tabId]));
  const isSubSession = useTerminalStore((state) => state.tabs[tabId]?.parent !== undefined);
  const isPluginChat = useTabPlugin(tabId) !== null;
  return isSupported && isUntouched && !isWorking && !isSubSession && !isPluginChat;
}

/**
 * Whose agent the conversation is with, in an account that has more than one. Until its first
 * message the person can choose another; from then on it only says which one it is.
 */
export function AgentPicker(props: PickerProps) {
  const slot = useTerminalStore((state) => state.tabs[props.tabId]?.slot);
  const view = useInstanceBySlot(slot ?? 0);
  const canChange = useCanChangeAgent(props.tabId);
  if (!view || providersOf(view.instance).length < 2) return null;
  return canChange ? (
    <AgentMenu {...props} view={view} />
  ) : (
    <AgentLabel tabId={props.tabId} view={view} />
  );
}

function AgentLabel({ tabId, view }: { tabId: string; view: InstanceView }) {
  const { t } = useTranslation();
  const provider = useTabProvider(tabId);
  const name = providerName(provider);
  const other = providersOf(view.instance).find((each) => each !== provider);
  const why = t('codex.chat.agent.fixed', { name, other: providerName(other) });
  return (
    <ChatTooltip content={name} description={why}>
      <Focusable>
        <span
          role="img"
          className={footer.control}
          data-kind="agent"
          aria-label={t('codex.chat.agent.is', { name })}
        >
          <ProviderIcon provider={provider} {...ICON_SM} className={footer.glyph} />
          <span className={footer.engineLabel}>{name}</span>
        </span>
      </Focusable>
    </ChatTooltip>
  );
}

function AgentMenu({ tabId, isOpen, onOpenChange, view }: PickerProps & { view: InstanceView }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const provider = useTabProvider(tabId);
  const engine = useTerminalStore((state) => state.tabs[tabId]?.engine);
  const name = providerName(provider);
  const rows = providersOf(view.instance).map((each) => ({
    provider: each,
    standing: agentStanding(t, view, each, engine),
  }));

  const change = (next: Provider) => {
    if (changeAgent(tabId, view.instance.id, next) === null) return;
    announce(t('codex.chat.agent.changed', { name: providerName(next) }));
  };
  const pick = (next: Provider) => {
    if (next === provider) return;
    const { before } = rows.find((row) => row.provider === next)?.standing ?? {};
    if (before) dialogs.open(before(() => change(next)));
    else change(next);
  };

  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip content={name} description={t('codex.chat.agent.hint')} isDisabled={isOpen}>
        <Button
          className={footer.control}
          data-kind="agent"
          aria-label={t('codex.chat.agent.is', { name })}
        >
          <ProviderIcon provider={provider} {...ICON_SM} className={footer.glyph} />
          <span className={footer.engineLabel}>{name}</span>
          <ChevronDown {...ICON_XS} className={footer.chevron} />
        </Button>
      </ChatTooltip>
      <ChatPopover placement="top end" offset={4} width={296}>
        <Menu
          aria-label={t('codex.chat.agent.label')}
          className={`${menuClass} ${styles.menu}`}
          onAction={(key) => pick(key as Provider)}
        >
          <MenuSection selectionMode="single" disallowEmptySelection selectedKeys={[provider]}>
            <Header className={menuStyles.header}>{t('codex.chat.agent.label')}</Header>
            {rows.map(({ provider: each, standing }) => (
              <PickerRow
                key={each}
                id={each}
                label={providerName(each)}
                mark={<ProviderIcon provider={each} {...ICON_SM} />}
                standing={standing}
              />
            ))}
          </MenuSection>
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}
