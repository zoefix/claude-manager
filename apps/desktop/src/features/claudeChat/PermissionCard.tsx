import type { TFunction } from 'i18next';
import { CornerDownLeft } from 'lucide-react';
import { type ReactNode, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isWindows } from '@/lib/platform';
import { useCardDraft } from './cardDraft/cardDraftStore';
import { answerRequest } from './chatActions';
import type { ChatItem } from './chatModel';
import { DiffView } from './DiffView';
import type { FileTarget } from './fileLinks';
import { ChatButton } from './kit/ChatButton';
import { ICON_XS } from './kit/icons';
import { Markdown } from './Markdown';
import styles from './PermissionCard.module.css';
import { type CardLine, saidLines, subjectWords, withLines } from './permission/cardLines';
import { cardWords } from './permission/ownLines';
import { PermissionOptions, RuleNote } from './permission/PermissionOptions';
import { RefusalField, useRefusalNote } from './permission/RefusalNote';
import { PlanModeSelect } from './plan/PlanModeSelect';
import { PlanRecord, planText } from './plan/PlanRecord';
import {
  approvePlan,
  defaultPlanFollowMode,
  nearestOffered,
  offeredModes,
  type PlanFollowMode,
} from './plan/planFollowUp';
import { plansOnByItself } from './provider';
import { firstQuestion, QuestionCard } from './QuestionCard';
import { SessionCard } from './subSession/SessionCard';
import { useAgentName, useHasTabTerminal, useTabProvider } from './tabProvider';
import { inputDiff } from './toolActivity';
import { toolLabel, toolTarget } from './toolSummary';
import { ExpiredRow } from './transcript/SystemRows';
import { CardTab, useBoxTakesShortcut, usePrimaryShortcut } from './usePrimaryShortcut';
import { isRecord } from './wireValues';

export type RequestItem = Extract<ChatItem, { kind: 'request' }>;

export interface RequestCardProps {
  tabId: string;
  item: RequestItem;
  /** Its place among the cards waiting, from 1. Only the first takes the keyboard shortcut. */
  position: number;
  total: number;
  onLink: (url: string) => void;
}

/** Fields shown first, as they are, before the rest of what a call was given. */
const LEAD_FIELDS = ['command', 'file_path', 'url', 'path'] as const;

function permissionTitle(item: RequestItem, t: TFunction): string {
  const worded = item.words ? subjectWords(item.words, t) : null;
  const target = worded ?? toolTarget(item.input).short;
  const tool = toolLabel(item.tool);
  return target
    ? t('chat.permission.titleTarget', { tool, target })
    : t('chat.permission.title', { tool });
}

/**
 * What the plugin kept of an input too long to send whole: `truncated`, with the whole's size as
 * `totalBytes` from plugins that mark it.
 */
function cutInput(input: unknown): string | null {
  if (!isRecord(input) || typeof input.truncated !== 'string') return null;
  const keys = Object.keys(input);
  const isCut = keys.length === 1 || (keys.length === 2 && 'totalBytes' in input);
  return isCut ? input.truncated : null;
}

/** Everything the call was given, uncut: its command or path as such, the other fields under it. */
export function fullInput(input: unknown): string | null {
  if (input === undefined || input === null) return null;
  if (!isRecord(input)) return JSON.stringify(input, null, 2) ?? null;
  const { description: _description, ...rest } = input;
  const lead = LEAD_FIELDS.find((key) => typeof rest[key] === 'string' && rest[key] !== '');
  const fields = Object.entries(rest)
    .filter(([key]) => key !== lead)
    .map(([key, value]) => {
      const shown = typeof value === 'string' ? value : JSON.stringify(value, null, 2);
      return `${key}: ${shown ?? String(value)}`;
    });
  const parts = [lead ? String(rest[lead]) : '', fields.join('\n')].filter(Boolean);
  return parts.length > 0 ? parts.join('\n\n') : null;
}

