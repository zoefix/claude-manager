import { Info } from 'lucide-react';
import { useContext, useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { ICON_XS } from '../kit/icons';
import { ReadTab } from '../stopped/EndedPast';
import { useHasTabTerminal } from '../tabProvider';
import type { ToolDetail } from '../toolDetail';
import { ansiPlainText, parseAnsi } from './ansi';
import styles from './BashOutput.module.css';
import { OutputBlock } from './OutputBlock';

type BashDetail = Extract<ToolDetail, { kind: 'bash' }>;

/** Colour codes and blank lines alone are nothing to show. */
function hasText(text: string): boolean {
  return text.trim() !== '' && ansiPlainText(parseAnsi(text)).trim() !== '';
}

/** A quiet line under the output: what the CLI said about it, or what the plugin left out. */
function Note({ children, hasIcon }: { children: string; hasIcon?: boolean }) {
  return (
    <p className={styles.note}>
      {hasIcon && <Info {...ICON_XS} className={styles.noteIcon} />}
      <span>{children}</span>
    </p>
  );
}

/** What a command wrote, as the CLI typed it: its output, then its error output under a name. */
export function BashOutput({ detail, labelledBy }: { detail: BashDetail; labelledBy?: string }) {
  const { t } = useTranslation();
  const errorsLabel = useId();
  const hasTerminal = useHasTabTerminal(useContext(ReadTab));
  const hasOutput = useMemo(() => hasText(detail.stdout), [detail.stdout]);
  const hasErrors = useMemo(() => hasText(detail.stderr), [detail.stderr]);
  return (
    <div className={styles.output}>
      {hasOutput && <OutputBlock text={detail.stdout} labelledBy={labelledBy} />}
      {detail.cutChars > 0 && (
        <Note hasIcon>
          {t(hasTerminal ? 'chat.toolView.cut' : 'codex.chat.toolView.cut', {
            count: detail.cutChars,
          })}
        </Note>
      )}
      {hasErrors && (
        <div className={styles.stream}>
          <p id={errorsLabel} className={styles.label}>
            {t('chat.toolView.stderr')}
          </p>
          <OutputBlock text={detail.stderr} labelledBy={errorsLabel} />
        </div>
      )}
      {detail.note && <Note>{detail.note}</Note>}
      {!hasOutput && !hasErrors && !detail.note && <Note>{t('chat.toolView.noOutput')}</Note>}
    </div>
  );
}
