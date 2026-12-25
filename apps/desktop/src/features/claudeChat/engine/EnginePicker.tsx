import { ChevronDown } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Button, Header, Menu, MenuSection, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { ENGINE_GLYPHS } from '@/features/engines/engineGlyphs';
import {
  CLAUDE_ENGINES,
  enginesOf,
  needOf,
  resolveEngine,
  showsEngine,
} from '@/features/engines/engineModel';
import { refusedEngine } from '@/features/engines/engineRefusal';
import { engineStateText, engineWho } from '@/features/engines/engineText';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { ClaudeEngine, InstanceView } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { announce } from '@/ui/LiveRegion';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { ChatPopover, menuClass } from '../kit/ChatMenu';
import menuStyles from '../kit/ChatMenu.module.css';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ConfirmDialog } from '../kit/ConfirmDialog';
import { ICON_SM, ICON_XS } from '../kit/icons';
import footer from '../PromptFooter.module.css';
import { hasDesktopApp } from '../provider';
import { useTabProvider } from '../tabProvider';
import { switchEngine } from './engineControl';
import { PickerRow } from './PickerRow';
import styles from './PickerRow.module.css';

interface PickerProps {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

/**
 * The engine the conversation works with, only where there is something to choose or it is not
 * the obvious one. Choosing the other goes on with the same conversation in a new `claude`.
 */
export function EnginePicker(props: PickerProps) {
  const slot = useTerminalStore((state) => state.tabs[props.tabId]?.slot);
  const chosen = useTerminalStore((state) => state.tabs[props.tabId]?.engine);
  const isSwitching = useChatStore(
    (state) => state.chats[props.tabId]?.engine?.isSwitching === true,
  );
  const running = useChatStore((state) => state.chats[props.tabId]?.engine?.inUse ?? null);
  const choice = useChatStore((state) => state.chats[props.tabId]?.engine?.choice ?? null);
  const view = useInstanceBySlot(slot ?? 0);
  const { tabId } = props;
  const isClaudes = hasDesktopApp(useTabProvider(tabId));
  // Started again, the tab asks for what its conversation has, not for a switch that failed.
  useEffect(() => {
    if (running === null || isSwitching) return;
    const { tabs, updateTab } = useTerminalStore.getState();
    const engine = choice ?? undefined;
    if (tabs[tabId] && tabs[tabId].engine !== engine) updateTab(tabId, { engine });
  }, [tabId, running, isSwitching, choice]);
  // Both engines are ways to sign in to Claude: no other agent's conversation has one to say.
  if (!view || !isClaudes) return null;
  const engines = enginesOf(view.status);
  const inUse = running ?? resolveEngine(engines, chosen, view.instance.engine);
  if (!showsEngine(engines, inUse) && !isSwitching) return null;
  return (
    <Picker
      {...props}
      view={view}
      inUse={inUse}
      next={isSwitching ? resolveEngine(engines, choice ?? undefined, view.instance.engine) : null}
      isStarted={running !== null}
    />
  );
}

function Picker({
  tabId,
  isOpen,
  onOpenChange,
  view,
  inUse,
  next,
  isStarted,
}: PickerProps & {
  view: InstanceView;
  inUse: ClaudeEngine;
  /** The one it goes on with once its `claude` starts again. */
  next: ClaudeEngine | null;
  /** Its `claude` runs: there is something to switch. */
  isStarted: boolean;
}) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const showError = useErrorToast();
  const desktop = useAccountDesktop(view.instance.id);
  const sides = useBothSides(view);
  const [asks, setAsks] = useState<ClaudeEngine | null>(null);
  const { id } = view.instance;
  const engines = enginesOf(view.status);
  const own = resolveEngine(engines, undefined, view.instance.engine);
  const isSwitching = next !== null;
  const shown = next ?? inUse;
  const Glyph = ENGINE_GLYPHS[shown];
  const name = t(`engine.name.${shown}`);
  const who = engineWho(t, engines[shown]);

