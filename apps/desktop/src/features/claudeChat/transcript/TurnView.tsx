import { Fragment, memo, type ReactNode } from 'react';
import styles from '../ChatTranscript.module.css';
import type { FileTarget } from '../fileLinks';
import { TurnFooter } from '../turn/TurnFooter';
import { RowView } from './RowView';
import { type Row, replyText, type Segment, turnCalls } from './rows';

/** What every row of one transcript is drawn with; the same object until one of them changes. */
export interface RowContext {
  tabId: string;
  openLink: (url: string) => void;
  openPath: (target: FileTarget) => void;
  copy: (text: string) => void;
  onShowTerminal?: (() => void) | undefined;
  renderRow?: (row: Row, isStreaming: boolean) => ReactNode | undefined;
  /** The row a running turn streams into: the last one. */
  streamingId: string | null;
  /** The conversation's first message (`openingPromptId`). */
  openingId: string | null;
}

/** One row, drawn its own way when the transcript's `renderRow` says so. */
export const DrawnRow = memo(function DrawnRow({
  row,
  context,
}: {
  row: Row;
  context: RowContext;
}) {
  const isStreaming = row.id === context.streamingId;
  const own = context.renderRow?.(row, isStreaming);
  if (own !== undefined) return <Fragment>{own}</Fragment>;
  return (
    <RowView
      tabId={context.tabId}
      row={row}
      isStreaming={isStreaming}
      openLink={context.openLink}
      openPath={context.openPath}
      copy={context.copy}
      onShowTerminal={context.onShowTerminal}
      isOpening={row.id === context.openingId}
    />
  );
});

type TurnSegment = Extract<Segment, { kind: 'turn' }>;

/**
 * Everything said in reply to one prompt, with its line under it. Drawn again only when its rows
 * change, or the turn opens or closes: a chunk streamed into the last turn leaves the rest alone.
 */
export const TurnView = memo(function TurnView({
  segment,
  isOpen,
  context,
}: {
  segment: TurnSegment;
  /** The turn still running has the status line instead, in the very same space. */
  isOpen: boolean;
  context: RowContext;
}) {
  const hasLine = !isOpen && segment.hasLine;
  return (
    <div className={styles.turn} data-turn data-line={hasLine || undefined}>
      {segment.rows.map((row) => (
        <DrawnRow key={row.id} row={row} context={context} />
      ))}
      {hasLine && (
        <TurnFooter
          tabId={context.tabId}
          summary={segment.summary}
          calls={turnCalls(segment.rows)}
          replyText={replyText(segment.rows)}
          replyItemId={segment.summary?.id ?? segment.rows[segment.rows.length - 1]?.id ?? ''}
          onCopy={context.copy}
        />
      )}
    </div>
  );
});