/** ⌘↩ or Ctrl↩, on the button the keys press: not while they send what the message box holds. */
export function PrimaryKeys() {
  const isTaken = useBoxTakesShortcut();
  if (isTaken) return null;
  return (
    <span className={styles.keys} aria-hidden="true">
      {isWindows() ? 'Ctrl' : '⌘'}
      <CornerDownLeft {...ICON_XS} strokeWidth={2} />
    </span>
  );
}

/** `1/2` when more than one card waits; read out in words. */
export function CardPosition({ position, total }: { position: number; total: number }) {
  const { t } = useTranslation();
  if (total < 2) return null;
  const place = { current: position, total };
  return (
    <span className={styles.position}>
      <span aria-hidden="true">{t('chat.permission.position', place)}</span>
      <span className="visually-hidden">{t('chat.permission.positionLabel', place)}</span>
    </span>
  );
}

function Card({
  title,
  badge,
  children,
}: {
  title: string;
  badge: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className={styles.card} aria-label={title}>
      <div className={styles.title}>
        <span className={styles.dot} aria-hidden="true" />
        <h3 className={styles.heading}>{title}</h3>
        {badge}
      </div>
      {children}
    </section>
  );
}

/**
 * What is said of the request, under its title. The daemon's own words come a sentence a line, and
 * what a person must know before they say yes stands out among them.
 */
function Said({ item: { words, input } }: { item: RequestItem }) {
  const { t } = useTranslation();
  if (words) {
    return saidLines(words, t).map(({ text, isTelling }) => (
      <p key={text} className={styles.description} data-line data-telling={isTelling || undefined}>
        {text}
      </p>
    ));
  }
  const description = (input as { description?: unknown } | null)?.description;
  if (typeof description !== 'string' || !description) return null;
  return <p className={styles.description}>{description}</p>;
}

/** The change an edit makes, or all the call was given, for the person to read before saying yes. */
function InputDetails({
  tabId,
  tool,
  input,
  words,
}: {
  tabId: string;
  tool: string;
  input: unknown;
  words?: readonly CardLine[];
}) {
  const { t } = useTranslation();
  const hasTerminal = useHasTabTerminal(tabId);
  const name = useAgentName(tabId);
  const cut = cutInput(input);
  const diff = cut === null ? inputDiff(tool, input) : null;
  const given = diff ? null : (cut ?? fullInput(input));
  if (!diff && !given) return null;
  const text = given && words ? withLines(given, words, t) : given;
  return (
    <>
      {/* biome-ignore lint/a11y/useSemanticElements: a fieldset holds form controls; this is text. */}
      <div
        className={styles.details}
        data-diff={diff ? true : undefined}
        role="group"
        aria-label={t('chat.permission.details')}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
        tabIndex={0}
      >
        {diff ? <DiffView diff={diff} /> : <pre className={styles.detailText}>{text}</pre>}
      </div>
      {cut !== null && (
        <p className={styles.note}>
          {hasTerminal
            ? t('chat.permission.truncated')
            : t('codex.chat.permission.truncated', { name })}
        </p>
      )}
    </>
  );
}

