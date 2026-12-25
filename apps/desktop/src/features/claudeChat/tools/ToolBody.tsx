import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolChild } from '../chatModel';
import { DiffView } from '../DiffView';
import { shellOf } from '../runs/commandWords';
import { SwitchResults } from '../subSession/SwitchResults';
import { isSwitchCall } from '../subSession/switchCall';
import { isRefused, isTurnedDown, paramRows } from '../toolActivity';
import { BashOutput } from './BashOutput';
import type { FileDiff } from './diffModel';
import { OutputBlock } from './OutputBlock';
import { Refusal } from './Refusal';
import { SearchResults } from './SearchResults';
import styles from './ToolBody.module.css';
import { ToolImage } from './ToolImage';
import { turnedDownNote } from './turnedDown';
import { FetchedPage, WebSources } from './WebSources';

const MAX_COMMAND_CHARS = 2000;

function field(input: unknown, key: string): string | null {
  const value =
    typeof input === 'object' && input !== null
      ? (input as Record<string, unknown>)[key]
      : undefined;
  return typeof value === 'string' && value.trim() ? value : null;
}

function fileName(input: unknown): string {
  const path = field(input, 'file_path') ?? '';
  return path.split('/').filter(Boolean).pop() ?? path;
}

/** The command itself, when the line above names it by its description or says only part of it. */
export function commandLineOf(input: unknown): string | null {
  const command = field(input, 'command');
  if (!command) return null;
  const isWhole =
    field(input, 'description') === null && command.trim() === shellOf({ input }).line;
  return isWhole ? null : command;
}

function CommandLine({ input, isPartAbove }: { input: unknown; isPartAbove: boolean }) {
  const command = isPartAbove ? field(input, 'command') : commandLineOf(input);
  const about = isPartAbove ? field(input, 'description') : null;
  if (!command) return null;
  const shown =
    command.length > MAX_COMMAND_CHARS ? `${command.slice(0, MAX_COMMAND_CHARS)}…` : command;
  return (
    <>
      {about && <p className={styles.about}>{about}</p>}
      <pre className={styles.command}>
        <span className={styles.prompt} aria-hidden="true">
          {'$ '}
        </span>
        {shown.trim()}
      </pre>
    </>
  );
}

function Params({ input }: { input: unknown }) {
  const params = paramRows(input);
  if (params.length === 0) return null;
  return (
    <dl className={styles.params}>
      {params.map((row) => (
        <div key={row.key} className={styles.param}>
          <dt className={styles.paramKey}>{`${row.key}:`}</dt>
          <dd className={styles.paramValue} data-prose={row.isProse || undefined}>
            {row.value}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** Above what a call would have done, for one that was turned down. */
function TurnedDown({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  if (!isTurnedDown(item)) return null;
  return <p className={styles.about}>{turnedDownNote(item, t)}</p>;
}

/** What a failed call said. A command's words are its output; any other's are one sentence. */
function Failure({ item, labelledBy }: { item: ToolChild; labelledBy?: string }) {
  if (!item.output) return null;
  return item.tool === 'Bash' ? (
    <div className={styles.failure} role="alert">
      <OutputBlock text={item.output} labelledBy={labelledBy} />
    </div>
  ) : (
    <div className={styles.error} role="alert">
      {item.output}
    </div>
  );
}

/** What the call gave back, in the shape its kind reads best in. */
function Result({ item, labelledBy }: { item: ToolChild; labelledBy?: string }) {
  const { detail } = item;
  const isEnded = item.state === 'done' || item.state === 'stopped';
  const words = (
    <>
      <Params input={item.input} />
      {isEnded && item.output && <OutputBlock text={item.output} labelledBy={labelledBy} />}
    </>
  );
  switch (item.tool) {
    case 'Bash':
      if (detail?.kind === 'bash') return <BashOutput detail={detail} labelledBy={labelledBy} />;
      return isEnded && item.output ? (
        <OutputBlock text={item.output} labelledBy={labelledBy} />
      ) : null;
    case 'Grep':
    case 'Glob':
      return isEnded && item.output ? (
        <SearchResults text={item.output} labelledBy={labelledBy} />
      ) : null;
    case 'WebSearch':
      if (detail?.kind === 'sources' && detail.sources.length > 0) {
        return <WebSources sources={detail.sources} />;
      }
      break;
    case 'WebFetch':
      if (detail?.kind === 'fetch') {
        return (
          <>
            <FetchedPage detail={detail} />
            {item.output && <OutputBlock text={item.output} labelledBy={labelledBy} />}
          </>
        );
      }
      break;
    case 'Read':
      if (detail?.kind === 'image') {
        return (
          <ToolImage detail={detail} name={fileName(item.input)}>
            {words}
          </ToolImage>
        );
      }
      break;
  }
  return words;
}

/**
 * Under a call's line in the conversation: why it was refused or how it failed, then what it
 * changed or gave back.
 */
export function ToolBody({
  item,
  diff,
  isExplained,
  isPartAbove = false,
  labelledBy,
}: {
  item: ToolChild;
  /** What it changes, for a call that changes a file. */
  diff: FileDiff | null;
  isExplained: boolean;
  /** The line above tells the command only in part, and not what it is for. */
  isPartAbove?: boolean;
  labelledBy?: string;
}) {
  if (isSwitchCall(item.tool)) {
    return (
      <div className={styles.body}>
        <SwitchResults item={item} labelledBy={labelledBy} />
      </div>
    );
  }
  const isRefusal = isRefused(item);
  const isBash = item.tool === 'Bash';
  let rest: ReactNode = null;
  if (diff) rest = <DiffView diff={diff} layout="row" labelledBy={labelledBy} />;
  else if (item.state !== 'error') rest = <Result item={item} labelledBy={labelledBy} />;
  else if (!isBash) rest = <Params input={item.input} />;
  return (
    <div className={styles.body}>
      {isRefusal && <Refusal words={item.output} isExplained={isExplained} />}
      <TurnedDown item={item} />
      {isBash && <CommandLine input={item.input} isPartAbove={isPartAbove} />}
      {item.state === 'error' && !isRefusal && <Failure item={item} labelledBy={labelledBy} />}
      {rest}
    </div>
  );
}

/** The tasks panel's steps keep their plain look: the parameters, then the text it gave back. */
export function PlainBody({ item, diff }: { item: ToolChild; diff: FileDiff | null }) {
  if (isSwitchCall(item.tool)) {
    return (
      <div className={styles.body} data-compact>
        <SwitchResults item={item} />
      </div>
    );
  }
  const isRefusal = isRefused(item);
  return (
    <div className={styles.body} data-compact>
      {isRefusal && <Refusal words={item.output} isExplained={false} isCompact />}
      <TurnedDown item={item} />
      {item.state === 'error' && !isRefusal && item.output && (
        <div className={styles.error} role="alert">
          {item.output}
        </div>
      )}
      {diff ? <DiffView diff={diff} layout="row" /> : <Params input={item.input} />}
      {item.state !== 'error' && item.output && !diff && (
        <pre className={styles.plainOutput}>{item.output}</pre>
      )}
    </div>
  );
}
