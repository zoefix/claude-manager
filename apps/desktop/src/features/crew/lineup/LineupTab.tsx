import { Plus } from 'lucide-react';
import { type KeyboardEvent, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { barsOf, cardWindows } from '@/features/quota/quotaBars';
import { useCrewGoals, useCrewOpenTasks, useCrewWorkers } from '@/ipc/crewQueries';
import type { CrewMember, CrewProject } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useNow } from '@/lib/useFormat';
import { announce } from '@/ui/LiveRegion';
import { needsAuthorization } from '../model/engines';
import { hasEngines, workerOf } from '../model/workers';
import { InfoTip } from '../ui/InfoTip';
import { useEngineOf, useWorkers } from '../useWorkers';
import { AddMember } from './AddMember';
import { type EditorPanel, MemberEditor } from './editor/MemberEditor';
import { inOrder } from './edits/memberPatch';
import { useShownProject } from './edits/overlays';
import { useCrewEdits } from './edits/useCrewEdits';
import { HostCard } from './host/HostCard';
import { Legend } from './Legend';
import styles from './LineupTab.module.css';
import { MemberCard } from './MemberCard';
import { firstWorker, holdsNewStarts, lookOf } from './model/cards';
import { MAX_MEMBERS } from './model/limits';
import { freeName } from './model/names';
import { speedOf } from './model/tiers';
import { useCardDrag } from './motion/useCardDrag';
import { useCardMotion } from './motion/useCardMotion';
import { PRESET_LOOK, type PresetId } from './presets';
import { useLeadSwitch } from './useLeadSwitch';
import { useRemoveMember } from './useRemoveMember';
import { useStartAnyway } from './useStartAnyway';

interface Editing {
  id: string;
  panel: EditorPanel;
  /** Just made without a name of its own. */
  isUnnamed?: boolean;
}

const HINT_ID = 'crew-card-hint';

/** How many cards stand side by side in this card's group. */
function columnsAt(card: HTMLElement): number {
  const cards = [...(card.parentElement?.children ?? [])] as HTMLElement[];
  const top = cards[0]?.offsetTop;
  const inRow = cards.filter((each) => each.offsetTop === top).length;
  return Math.max(1, inRow);
}

/** `order`, with the cards of the group in hand as they would be once let go. */
function asCarried(members: readonly CrewMember[], order: readonly string[] | undefined) {
  if (!order) return members;
  const held = new Set(order);
  const queue = order.flatMap((id) => members.find((member) => member.id === id) ?? []);
  return members.map((member) => (held.has(member.id) ? (queue.shift() ?? member) : member));
}

/**
 * 陣容: this computer on top, then one card per member, leads in a row of their own. A card opens
 * its settings beside it; everything keeps itself.
 */