function PlanApproval({ tabId, item, position, total, onLink }: RequestCardProps) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const plansOn = plansOnByItself(useTabProvider(tabId));
  const modes = offeredModes(item.thenModes);
  const [first] = useState<PlanFollowMode>(() =>
    nearestOffered(defaultPlanFollowMode(tabId), modes),
  );
  const [mode = first, setMode] = useCardDraft(tabId, item.id, 'mode');
  const approveButton = useRef<HTMLButtonElement>(null);
  const plan = planText(item.input);
  const isFirst = position === 1;
  const approve = () => approvePlan(tabId, item.id, mode);
  const refusal = useRefusalNote(tabId, item.id);
  // Without a word one that does not plan on by itself would do nothing.
  const canKeep = plansOn || refusal.words !== undefined;
  const keepWithNote = () => {
    if (canKeep) answerRequest(tabId, item.id, 'deny', refusal.words);
  };
  usePrimaryShortcut(approveButton, isFirst && !refusal.isOpen, approve);

  return (
    <Card
      title={t('chat.planApproval.title', { name })}
      badge={<CardPosition position={position} total={total} />}
    >
      {plan && (
        <div className={styles.plan}>
          <Markdown text={plan} onLink={onLink} />
        </div>
      )}
      <div className={styles.actions} data-sticky>
        {refusal.isOpen ? (
          <>
            {/* In the bar that stays in sight, however long the plan is. */}
            <RefusalField
              note={refusal}
              label={t('chat.planApproval.noteLabel', { name })}
              placeholder={t(
                plansOn
                  ? 'chat.planApproval.notePlaceholder'
                  : 'codex.chat.planApproval.notePlaceholder',
              )}
              onSend={keepWithNote}
            />
            <div className={styles.refuse}>
              <ChatButton onPress={() => refusal.setIsOpen(false)}>{t('common.back')}</ChatButton>
            </div>
            <div className={styles.accept}>
              <ChatButton variant="primary" isDisabled={!canKeep} onPress={keepWithNote}>
                {t('chat.planApproval.keepPlanning')}
              </ChatButton>
            </div>
          </>
        ) : (
          <>
            <div className={styles.refuse}>
              <ChatButton onPress={() => answerRequest(tabId, item.id, 'deny')}>
                {t(plansOn ? 'chat.planApproval.keepPlanning' : 'codex.chat.planApproval.leave')}
              </ChatButton>
              <ChatButton variant="ghost" onPress={() => refusal.setIsOpen(true)}>
                {t('chat.planApproval.keepWithNote')}
              </ChatButton>
            </div>
            <div className={styles.accept}>
              <PlanModeSelect tabId={tabId} modes={modes} mode={mode} onChange={setMode} />
              <ChatButton ref={approveButton} variant="primary" onPress={approve}>
                {t('chat.planApproval.approve')}
                {isFirst && <PrimaryKeys />}
              </ChatButton>
            </div>
          </>
        )}
      </div>
    </Card>
  );
}

function PermissionAsk({ tabId, item, position, total }: RequestCardProps) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const refusal = useRefusalNote(tabId, item.id);
  const allowButton = useRef<HTMLButtonElement>(null);
  const isFirst = position === 1;

  const allow = () => answerRequest(tabId, item.id, 'allow');
  // Today's refusal: the call is refused and the agent goes on, told why when a note was written.
  const deny = () => answerRequest(tabId, item.id, 'deny');
  const denyWithNote = () => answerRequest(tabId, item.id, 'deny', refusal.words);
  usePrimaryShortcut(allowButton, isFirst && !refusal.isOpen, allow);

  return (
    <Card
      title={permissionTitle(item, t)}
      badge={<CardPosition position={position} total={total} />}
    >
      <Said item={item} />
      <InputDetails tabId={tabId} tool={item.tool} input={item.input} words={item.words} />
      {refusal.isOpen && (
        <RefusalField
          note={refusal}
          label={t('chat.permission.reasonLabel', { name })}
          placeholder={t('chat.permission.reasonPlaceholder')}
          onSend={denyWithNote}
        />
      )}
      {!refusal.isOpen && <RuleNote tabId={tabId} item={item} />}
      <div className={styles.actions}>
        {refusal.isOpen ? (
          <>
            <div className={styles.refuse}>
              <ChatButton onPress={() => refusal.setIsOpen(false)}>{t('common.back')}</ChatButton>
            </div>
            <div className={styles.accept}>
              <ChatButton variant="danger" onPress={denyWithNote}>
                {t('chat.permission.denySend')}
              </ChatButton>
            </div>
          </>
        ) : (
          <>
            <div className={styles.refuse}>
              <ChatButton onPress={deny}>{t('chat.deny')}</ChatButton>
              <ChatButton variant="ghost" onPress={() => refusal.setIsOpen(true)}>
                {t('chat.permission.denyWithReason')}
              </ChatButton>
            </div>
            <div className={styles.accept}>
              <PermissionOptions tabId={tabId} item={item} />
              <ChatButton ref={allowButton} variant="primary" onPress={allow}>
                {t('chat.allow')}
                {isFirst && <PrimaryKeys />}
              </ChatButton>
            </div>
          </>
        )}
      </div>
    </Card>
  );
}

