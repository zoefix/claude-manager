import { ArrowRight, X } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewWorker, TeamRoleAvatar } from '@/ipc/types';
import { SeatsStepper } from '../lineup/SeatsStepper';
import { workerKey } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';
import { WorkerFace } from '../people/WorkerFace';
import { verifiesAfter } from '../verify/balance';
import { VerifierMark } from '../verify/VerifierMark';
import { changesOf, type DraftCard } from './draft';
import styles from './LineupCard.module.css';
import { WorkerMenu } from './WorkerMenu';

/** Absent, the daemon picks an icon that fits; until then a plain one stands in. */
const PLAIN: TeamRoleAvatar = { kind: 'icon', icon: 'acceptance', color: 'slate' };

export function avatarOf(card: DraftCard, before: CrewMember | undefined): TeamRoleAvatar {
  return card.member.avatar ?? before?.avatar ?? PLAIN;
}

/** One proposed card: who and how many at once can be changed, and it can be taken out. */
export function LineupRow({
  project,
  card,
  before,
  workers,
  now,
  isEditable,
  onWorker,
  onSeats,
  onRemove,
  motion,
}: {
  project: string;
  card: DraftCard;
  /** The card it would change. */
  before: CrewMember | undefined;
  workers: readonly CrewWorker[];
  now: number;
  isEditable: boolean;
  onWorker: (worker: CrewWorker) => void;
  onSeats: (seats: number) => void;
  onRemove: () => void;
  motion: object;
}) {
  const { t } = useTranslation();
  const { member } = card;
  const nameOf = (reference: typeof member.worker) =>
    workers.find((worker) => workerKey(worker.worker) === workerKey(reference))?.name ??
    t('crewLineup.lineup.gone');
  const who = nameOf(member.worker);
  const changes = before ? changesOf(card, before) : null;
  const seats = member.seats ?? before?.seats ?? 1;
  return (
    <li className={styles.item} {...motion}>
      <div className={styles.row}>
        <MemberAvatar
          project={project}
          member={{ id: before?.id ?? card.key, avatar: avatarOf(card, before) }}
          size={30}
        />
        <div className={styles.text}>
          <span className={styles.name}>
            <span className={styles.nameText}>{member.name}</span>
            {verifiesAfter(member, before) &&
              member.name.trim() !== t('crew.verify.card.mark').trim() && <VerifierMark />}
            {before && <span className={styles.change}>{t('crewLineup.lineup.change')}</span>}
          </span>
          {card.reason && (
            <span className={styles.reason} title={card.reason}>
              {card.reason}
            </span>
          )}
        </div>
        <div className={styles.controls}>
          {changes?.worker && before && (
            <span className={styles.was}>
              <WorkerFace worker={before.worker} name={before.workerName} size={16} />
              <span className="visually-hidden">
                {t('crewLineup.lineup.was', { name: before.workerName })}
              </span>
              <ArrowRight aria-hidden="true" />
            </span>
          )}
          {isEditable ? (
            <WorkerMenu
              label={t('crewLineup.lineup.whoMenu', { name: member.name })}
              workers={workers}
              onlyAccounts={member.isLead ?? false}
              now={now}
              onPick={onWorker}
            >
              <Button
                className={styles.who}
                aria-label={t('crewLineup.lineup.who', { name: member.name, worker: who })}
              >
                <WorkerFace worker={member.worker} name={who} size={18} />
                <span className={styles.whoName}>{who}</span>
              </Button>
            </WorkerMenu>
          ) : (
            <span className={styles.who} data-still="">
              <WorkerFace worker={member.worker} name={who} size={18} />
              <span className={styles.whoName}>{who}</span>
            </span>
          )}
          {changes?.seats && before && (
            <span className={styles.was}>
              {before.seats}
              <ArrowRight aria-hidden="true" />
            </span>
          )}
          {isEditable ? (
            <SeatsStepper
              label={t('crewLineup.seats.of', { name: member.name })}
              value={seats}
              onChange={onSeats}
            />
          ) : (
            <span className={styles.seats}>×{seats}</span>
          )}
          {isEditable && (
            <Button
              className={styles.remove}
              aria-label={t('crewLineup.lineup.remove', { name: member.name })}
              onPress={onRemove}
            >
              <X aria-hidden="true" />
            </Button>
          )}
        </div>
      </div>
    </li>
  );
}