export function LineupTab({ project: given }: { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const now = useNow(30_000);
  const { workers, workerFor } = useWorkers();
  const engineOf = useEngineOf();
  const { data: signIns } = useCrewWorkers();
  const startAnyway = useStartAnyway();
  const { data: tasks } = useCrewOpenTasks(project.id);
  const { data: goals } = useCrewGoals(project.id);
  const edits = useCrewEdits(project.id);
  const removeMember = useRemoveMember(project, edits);
  const setLead = useLeadSwitch(project, edits);
  const [editing, setEditing] = useState<Editing | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());

  const move = (id: string, before: string | undefined) => {
    edits.move(id, before);
    const group = project.members.filter(
      (each) => Boolean(each.isLead) === Boolean(project.members.find((m) => m.id === id)?.isLead),
    );
    const rest = group.filter((each) => each.id !== id);
    const at = before === undefined ? rest.length : rest.findIndex((each) => each.id === before);
    announce(
      t('crewLineup.card.moved', {
        name: project.members.find((each) => each.id === id)?.name ?? '',
        position: at + 1,
        total: group.length,
      }),
    );
  };
  const { drag, start, takesClick, carried } = useCardDrag({ onMove: move });

  const members = asCarried(inOrder(project.members), drag?.order);
  const leads = members.filter((member) => member.isLead);
  const others = members.filter((member) => !member.isLead);
  useCardMotion(
    box,
    project.id,
    members.map((member) => `${member.id}${member.isLead ? '!' : ''}`).join(' '),
    carried,
  );

  // The editor points at the card wherever it is laid out, and goes with it.
  const edited = members.find((member) => member.id === editing?.id);
  const triggerRef = useMemo(
    () => ({
      get current() {
        return editing ? (buttons.current.get(editing.id) ?? null) : null;
      },
    }),
    [editing],
  );
  // One just made may take a moment to come; one that was here and is not any more is gone.
  const seen = useRef<string | null>(null);
  if (edited) seen.current = edited.id;
  const isGone = editing !== null && edited === undefined && seen.current === editing.id;
  useEffect(() => {
    if (isGone) setEditing(null);
  }, [isGone]);

  const add = async (preset: PresetId) => {
    const first = firstWorker(workers ?? [], project.members);
    if (!first) return;
    const name = freeName(
      t(`crewLineup.preset.${preset}.name`),
      project.members.map((each) => each.name),
    );
    const made = await edits.add({
      name,
      worker: first.worker,
      avatar: { kind: 'icon', ...PRESET_LOOK[preset] },
      seats: 1,
    });
    if (!made) return;
    setEditing(
      preset === 'custom'
        ? { id: made.id, panel: 'main', isUnnamed: true }
        : { id: made.id, panel: 'who' },
    );
    buttons.current.get(made.id)?.scrollIntoView?.({ block: 'nearest' });
  };

  const onKeyDown = (member: CrewMember) => (event: KeyboardEvent<HTMLElement>) => {
    const isSideways = event.key === 'ArrowLeft' || event.key === 'ArrowRight';
    if (!isSideways && event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    if (event.metaKey || event.ctrlKey || event.shiftKey) return;
    const card = event.currentTarget.closest<HTMLElement>('[data-card]');
    if (!card) return;
    const group = member.isLead ? leads : others;
    const forward = event.key === 'ArrowRight' || event.key === 'ArrowDown';
    const step = (isSideways ? 1 : columnsAt(card)) * (forward ? 1 : -1);
    const from = group.findIndex((each) => each.id === member.id);
    if (event.altKey) {
      const to = Math.min(group.length - 1, Math.max(0, from + step));
      if (to !== from) {
        const rest = group.filter((each) => each.id !== member.id);
        move(member.id, rest[to]?.id);
        window.setTimeout(() => buttons.current.get(member.id)?.focus(), 0);
      }
    } else {
      const next = members[members.findIndex((each) => each.id === member.id) + step];
      if (next) buttons.current.get(next.id)?.focus();
    }
    event.preventDefault();
  };

  const card = (member: CrewMember) => {
    const worker = workerFor(member);
    const isOther =
      member.engine !== undefined &&
      hasEngines(member.worker) &&
      member.engine !== engineOf(member.worker, undefined);
    const look = lookOf({ member, worker, tasks: tasks ?? [], goals: goals ?? [], now });
    const isHolding =
      (look.state === 'ready' || look.state === 'working') &&
      holdsNewStarts(workerOf(signIns, member.worker), engineOf(member.worker, member.engine));
    return (
      <MemberCard
        key={member.id}
        ref={(element) => {
          if (element) buttons.current.set(member.id, element);
          else buttons.current.delete(member.id);
        }}
        project={project.id}
        member={member}
        look={look}
        windows={cardWindows(barsOf(worker, now))}
        isHolding={isHolding}
        isStarting={startAnyway.isStarting(member.worker)}
        onStartAnyway={() => startAnyway.start(member.worker)}
        speed={speedOf(member, worker)}
        engine={isOther ? (member.engine ?? null) : null}
        fixes={needsAuthorization(worker) ? engineOf(member.worker, member.engine) : null}
        now={now}
        isOpen={editing?.id === member.id}
        isLifted={drag?.card === member.id}
        onOpen={() => {
          if (takesClick()) setEditing({ id: member.id, panel: 'main' });
        }}
        onSeats={(seats) => edits.patch(member.id, { seats }, { waits: true })}
        onHold={(isHeld) => edits.hold(member.id, isHeld)}
        onLead={(isLead) => setLead(member, isLead)}
        onRemove={() => removeMember(member)}
        onPointerDown={(event) => start(member.id, event)}
        onKeyDown={onKeyDown(member)}
        hintId={HINT_ID}
      />
    );
  };

  const canAdd = project.members.length < MAX_MEMBERS && (workers?.length ?? 0) > 0;
  return (
    <div className={styles.page} data-dragging={drag ? '' : undefined}>
      <div className={styles.scroll} data-lineup-scroll="">
        <div ref={box} className={styles.box}>
          <HostCard />

          {leads.length > 0 && (
            <section className={styles.section} aria-labelledby="crew-leads">
              <h3 id="crew-leads" className={styles.label}>
                {t('crewLineup.leads')}
              </h3>
              <ul className={styles.grid} data-leads="">
                {leads.map(card)}
              </ul>
            </section>
          )}

          <section className={styles.section} aria-labelledby="crew-members">
            <div className={styles.head}>
              <h3 id="crew-members" className={styles.label}>
                {t('crewLineup.members')}
              </h3>
              <InfoTip label={t('crewLineup.about.label')}>
                <Legend />
              </InfoTip>
            </div>
            {others.length > 0 ? (
              <ul className={styles.grid}>
                {others.map(card)}
                <li className={styles.addItem}>
                  <AddMember
                    className={styles.addTile}
                    isDisabled={!canAdd}
                    onPick={(preset) => void add(preset)}
                  />
                </li>
              </ul>
            ) : (
              <div className={styles.empty}>
                <AddMember
                  className={styles.addBig}
                  isDisabled={!canAdd}
                  onPick={(preset) => void add(preset)}
                >
                  <Plus aria-hidden="true" />
                </AddMember>
                <p className={styles.emptyText}>{t('crewLineup.empty')}</p>
              </div>
            )}
          </section>
        </div>
      </div>

      <span id={HINT_ID} hidden>
        {t(isWindows() ? 'crewLineup.card.windows.hint' : 'crewLineup.card.hint')}
      </span>

      {edited && editing && (
        <MemberEditor
          key={edited.id}
          project={project}
          member={edited}
          firstPanel={editing.panel}
          selectsName={editing.isUnnamed}
          triggerRef={triggerRef}
          edits={edits}
          onRemove={() => {
            setEditing(null);
            removeMember(edited);
          }}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}
