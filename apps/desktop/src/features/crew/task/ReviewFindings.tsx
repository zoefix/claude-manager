import { Check, Undo2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useCrewTaskStep } from '@/ipc/crewOpsMutations';
import type { CrewReportCard, CrewReview, CrewReviewComment, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { Checkbox } from '@/ui/Checkbox';
import { showToast } from '@/ui/Toast';
import { openChanges } from '../changes/changesStore';
import { TalkButton } from '../ui/TalkButton';
import { useCrewNav } from '../useCrewNav';
import { useRefusal } from '../useRefusal';
import { Evidence } from '../verify/Evidence';
import styles from './ReviewFindings.module.css';

/** The comments that go back unless unpicked: those with evidence. A 未證實 one never goes back. */
const all = (comments: readonly CrewReviewComment[]) =>
  new Set(comments.flatMap((comment, index) => (comment.isUnproven ? [] : [index])));

/**
 * A review's verdict and comments, each opening its line in the changes it reviewed, with the
 * verifier's evidence or 未證實 where it has none, and the way back to the author with those
 * picked.
 */
export function ReviewFindings({
  task,
  review,
  card,
}: {
  task: CrewTask;
  review: CrewReview;
  card: CrewReportCard | undefined;
}) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const refuse = useRefusal();
  const sending = useCrewTaskStep('crew.sendBack');
  const verdict = card?.verdict ?? review.verdict;
  const comments = card?.comments ?? [];
  const [note, setNote] = useState('');
  // Every comment goes unless unpicked; a new report starts over.
  const [picked, setPicked] = useState<ReadonlySet<number>>(() => all(comments));
  const [pickedAt, setPickedAt] = useState(card?.at);
  if (pickedAt !== card?.at) {
    setPickedAt(card?.at);
    setPicked(all(comments));
  }
  const canSend = !review.isSentBack && comments.length > 0;

  const pick = (index: number, isPicked: boolean) => {
    const next = new Set(picked);
    if (isPicked) next.add(index);
    else next.delete(index);
    setPicked(next);
  };
  const show = (comment: CrewReviewComment) => {
    openChanges(review.of, {
      path: comment.file,
      ...(comment.line === undefined ? {} : { line: comment.line }),
    });
    go({ task: review.of, at: 'middle', tab: 'chat' });
  };
  const send = () => {
    if (picked.size === 0 || sending.isPending) return;
    const chosen = [...picked].sort((a, b) => a - b);
    const said = note.trim();
    // Not by a per-call callback: the report goes once the author takes it up.
    void sending
      .mutateAsync({
        task: task.id,
        ...(chosen.length < comments.length ? { comments: chosen } : {}),
        ...(said ? { note: said } : {}),
      })
      .then((author) => {
        const name = spacedName((author as CrewTask).memberName);
        showToast({
          title: tightenPunctuation(t('crewTask.review.sent', { name })),
          tone: 'success',
        });
        setNote('');
      }, refuse);
  };

  if (!verdict && comments.length === 0) return null;
  return (
    <div className={styles.review}>
      <p className={styles.head}>
        {verdict && (
          <span className={styles.verdict} data-verdict={verdict}>
            {t(`crewTask.review.verdict.${verdict}`)}
          </span>
        )}
        {review.round > 1 && (
          <span className={styles.quiet}>
            {t('crewTask.review.round', { round: review.round })}
          </span>
        )}
        <span className={styles.quiet}>
          {comments.length > 0
            ? t('crewTask.review.comments', { count: comments.length })
            : verdict === 'ready' && t('crewTask.review.clean')}
        </span>
      </p>
      {comments.length > 0 && (
        <ol className={styles.list}>
          {comments.map((comment, index) => {
            const place =
              comment.line === undefined ? comment.file : `${comment.file}:${comment.line}`;
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: its comments are sent by position.
              <li key={index} className={styles.comment}>
                {canSend && (
                  <Checkbox
                    className={styles.check}
                    aria-label={t('crewTask.review.pick', { number: index + 1 })}
                    // The daemon sends back no comment without evidence.
                    isDisabled={comment.isUnproven === true}
                    isSelected={!comment.isUnproven && picked.has(index)}
                    onChange={(isPicked) => pick(index, isPicked)}
                  />
                )}
                <div className={styles.words}>
                  <span className={styles.placeRow}>
                    <button
                      type="button"
                      className={styles.place}
                      title={
                        comment.line === undefined
                          ? t('crewTask.report.openChanges')
                          : t('crewTask.report.seeAt', { file: comment.file, line: comment.line })
                      }
                      onClick={() => show(comment)}
                    >
                      {place}
                    </button>
                    {comment.isUnproven && (
                      <span
                        className={styles.unproven}
                        title={t('crew.verify.comment.unprovenTip')}
                      >
                        {t('crew.verify.comment.unproven')}
                      </span>
                    )}
                  </span>
                  <p className={styles.text}>{comment.text}</p>
                  {comment.test && (
                    <p className={styles.test}>
                      {t('crewTask.review.test', { test: comment.test })}
                    </p>
                  )}
                  {comment.evidence && <Evidence text={comment.evidence} />}
                </div>
              </li>
            );
          })}
        </ol>
      )}
      {review.isSentBack && (
        <p className={styles.sent}>
          <Check aria-hidden="true" />
          {t('crewTask.review.sentBack')}
        </p>
      )}
      {canSend && (
        <div className={styles.send}>
          <input
            className={styles.note}
            type="text"
            value={note}
            placeholder={t('crewTask.review.note')}
            aria-label={t('crewTask.review.note')}
            onChange={(event) => setNote(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== 'Enter' || isComposing(event)) return;
              event.preventDefault();
              send();
            }}
          />
          <TalkButton
            variant="primary"
            size="small"
            icon={<Undo2 size={13} strokeWidth={2} aria-hidden="true" />}
            isDisabled={picked.size === 0}
            isPending={sending.isPending}
            onPress={send}
          >
            {t('crewTask.review.sendBack', { count: picked.size })}
          </TalkButton>
        </div>
      )}
    </div>
  );
}
