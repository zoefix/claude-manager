import { FileCodeCorner, TriangleAlert } from 'lucide-react';
import { type CSSProperties, type ReactNode, useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { DiffView } from '@/features/claudeChat/DiffView';
import { useCrewCommandScript } from '@/ipc/crewOpsQueries';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewApprovedScript, CrewScript } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { CopyButton } from '@/ui/CopyButton';
import { Spinner } from '@/ui/Spinner';
import { LoadProblem } from '../ui/LoadProblem';
import { useWhen } from '../useWhen';
import { CommandReveal } from './CommandReveal';
import styles from './ScriptPanel.module.css';
import { scriptDiff, scriptLines } from './scriptModel';

/** How a script compares with the version approved last in its goal, as a small word. */
export function ScriptBadge({ script }: { script: Pick<CrewScript, 'change'> }) {
  const { t } = useTranslation();
  return (
    <span className={styles.badge} data-change={script.change}>
      {t(`crew.script.change.${script.change}`)}
    </span>
  );
}

/**
 * The script a command runs, as it was read when the member asked: where it is, whether this goal
 * approved it as it is, what changed since it did, and its text with each line numbered and
 * whatever a reader would not see named. A script new to the goal opens whole at once.
 */
export function ScriptPanel({
  task,
  question,
  script,
}: {
  task: string;
  question: string;
  script: CrewScript;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const query = useCrewCommandScript(task, question);
  const read = query.data;
  const labelId = useId();
  let body: ReactNode;
  if (query.isError) {
    body = (
      <LoadProblem
        error={query.error}
        title={t('crew.script.failed')}
        onRetry={() => void query.refetch()}
        isCompact
      />
    );
  } else if (!read) {
    body = (
      <p className={styles.quiet}>
        <Spinner size="small" />
        {t('crew.script.loading')}
      </p>
    );
  } else {
    body = (
      <>
        {script.change === 'changed' && <Changes path={script.path} approved={read.approved} />}
        {read.text === undefined ? (
          <p className={styles.note}>{t('crew.script.noText')}</p>
        ) : (
          <WholeText text={read.text} isOpenAtFirst={script.change === 'new'} />
        )}
        <p className={styles.note}>{t('crew.script.readWhen')}</p>
      </>
    );
  }
  return (
    <section className={styles.panel} aria-labelledby={labelId} data-change={script.change}>
      <div className={styles.head}>
        <FileCodeCorner className={styles.icon} aria-hidden="true" />
        <span id={labelId} className={styles.label}>
          {t('crew.script.label')}
        </span>
        <code className={styles.path} title={script.path}>
          <bdi>{script.path}</bdi>
        </code>
        <ScriptBadge script={script} />
        <span className={styles.size}>{format.bytes(script.bytes)}</span>
      </div>
      <p className={styles.hint}>{t(`crew.script.hint.${script.change}`)}</p>
      {body}
    </section>
  );
}

/** What changed since the goal approved it, as the chat shows a change. */
function Changes({ path, approved }: { path: string; approved: CrewApprovedScript | undefined }) {
  const { t } = useTranslation();
  const when = useWhen();
  const labelId = useId();
  const diff = useMemo(
    () => (approved?.diff ? scriptDiff(path, approved.diff) : null),
    [path, approved?.diff],
  );
  if (!approved || !diff) return <p className={styles.note}>{t('crew.script.noDiff')}</p>;
  return (
    <div className={styles.changes}>
      <p id={labelId} className={styles.changesHead}>
        <span>{t('crew.script.changes', { when: when.clock(approved.at) })}</span>
        <span className={styles.stats} aria-hidden="true">
          <span className={styles.plus}>{`+${diff.stats.added}`}</span>
          <span className={styles.minus}>{`−${diff.stats.removed}`}</span>
        </span>
      </p>
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it. */}
      <section className={styles.scroll} aria-labelledby={labelId} tabIndex={0}>
        <DiffView diff={diff} isBare />
      </section>
    </div>
  );
}

/** The whole text, each line numbered, a press away unless the goal never approved it. */
function WholeText({ text, isOpenAtFirst }: { text: string; isOpenAtFirst: boolean }) {
  const { t } = useTranslation();
  const host = useHost();
  const lines = useMemo(() => scriptLines(text), [text]);
  const hasHidden = lines.some((line) => line.some((part) => part.isHidden));
  const digits = String(lines.length).length;
  return (
    <>
      <CommandReveal
        isOpenAtFirst={isOpenAtFirst || hasHidden}
        showLabel={t('crew.script.whole', { count: lines.length })}
        hideLabel={t('crew.script.hide')}
      >
        <div className={styles.well}>
          <section
            className={styles.scroll}
            aria-label={t('crew.script.text')}
            // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
            tabIndex={0}
          >
            <pre className={styles.text} style={{ '--digits': digits } as CSSProperties}>
              {lines.map((parts, at) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: lines of one fixed text.
                <span key={at} className={styles.line}>
                  <span className={styles.number} aria-hidden="true">
                    {at + 1}
                  </span>
                  <span className={styles.lineText}>
                    {parts.map((part, index) =>
                      part.isHidden ? (
                        // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed line.
                        <mark key={index} className={styles.hidden}>
                          {part.text}
                        </mark>
                      ) : (
                        part.text
                      ),
                    )}
                  </span>
                </span>
              ))}
            </pre>
          </section>
          <CopyButton
            className={styles.copy}
            size="small"
            label={t('crew.script.copy')}
            confirmsInTooltip
            onCopy={() => host.copyText(text)}
          />
        </div>
      </CommandReveal>
      {hasHidden && (
        <p className={styles.warn}>
          <TriangleAlert aria-hidden="true" />
          {t('crew.script.hidden')}
        </p>
      )}
    </>
  );
}