  // Said once the conversation runs with the other one.
  const was = useRef({ inUse, isSwitching });
  useEffect(() => {
    if (was.current.isSwitching && !isSwitching && was.current.inUse !== inUse) {
      announce(t(inUse === 'cli' ? 'engine.picker.changedCli' : 'engine.picker.changedDesktop'));
    }
    was.current = isSwitching ? { ...was.current, isSwitching } : { inUse, isSwitching };
  }, [inUse, isSwitching, t]);

  const authorize = (engine: ClaudeEngine) =>
    dialogs.open({
      kind: 'engineSignIn',
      instanceId: id,
      engine,
      onDone: () => void apply(engine),
    });
  const apply = async (engine: ClaudeEngine) => {
    const answer = await switchEngine(tabId, engine === own ? null : engine);
    if (answer === 'switching') showToast({ title: t('engine.picker.busy'), tone: 'warn' });
    else if (answer !== 'taken') {
      const refused = refusedEngine(answer.error);
      if (refused && answer.error.code === 'engine_not_authorized') authorize(refused);
      else showError(answer.error, { instanceId: id });
    }
  };
  const pick = (engine: ClaudeEngine) => {
    if (engine === inUse) return;
    const need = needOf(engines, engine);
    if (need?.kind === 'signIn' && engine === 'desktop') sides.beforeDesktop(desktop.open);
    else if (need) authorize(engine);
    else if (hasSaid(tabId)) setAsks(engine);
    else void apply(engine);
  };
  const asked = asks ? engineWho(t, engines[asks]) : null;
  const label = isSwitching
    ? tightenPunctuation(t('engine.picker.switching', { engine: spacedName(name) }))
    : name;

  return (
    <>
      <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
        <ChatTooltip
          content={who ? t('engine.picker.tip', { engine: name, email: who }) : name}
          isDisabled={isOpen}
        >
          <Button
            className={footer.control}
            aria-label={isSwitching ? label : t('engine.picker.is', { engine: name })}
            data-switching={isSwitching || undefined}
            data-kind="engine"
          >
            {isSwitching ? (
              <Spinner size="small" />
            ) : (
              <Glyph {...ICON_SM} className={footer.glyph} />
            )}
            <span className={footer.engineLabel}>{name}</span>
            <ChevronDown {...ICON_XS} className={footer.chevron} />
          </Button>
        </ChatTooltip>
        <ChatPopover placement="top end" offset={4} width={296}>
          <Menu
            aria-label={t('engine.picker.label')}
            className={`${menuClass} ${styles.menu}`}
            onAction={(key) => pick(key as ClaudeEngine)}
          >
            <MenuSection selectionMode="single" disallowEmptySelection selectedKeys={[inUse]}>
              <Header className={menuStyles.header}>{t('engine.picker.label')}</Header>
              {CLAUDE_ENGINES.map((engine) => {
                const RowGlyph = ENGINE_GLYPHS[engine];
                const standing = engineStateText(t, engines, engine);
                const isReady = engines[engine].state === 'ready';
                return (
                  <PickerRow
                    key={engine}
                    id={engine}
                    label={t(`engine.name.${engine}`)}
                    mark={<RowGlyph {...ICON_SM} />}
                    tag={engine === own ? t('engine.picker.default') : undefined}
                    standing={
                      isReady ? { text: engineWho(t, engines[engine]) ?? standing.text } : standing
                    }
                    isDisabled={isSwitching || !isStarted}
                  />
                );
              })}
            </MenuSection>
          </Menu>
        </ChatPopover>
      </MenuTrigger>
      <ConfirmDialog
        isOpen={asks !== null}
        title={t(asks === 'desktop' ? 'engine.picker.confirmDesktop' : 'engine.picker.confirmCli')}
        body={
          asked
            ? t('engine.picker.confirmBody', { email: asked })
            : t('engine.picker.confirmBodyNoEmail')
        }
        confirmLabel={t('engine.picker.confirm')}
        onOpenChange={(isAsked) => {
          if (!isAsked) setAsks(null);
        }}
        onConfirm={() => {
          if (asks) void apply(asks);
        }}
      />
    </>
  );
}

/** Something was said: switching takes up a conversation rather than a fresh start. */
function hasSaid(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  return (
    chat !== undefined && (chat.isRunning || chat.items.some((item) => item.kind !== 'worktree'))
  );
}
