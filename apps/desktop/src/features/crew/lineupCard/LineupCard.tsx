import { Plus } from 'lucide-react';
import { useEffect, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewLineups, useCrewProjects } from '@/ipc/crewQueries';
import type { CrewLineup } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { AddMember } from '../lineup/AddMember';
import { firstWorker } from '../lineup/model/cards';
import { freeName } from '../lineup/model/names';
import { PRESET_LOOK, type PresetId } from '../lineup/presets';
import { sortOf, workerOf } from '../model/workers';
import { FacesTogether } from '../people/WorkerFace';
import { useWorkers } from '../useWorkers';
import { cardsAfter, verifierBalance } from '../verify/balance';
import { withVerifier } from '../verify/fields';
import { VerifierHint } from '../verify/VerifierHint';
import { existingOf, withCard, without, withSeats, withWorker } from './draft';
import styles from './LineupCard.module.css';
import { LineupLine } from './LineupLine';
import { LineupRow } from './LineupRow';
import { useInViewMark } from './reveal';
import { useLineupDecision } from './useLineupDecision';

/** The goal's newest lineup, when it came after a superseded one. */
export function newerOf(
  lineup: CrewLineup,
  all: readonly CrewLineup[] | undefined,
): string | undefined {
  if (lineup.state !== 'superseded') return undefined;
  return (all ?? [])
    .filter((each) => each.goal === lineup.goal && each.createdAt > lineup.createdAt)
    .toSorted((a, b) => b.createdAt.localeCompare(a.createdAt))[0]?.id;
}

/**
 * 駕駛員's proposal where it made it: its sentence, a line per member with why and who, and
 * 套用／先不要. Decided, it folds into one quiet line.
 */
export function LineupCard({
  lineup: given,
  isNew = false,
  isReadOnly = false,
  isPinned = false,
}: {
  lineup: CrewLineup;
  /** 駕駛員 made it just now: it comes in gently. */
  isNew?: boolean;
  /** Watched from elsewhere: it shows, nothing on it can be changed. */
  isReadOnly?: boolean;
  /** The copy above the box: it is not the conversation's card, which the pin watches for. */
  isPinned?: boolean;
}) {
  const { t } = useTranslation();
  const headingId = useId();
  const now = useNow(30_000);
  const { data: lineups } = useCrewLineups(given.project);
  const { data: projects } = useCrewProjects();
  const { workers: live } = useWorkers();
  // As the list has it now; a conversation may still hold an older one.
  const lineup = lineups?.find((each) => each.id === given.id) ?? given;
  const decision = useLineupDecision(lineup);
  const { draft, setDraft } = decision;
  const workers = live ?? lineup.workers;
  const members = projects?.find((each) => each.id === lineup.project)?.members ?? [];
  const proposed = draft.cards.map((card) => card.member);
  const isPending = lineup.state === 'pending';
  const isEditable = isPending && !isReadOnly;
  const box = useInViewMark(lineup.id, isPending && !isPinned);
  const line = useRef<HTMLDivElement>(null);
  const hadFocus = useRef(false);
  const rows = useListMotion(draft.cards, (card) => card.key);

  // Decided while the keyboard was on the card: it goes on to the line the card folds into.
  useEffect(() => {
    if (isPending || !hadFocus.current) return;
    hadFocus.current = false;
    line.current?.focus({ preventScroll: true });
  }, [isPending]);

  const balance = verifierBalance(cardsAfter(members, proposed));

  const add = (preset: PresetId, isVerifying = false) => {
    const used = draft.cards.map((card) => ({
      id: card.key,
      name: card.member.name,
      avatar: { kind: 'text', text: '', color: 'slate' } as const,
      worker: card.member.worker,
      workerName: '',
      seats: 1,
    }));
    const first = firstWorker(workers, [...members, ...used]);
    if (!first) return;
    const name = freeName(
      isVerifying ? t('crew.verify.card.mark') : t(`crewLineup.preset.${preset}.name`),
      [...members, ...used].map((each) => each.name),
    );
    const card = {
      name,
      worker: first.worker,
      avatar: { kind: 'icon', ...PRESET_LOOK[preset] },
      seats: 1,
    } as const;
    setDraft(withCard(draft, withVerifier(card, isVerifying)));
  };

  return (
    <div
      ref={box}
      className={styles.box}
      data-lineup={isPinned ? undefined : lineup.id}
      onFocusCapture={() => {
        hadFocus.current = isPending;
      }}
      onBlurCapture={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          hadFocus.current = false;
        }
      }}
    >
      <Collapse isOpen={isPending}>
        <section
          className={styles.card}
          data-arrived={isNew || undefined}
          data-pinned={isPinned || undefined}
          aria-label={t('crewLineup.lineup.title')}
        >
          <p
            id={headingId}
            className={styles.intro}
            tabIndex={-1}
            data-lineup-heading={isPinned ? undefined : ''}
          >
            {lineup.intro}
          </p>
          <FacesTogether workers={[...members, ...proposed]}>
            <ul className={styles.rows} {...rows.listProps}>
              {rows.entries.map((entry) => {
                const card = entry.item;
                return (
                  <LineupRow
                    key={entry.key}
                    project={lineup.project}
                    card={card}
                    before={existingOf(card, members)}
                    workers={workers}
                    now={now}
                    isEditable={isEditable && !entry.isExiting}
                    onWorker={(worker) => {
                      const from = workerOf(workers, card.member.worker);
                      const keepsChoices = from ? sortOf(from) === sortOf(worker) : false;
                      setDraft(withWorker(draft, card.key, worker.worker, keepsChoices));
                    }}
                    onSeats={(seats) => setDraft(withSeats(draft, card.key, seats))}
                    onRemove={() => setDraft(without(draft, card.key))}
                    motion={rows.rowProps(entry)}
                  />
                );
              })}
            </ul>
          </FacesTogether>
          {balance && (
            <VerifierHint
              balance={balance}
              onAdd={isEditable ? () => add('review', true) : undefined}
            />
          )}
          {isEditable && (
            <div className={styles.actions}>
              <AddMember className={styles.add} onPick={add}>
                <Plus aria-hidden="true" />
              </AddMember>
              <span className={styles.spacer} />
              <Button
                variant="plain"
                size="small"
                isPending={decision.isDismissing}
                isDisabled={decision.isApplying}
                onPress={decision.dismiss}
              >
                {t('crewLineup.lineup.dismiss')}
              </Button>
              <Button
                variant="primary"
                size="small"
                isPending={decision.isApplying}
                isDisabled={decision.isDismissing || draft.cards.length === 0}
                onPress={decision.apply}
              >
                {t('crewLineup.lineup.apply')}
              </Button>
            </div>
          )}
        </section>
      </Collapse>
      <Collapse isOpen={!isPending}>
        <LineupLine ref={line} lineup={lineup} newer={newerOf(lineup, lineups)} />
      </Collapse>
    </div>
  );
}
