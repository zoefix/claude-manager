import { Ellipsis, Flag, FlagOff, Pause, Play, Trash2 } from 'lucide-react';
import {
  type KeyboardEvent,
  type PointerEvent,
  type Ref,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { Button, Focusable, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import {
  meterSentence,
  readWords,
  resetShort,
  runOutShort,
  valueWords,
  windowLabel,
} from '@/features/quota/barWords';
import type { CardWindows } from '@/features/quota/quotaBars';
import type { ClaudeEngine, CrewMember } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { Tooltip } from '@/ui/Tooltip';
import { accountOf } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';
import { StatusRing } from '../people/StatusRing';
import { WorkerFace } from '../people/WorkerFace';
import { WorkerName } from '../people/WorkerName';
import { EngineFixButton } from '../ui/EngineFixButton';
import { useWhen } from '../useWhen';
import { isVerifier } from '../verify/fields';
import { VerifierMark } from '../verify/VerifierMark';
import { EngineMark } from './EngineMark';
import styles from './MemberCard.module.css';
import { type CardLook, canLead } from './model/cards';
import { cardSentence, lineWords } from './model/words';
import { CardQuota } from './quota/CardQuota';
import { SeatsStepper } from './SeatsStepper';
import { SpeedMark, useTierLabel } from './SpeedMark';

export interface MemberCardProps {
  ref?: Ref<HTMLButtonElement>;
  project: string;
  member: CrewMember;
  look: CardLook;
  windows: CardWindows;
  /** Nearly full: it takes no new work until a window resets, unless told to start anyway. */
  isHolding: boolean;
  isStarting: boolean;
  onStartAnyway: () => void;
  /** The speed above the standard one it asks Codex for. */
  speed: string | null;
  /** Its own engine, where the account works with the other. */
  engine: ClaudeEngine | null;
  /** The engine that waits for the person to authorize it. */
  fixes: ClaudeEngine | null;
  now: number;
  isOpen: boolean;
  isLifted: boolean;
  onOpen: () => void;
  onSeats: (seats: number) => void;
  onHold: (isHeld: boolean) => void;
  onLead: (isLead: boolean) => void;
  onRemove: () => void;
  onPointerDown: (event: PointerEvent<HTMLElement>) => void;
  onKeyDown: (event: KeyboardEvent<HTMLElement>) => void;
  /** How to move it with the keys, for a screen reader. */
  hintId: string;
}

/** Whether a line under `box` is cut short now, looked at again when its words change. */
function useIsCut(box: React.RefObject<HTMLElement | null>, words: string): boolean {
  const [isCut, setCut] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the words are what can change the fit.
  useLayoutEffect(() => {
    const parts = box.current?.querySelectorAll<HTMLElement>('[data-fits]') ?? [];
    setCut([...parts].some((part) => part.scrollWidth > part.clientWidth + 1));
  }, [box, words]);
  return isCut;
}

/**
 * One member: its tile ringed by how it stands, its name, who does it, one line, and the usage
 * that matters. Pressing it opens its settings; dragging it moves it; its seats and its menu come
 * with the pointer or the focus, in room that is theirs all along.
 */
export function MemberCard({
  ref,
  project,
  member,
  look,
  windows,
  isHolding,
  isStarting,
  onStartAnyway,
  speed,
  engine,
  fixes,
  now,
  isOpen,
  isLifted,
  onOpen,
  onSeats,
  onHold,
  onLead,
  onRemove,
  onPointerDown,
  onKeyDown,
  hintId,
}: MemberCardProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { clock } = useWhen();
  const body = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useImperativeHandle(ref, () => button.current as HTMLButtonElement);
  const [isMenuOpen, setMenuOpen] = useState(false);
  const line = lineWords(t, look, clock, format.list);
  const speedName = useTierLabel(member.worker, speed);
  const bars = [...windows.main, ...windows.extra];
  const relative = (at: number) => format.relative(at, now);
  const quota = [
    ...bars.map((bar) => meterSentence(t, bar, now, format.locale, relative)),
    ...(isHolding ? [t('crewPanels.quota.hold')] : []),
  ];
  // Each window in full: a stale one's card says when it was read in place of its reset.
  const resets = bars.map((bar) =>
    [
      windowLabel(t, bar),
      valueWords(t, bar),
      resetShort(t, bar, now, format.locale),
      runOutShort(t, bar, now),
      bar.isStale ? readWords(t, bar, relative) : '',
    ]
      .filter(Boolean)
      .join(' · '),
  );
  const account = accountOf(member.worker);
  const isCut = useIsCut(body, [member.name, member.workerName, line.text, ...resets].join('\n'));
  // A card named for what it does says so already.
  const marksVerifier =
    isVerifier(member) && member.name.trim() !== t('crew.verify.card.mark').trim();
  return (
    <li
      className={styles.card}
      data-card={member.id}
      data-state={look.state}
      data-open={isOpen || undefined}
      data-lifted={isLifted || undefined}
      data-busy={isMenuOpen || undefined}
      onPointerDown={(event) => {
        if ((event.target as HTMLElement).closest('[data-no-drag]')) return;
        onPointerDown(event);
      }}
    >
      <Tooltip
        content={
          <span className={styles.tip}>
            <span className={styles.tipName}>{member.name}</span>
            <span>{member.workerName}</span>
            <span>{[line.text, line.extra].filter(Boolean).join(' ')}</span>
            {resets.map((text) => (
              <span key={text}>{text}</span>
            ))}
          </span>
        }
        placement="top"
        isDisabled={!isCut || isOpen || isLifted || isMenuOpen}
      >
        <Focusable>
          <button
            ref={button}
            type="button"
            className={styles.open}
            aria-label={cardSentence(t, member, look, line, [
              ...(marksVerifier ? [t('crew.verify.card.mark')] : []),
              ...(speedName ? [t('crewLineup.speed.is', { tier: speedName })] : []),
              ...(engine ? [t('engine.crew.mark', { engine: t(`engine.name.${engine}`) })] : []),
              ...quota,
            ])}
            aria-haspopup="dialog"
            aria-expanded={isOpen}
            aria-describedby={hintId}
            onClick={onOpen}
            onKeyDown={onKeyDown}
          />
        </Focusable>
      </Tooltip>

      <div ref={body} className={styles.body}>
        <div className={styles.head}>
          <StatusRing
            isAsking={look.line.kind === 'asking'}
            isUnauthorized={
              look.line.kind === 'problem' && look.line.problem === 'needs_authorization'
            }
            state={look.state}
            running={look.running}
            seats={look.seats}
            size={38}
            className={styles.face}
          >
            <MemberAvatar project={project} member={member} size={38} />
          </StatusRing>
          <div className={styles.names}>
            <span className={styles.nameRow}>
              <span className={styles.name} data-fits="" aria-hidden="true">
                {member.name}
              </span>
              {marksVerifier && <VerifierMark isLabelled />}
            </span>
            <span className={styles.who}>
              <WorkerFace worker={member.worker} name={member.workerName} size={14} />
              <WorkerName
                worker={member.worker}
                name={member.workerName}
                className={styles.whoName}
                aria-hidden="true"
              />
              {speed !== null && speedName !== null && (
                <SpeedMark tier={speed} label={speedName} onPress={onOpen} />
              )}
              {engine !== null && account && (
                <EngineMark account={account} engine={engine} onPress={onOpen} />
              )}
            </span>
          </div>
        </div>
        <div className={styles.line} data-tone={line.tone}>
          <span className={styles.text} data-fits="" aria-hidden="true">
            {line.text}
          </span>
          {line.extra && fixes === null && (
            <span className={styles.extra} aria-hidden="true">
              {line.extra}
            </span>
          )}
          {fixes !== null && <EngineFixButton worker={member.worker} engine={fixes} />}
          <span className={styles.seatsRoom} />
        </div>
        <CardQuota windows={windows} now={now} />
        {isHolding && (
          <div className={styles.hold} data-no-drag="">
            <span className={styles.holdText} aria-hidden="true">
              {t('crewPanels.quota.holdShort')}
            </span>
            <Button
              className={styles.startAnyway}
              aria-label={t('crewPanels.quota.startAnywayFor', { name: member.name })}
              isPending={isStarting}
              onPress={onStartAnyway}
            >
              {t('crewPanels.quota.startAnyway')}
            </Button>
          </div>
        )}
      </div>

      <div className={styles.seats} data-no-drag="">
        <span className={styles.seatsRest} aria-hidden="true">
          <span className={styles.seatsUsed} data-some={look.running > 0 || undefined}>
            {look.running}
          </span>
          /{look.seats}
        </span>
        <SeatsStepper
          label={t(member.isLead ? 'crewLineup.seats.leadOf' : 'crewLineup.seats.of', {
            name: member.name,
          })}
          value={member.seats}
          onChange={onSeats}
          className={styles.stepper}
        />
      </div>

      <MenuTrigger isOpen={isMenuOpen} onOpenChange={setMenuOpen}>
        <Button
          className={styles.more}
          data-no-drag=""
          aria-label={t('crewLineup.card.more', { name: member.name })}
        >
          <Ellipsis aria-hidden="true" />
        </Button>
        <Menu
          aria-label={t('crewLineup.card.more', { name: member.name })}
          onAction={(key) => {
            if (key === 'hold') onHold(!member.isHeld);
            else if (key === 'lead') onLead(!member.isLead);
            else if (key === 'remove') onRemove();
          }}
        >
          <MenuItem id="hold" icon={member.isHeld ? <Play /> : <Pause />}>
            {t(member.isHeld ? 'crewLineup.card.resume' : 'crewLineup.card.hold')}
          </MenuItem>
          {canLead(member) && (
            <MenuItem id="lead" icon={member.isLead ? <FlagOff /> : <Flag />}>
              {t(member.isLead ? 'crewLineup.card.unlead' : 'crewLineup.card.lead')}
            </MenuItem>
          )}
          <MenuSeparator />
          <MenuItem id="remove" icon={<Trash2 />} isDestructive>
            {t('crewLineup.card.remove')}
          </MenuItem>
        </Menu>
      </MenuTrigger>
    </li>
  );
}
