import {
  Clock3,
  FilePenLine,
  ListTodo,
  ShieldAlert,
  ShieldCheck,
  ShieldX,
  Sparkles,
} from 'lucide-react';
import { type ReactNode, useEffect, useState } from 'react';
import { Button, Menu, MenuSection, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { create } from 'zustand';
import { shortcutLabel } from '@/lib/platform';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import { type ChatMode, type ChatState, isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import { ChatMenuHeader, ChatMenuItem, ChatPopover, menuClass } from './kit/ChatMenu';
import { ChatTooltip } from './kit/ChatTooltip';
import { ConfirmDialog } from './kit/ConfirmDialog';
import { ICON_XS } from './kit/icons';
import { keepOnceUsed, pickMode, type SwitchResult, switchMode } from './modeControl';
import { modeDetail } from './modeDetails';
import styles from './PromptFooter.module.css';
import { listsModes, switchesWithNextMessage } from './provider';
import { hasTabTerminal, tabProvider, useTabProvider } from './tabProvider';
import { modeAhead, nextModeOf } from './viewer/daemonControls';

const ORDER: readonly ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypass'];
const GLYPH = { size: 15, strokeWidth: 1.75, 'aria-hidden': true } as const;
const ICONS: Record<ChatMode, ReactNode> = {
  default: <ShieldCheck {...GLYPH} />,
  acceptEdits: <FilePenLine {...GLYPH} />,
  plan: <ListTodo {...GLYPH} />,
  auto: <Sparkles {...GLYPH} />,
  bypass: <ShieldAlert {...GLYPH} />,
  dontAsk: <ShieldX {...GLYPH} />,
};

/**
 * Shift+Tab walks the modes the way it does in the terminal; bypass is never one key away, and
 * from a mode that is not here the first step leads to `default`.
 */
const CYCLE: readonly ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto'];

export function nextMode(mode: ChatMode, cycle: readonly ChatMode[] = CYCLE): ChatMode {
  const at = cycle.indexOf(mode);
  return cycle[(at + 1) % cycle.length] ?? 'default';
}

/** Those of the cycle the tab's conversation has: all of them, unless its agent lists its own. */
function cycleOf(tabId: string): readonly ChatMode[] {
  if (!listsModes(tabProvider(tabId))) return CYCLE;
  const own = useChatStore.getState().viewers[tabId]?.viewer.controls.modes;
  return CYCLE.filter((mode) => own?.includes(mode));
}

/** What to tell the person of a switch that did not go through; none for one that did. */
function problemOf(tabId: string, result: SwitchResult) {
  switch (result) {
    case 'busy':
      return 'chat.mode.busy';
    case 'switching':
      return 'chat.mode.stillSwitching';
    case 'asking':
      return 'chat.mode.asking';
    case 'failed':
      return hasTabTerminal(tabId) ? 'chat.mode.failed' : 'codex.chat.mode.failed';
    default:
      return null;
  }
}

interface Leaving {
  target: ChatMode;
  /** Picked from the menu, rather than reached with Shift+Tab. */
  isPick: boolean;
}

/** The way out of full access each tab's person is asked about first, as its tasks would stop. */
const useLeaving = create<{ tabs: Readonly<Record<string, Leaving>> }>()(() => ({ tabs: {} }));

function askToLeave(tabId: string, leaving: Leaving | null): void {
  useLeaving.setState(({ tabs: { [tabId]: _was, ...tabs } }) => ({
    tabs: leaving ? { ...tabs, [tabId]: leaving } : tabs,
  }));
}

function runningTasks(chat: ChatState | undefined): number {
  return chat?.tasks.filter((task) => task.state === 'running').length ?? 0;
}

/** Leaving full access now starts Claude again, which ends its background tasks. */
function wouldStopTasks(tabId: string): boolean {
  if (switchesWithNextMessage(tabProvider(tabId))) return false;
  const chat = useChatStore.getState().chats[tabId];
  // Refused while a turn runs, or while another switch is on its way: nothing stops then.
  return chat?.mode === 'bypass' && !chat.switchingMode && !isBusy(chat) && runningTasks(chat) > 0;
}

/**
 * Shift+Tab: one step on from where the tab is headed. Gives what to tell the person, if
 * anything: a mode the CLI does not offer is stepped over, which is no failure.
 */
export async function cycleMode(tabId: string) {
  const target = nextMode(modeAhead(tabId), cycleOf(tabId));
  if (!wouldStopTasks(tabId)) return stepTo(tabId, target);
  askToLeave(tabId, { target, isPick: false });
  return null;
}

async function stepTo(tabId: string, target: ChatMode) {
  const before = nextModeOf(tabId);
  const result = await switchMode(tabId, target);
  const now = nextModeOf(tabId);
  const hasMoved = now !== before;
  if (now && hasMoved) keepOnceUsed(tabId, now);
  return result === 'failed' && hasMoved ? null : problemOf(tabId, result);
}

/** The permission mode of this tab, as Shift+Tab sets it in the terminal; its name alone in the row. */
export function ModePicker({
  tabId,
  isOpen,
  onOpenChange,
  isFolded = false,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** Only its mark shows: the tooltip says the word. */
  isFolded?: boolean;
}) {
  const { t } = useTranslation();
  const mode = useChatStore((state) => state.chats[tabId]?.mode ?? 'default');
  // Into or out of full access a new `claude` starts: the picker waits for it.
  const switching = useChatStore((state) => state.chats[tabId]?.switchingMode ?? null);
  const shown = switching ?? mode;
  const provider = useTabProvider(tabId);
  // One that only waits for the next message is the one picked, and can be picked over.
  const isAnytime = switchesWithNextMessage(provider);
  const isHeld = switching !== null && !isAnytime;
  const current = isAnytime ? shown : mode;
  const isWorking = useChatStore((state) => isBusy(state.chats[tabId]));
  const own = useChatStore((state) => state.viewers[tabId]?.viewer.controls.modes);
  const offered = listsModes(provider)
    ? ORDER.filter((item) => item === shown || own?.includes(item))
    : // Nobody can switch to it, so it is listed only while Claude is in it.
      mode === 'dontAsk'
      ? [mode, ...ORDER]
      : ORDER;
  const name = t(`chat.mode.${shown}`);
  const label = isHeld ? t('chat.mode.switching', { mode: name }) : name;
  const next = switching !== null && isAnytime ? t('codex.chat.next.from') : null;
  const [confirmsBypass, setConfirmsBypass] = useState(false);
  const running = useChatStore((state) => runningTasks(state.chats[tabId]));
  const leaving = useLeaving((state) => state.tabs[tabId] ?? null);
  // A question left open when the tab goes off the screen is not asked again when it is back.
  useEffect(() => () => askToLeave(tabId, null), [tabId]);

  const apply = async (target: ChatMode) => {
    const result = await pickMode(tabId, target);
    // A relaunch that failed says so in the conversation itself.
    if (result === 'failed' && !isAnytime && (target === 'bypass' || mode === 'bypass')) return;
    const problem = problemOf(tabId, result);
    if (problem) showToast({ title: t(problem), tone: 'warn' });
  };
  const pick = (target: ChatMode) => {
    if (target === current) return;
    if (target === 'bypass') setConfirmsBypass(true);
    else if (wouldStopTasks(tabId)) askToLeave(tabId, { target, isPick: true });
    else void apply(target);
  };
  const leave = async ({ target, isPick }: Leaving) => {
    if (isPick) return apply(target);
    const problem = await stepTo(tabId, target);
    if (problem) showToast({ title: t(problem), tone: 'warn' });
  };

  // There is none to show, nor to change from, until the CLI's own is known.
  const isKnown = useChatStore((state) => state.chats[tabId]?.isModeKnown !== false);
  if (!isKnown && switching === null) return null;
  const rows = offered.map((item) => (
    <ChatMenuItem
      key={item}
      id={item}
      label={t(`chat.mode.${item}`)}
      description={t(modeDetail(provider, item))}
    />
  ));
  return (
    <>
      <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
        <ChatTooltip
          content={isFolded ? `${t('chat.mode.label')} · ${label}` : t('chat.mode.label')}
          description={
            next
              ? t('codex.chat.next.modeUntil', { now: t(`chat.mode.${mode}`), next: name })
              : undefined
          }
          keys={shortcutLabel('⇧⌘M')}
          isDisabled={isOpen}
        >
          <Button
            className={styles.control}
            aria-label={next ? `${name} · ${next}` : label}
            aria-busy={isHeld || undefined}
            isDisabled={isHeld}
            // While full access is still in force it shows, whatever comes next.
            data-danger={shown === 'bypass' || (isAnytime && mode === 'bypass') || undefined}
            data-switching={isHeld || undefined}
          >
            <span className={styles.modeIcon}>
              {isHeld ? <Spinner size="small" /> : ICONS[shown]}
            </span>
            <span className={styles.modeLabel}>{label}</span>
            {next && (
              <span className={styles.next}>
                <Clock3 {...ICON_XS} className={styles.nextMark} />
                <span className={styles.nextWords}>· {next}</span>
              </span>
            )}
          </Button>
        </ChatTooltip>
        <ChatPopover placement="top end" offset={4} width={280}>
          <Menu
            aria-label={t('chat.mode.label')}
            className={menuClass}
            selectionMode="single"
            disallowEmptySelection
            selectedKeys={[current]}
            onAction={(key) => pick(String(key) as ChatMode)}
          >
            {isAnytime ? (
              <MenuSection aria-label={t('chat.mode.label')}>
                {isWorking && <ChatMenuHeader>{t('codex.chat.next.mode')}</ChatMenuHeader>}
                {rows}
              </MenuSection>
            ) : (
              rows
            )}
          </Menu>
        </ChatPopover>
      </MenuTrigger>
      <ConfirmDialog
        isOpen={confirmsBypass}
        title={t('chat.mode.bypassTitle')}
        body={
          isAnytime
            ? t('codex.chat.mode.bypassBody')
            : running > 0
              ? t('chat.mode.bypassBodyTasks', { count: running })
              : t('chat.mode.bypassBody')
        }
        confirmLabel={t('chat.mode.bypassConfirm')}
        isDanger
        onOpenChange={setConfirmsBypass}
        onConfirm={() => void apply('bypass')}
      />
      <ConfirmDialog
        isOpen={leaving !== null}
        title={t('chat.mode.leaveTitle')}
        body={t('chat.mode.leaveBody', {
          count: running,
          mode: t(`chat.mode.${leaving?.target ?? 'default'}`),
        })}
        confirmLabel={t('chat.mode.leaveConfirm')}
        isDanger
        onOpenChange={(isAsked) => !isAsked && askToLeave(tabId, null)}
        onConfirm={() => {
          if (leaving) void leave(leaving);
        }}
      />
    </>
  );
}