/** Anything Claude Code would have asked in the terminal; only the person answers it. */
export function RequestCard(props: RequestCardProps) {
  return (
    <CardTab.Provider value={props.tabId}>
      <CardBody {...props} />
    </CardTab.Provider>
  );
}

function CardBody(props: RequestCardProps) {
  const { tabId, item, position, total } = props;
  if (item.request === 'question') {
    return (
      <QuestionCard
        tabId={tabId}
        item={item}
        isFirst={position === 1}
        badge={<CardPosition position={position} total={total} />}
        keys={position === 1 ? <PrimaryKeys /> : null}
      />
    );
  }
  if (item.request === 'plan') return <PlanApproval {...props} />;
  if (item.request === 'session') return <SessionCard {...props} />;
  return <PermissionAsk {...props} />;
}

/** What the card asked, for an answer that did not stand: its question, never its yes. */
function askedOf(item: RequestItem, name: string, t: TFunction): string {
  if (item.request === 'question') {
    return firstQuestion(item, t) ?? t('chat.question.label', { name });
  }
  return item.request === 'plan'
    ? t('chat.planApproval.title', { name })
    : permissionTitle(item, t);
}

/** The head of an answered plan's record. One that did not stand says only that it is the plan. */
function planHead(item: RequestItem, t: TFunction): string {
  if (item.state === 'moved' || item.settled) return t('chat.plan.title');
  if (item.state !== 'allowed') return t('chat.planApproval.recordKept');
  const approved = t('chat.planApproval.recordApproved');
  if (!item.planMode) return approved;
  const mode = t('chat.planApproval.recordMode', { mode: t(`chat.mode.${item.planMode}`) });
  return `${approved} · ${mode}`;
}

const NO_LINK = () => {};

/** What a settled question left in the conversation. */
export function SettledRequest({
  tabId,
  item,
  onLink = NO_LINK,
  onPath,
  onShowTerminal,
}: {
  /** The conversation it is in. */
  tabId?: string;
  item: RequestItem;
  onLink?: (url: string) => void;
  onPath?: (target: FileTarget) => void;
  /** Shows the conversation's terminal, where a card that expired is asked now. */
  onShowTerminal?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const record =
    item.request === 'plan' ? (
      <PlanRecord
        head={planHead(item, t)}
        note={item.state === 'denied' ? item.summary : ''}
        input={item.input}
        onLink={onLink}
        onPath={onPath}
      />
    ) : null;
  if (item.state === 'moved') {
    return (
      <div className={styles.overruled}>
        {item.isExpired ? (
          <ExpiredRow onShowTerminal={onShowTerminal} />
        ) : (
          <p className={styles.settled}>{t('chat.permissionMoved')}</p>
        )}
        {record}
      </div>
    );
  }
  const overruled = item.settled;
  if (overruled) {
    // The terminal asks the question again, so the answer given here is worth keeping in sight.
    const answer = overruled.outcome === 'ask' && item.request === 'question' ? item.summary : '';
    return (
      <div className={styles.overruled}>
        <p className={styles.settled}>
          <span>{askedOf(item, name, t)} </span>
          {answer && <strong className={styles.answer}>{answer}</strong>}
        </p>
        {record}
      </div>
    );
  }
  if (item.request === 'question') {
    if (item.state === 'denied') {
      return <p className={styles.settled}>{t('chat.question.dismissed')}</p>;
    }
    const asked = firstQuestion(item, t);
    return (
      <p className={styles.settled}>
        {asked && <span>{asked} </span>}
        <strong className={styles.answer}>{cardWords(item.summary, item.words ?? [], t)}</strong>
      </p>
    );
  }
  if (record) return record;
  // A plain yes says nothing; a yes that is remembered says for how long.
  if (item.state === 'allowed' && item.summary) {
    return (
      <p className={styles.settled}>{t('chat.permission.remembered', { option: item.summary })}</p>
    );
  }
  return null;
}
