import {
  type CSSProperties,
  type KeyboardEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import type { TextAt } from './mention/useMentionMenu';
import { takesCommands } from './provider';
import styles from './SlashMenu.module.css';
import { withoutCommandStart } from './slash/commandWord';
import { matchingCommands } from './slash/matchingCommands';
import { needsWords } from './slash/needsWords';
import { type OfferedCommand, useOfferedCommands } from './slash/offeredCommands';
import { typedCommandAt } from './slash/typedCommand';
import { slashRoute } from './slashRoutes';
import { useTabProvider } from './tabProvider';

/** The rows in view at once and their height, as the stylesheet has them; the rest scroll. */
const SHOWN_ROWS = 12;
const ROW_HEIGHT = 24;
const NO_COMMANDS: readonly OfferedCommand[] = [];

interface Highlight {
  /** What was typed when it moved; null while nobody moved it. */
  word: string | null;
  index: number;
  by: 'keys' | 'pointer' | null;
}

const UNMOVED: Highlight = { word: null, index: 0, by: null };

/** What the menu's keys do to the message box. */
export interface SlashKeys {
  /** The box holds this from now on. */
  put: (next: TextAt) => void;
  /** This goes at once, as if it was typed whole. */
  run: (text: string) => void;
}

export interface SlashState {
  matches: readonly OfferedCommand[];
  active: number;
  /** The box holds a command that is nothing without the words still to come. */
  isUnfinished: boolean;
  /**
   * What Enter does to the highlighted command; null when it sends another name, typed whole,
   * and only the pointer is here.
   */
  enter: 'run' | 'complete' | null;
  /** The pointer moved the highlight last, so the list stays where it is scrolled. */
  isPointed: boolean;
  /** The pointer moved onto a row. */
  point: (index: number) => void;
  /** What the box holds once the command of this name is taken. */
  complete: (name: string) => TextAt;
  onKeyDown: (event: KeyboardEvent, keys: SlashKeys) => boolean;
  listId: string;
  /** The box keeps the keyboard and points at the highlighted row: a screen reader reads it out. */
  fieldProps: {
    'aria-controls'?: string;
    'aria-expanded'?: boolean;
    'aria-autocomplete'?: 'list';
    'aria-activedescendant'?: string;
  };
}

function rowId(listId: string, index: number): string {
  return `${listId}-${index}`;
}

/** One this app answers or shows its terminal for, though Claude Code may not list it. */
function isRouted(name: string): boolean {
  const route = slashRoute(`/${name}`);
  return route !== null && route !== 'pass';
}

/**
 * While the caret is in the `/word` the text starts with, offers the commands it could be.
 * `hasAttachments`: the box holds images or files, which go with the command.
 */
export function useSlashMenu(
  tabId: string,
  text: string,
  caret: number | null,
  hasAttachments: boolean,
): SlashState {
  const isProgram = takesCommands(useTabProvider(tabId));
  const commands = useOfferedCommands(tabId);
  const listId = useId();
  const [highlight, setHighlight] = useState(UNMOVED);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const typed = useMemo(() => typedCommandAt(text, caret, commands), [text, caret, commands]);
  const word = typed?.word ?? null;
  const among = typed?.among ?? commands;
  const take = (name: string) => typed?.take(name) ?? { text, caret: text.length };
  // Other words start from the top again, and so do the same ones typed anew: Enter would send what
  // was chosen the last time.
  const isStale = highlight.word !== null && highlight.word !== word;
  if (isStale) setHighlight(UNMOVED);
  const named = word?.trimEnd() ?? '';
  const isListed = among.some((item) => item.name === named);
  const isWhole = word !== null && (isListed || (isProgram && isRouted(named)));
  // A whole name with words after it is not being typed: ↑ and ↓ stay the text's there.
  const isSettled = isWhole && typed?.hasMore === true;
  const query = dismissed === text || isSettled ? null : word;
  const matches = useMemo(
    () => (query === null ? NO_COMMANDS : matchingCommands(among, query)),
    [among, query],
  );
  const moved = isStale ? UNMOVED : highlight;
  const selected = Math.min(moved.index, Math.max(0, matches.length - 1));
  const chosen = matches[selected]?.name ?? null;
  // Enter sends a name typed whole: only the arrows choose another command over it.
  const entered = isWhole && moved.by !== 'keys' ? named : chosen;
  // What the box held before the `/`: a command nobody has named or chosen is not to have it.
  const holdsMore = hasAttachments || withoutCommandStart(text) !== null;
  const isUnnamed = word === '' && moved.by !== 'keys' && holdsMore;
  const isForWords = (name: string) =>
    isProgram ? needsWords(name) : among.some((item) => item.name === name && item.needsWords);
  const enterOn = (name: string) => {
    const isBare = take(name).text.trim() === `/${name}`;
    const isPicked = isUnnamed || typed?.isPicking === true;
    return isPicked || (isBare && isForWords(name)) ? 'complete' : 'run';
  };
  const held = text.trim();

  return {
    matches,
    active: selected,
    isUnfinished: commands.some((item) => item.needsWords && held === `/${item.name}`),
    enter: chosen === null || chosen !== entered ? null : enterOn(chosen),
    isPointed: moved.by === 'pointer',
    point: (index) => setHighlight({ word, index, by: 'pointer' }),
    complete: take,
    listId,
    fieldProps:
      matches.length === 0
        ? {}
        : {
            'aria-controls': listId,
            'aria-expanded': true,
            'aria-autocomplete': 'list',
            'aria-activedescendant': rowId(listId, selected),
          },
    onKeyDown(event, { put, run }) {
      if (matches.length === 0) return false;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        const step = event.key === 'ArrowDown' ? 1 : matches.length - 1;
        setHighlight({ word, index: (selected + step) % matches.length, by: 'keys' });
        return true;
      }
      // Shift+Tab switches the mode with a menu open too, as in the CLI.
      const name = event.key === 'Enter' ? entered : event.key === 'Tab' ? chosen : null;
      if (name !== null && !event.shiftKey) {
        event.preventDefault();
        const next = take(name);
        if (event.key === 'Enter' && enterOn(name) === 'run') run(next.text.trimEnd());
        else put(next);
        return true;
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        // The words behind a `/` that named nothing go back as they were: sent, they would be lost.
        const words = withoutCommandStart(text);
        if (words) put(words);
        else setDismissed(text);
        return true;
      }
      return false;
    },
  };
}

export function SlashMenu({
  slash,
  onPick,
}: {
  slash: SlashState;
  onPick: (next: TextAt) => void;
}) {
  const { t } = useTranslation();
  const { matches, active, enter, isPointed, listId } = slash;
  const list = useRef<HTMLDivElement>(null);
  const [scrolled, setScrolled] = useState(0);

  // The row the keys reach comes into view, and the first one as typing changes the list.
  useLayoutEffect(() => {
    const element = list.current;
    if (!element || isPointed || matches.length === 0) return;
    const top = active * ROW_HEIGHT;
    const bottom = top - (SHOWN_ROWS - 1) * ROW_HEIGHT;
    element.scrollTop = Math.min(top, Math.max(bottom, element.scrollTop));
    setScrolled(element.scrollTop);
  }, [matches, active, isPointed]);

  if (matches.length === 0) return null;
  const description = matches[active]?.description;
  const tipTop = active * ROW_HEIGHT - scrolled;
  const isRowInView = tipTop > -ROW_HEIGHT && tipTop < SHOWN_ROWS * ROW_HEIGHT;
  const tipId = `${listId}-tip`;
  return (
    <div className={styles.slash}>
      <div
        ref={list}
        id={listId}
        role="listbox"
        aria-label={t('chat.slash.label')}
        className={styles.list}
        onScroll={(event) => setScrolled(event.currentTarget.scrollTop)}
      >
        {matches.map((item, index) => (
          <button
            key={item.name}
            id={rowId(listId, index)}
            type="button"
            role="option"
            aria-selected={index === active}
            aria-describedby={index === active ? tipId : undefined}
            tabIndex={-1}
            className={styles.row}
            data-active={index === active || undefined}
            onMouseDown={(event) => event.preventDefault()}
            onMouseMove={(event) => {
              // Rows that scroll under a pointer at rest leave the highlight to the keys.
              const isMoving = event.movementX !== 0 || event.movementY !== 0;
              if (isMoving && index !== active) slash.point(index);
            }}
            onClick={() => onPick(slash.complete(item.name))}
          >
            <span className={styles.name}>/{item.name}</span>
            {item.isSkill && index !== active && (
              <span className={styles.kind}>{t('codex.chat.command.skill')}</span>
            )}
            {index === active && (
              <span className={styles.keys} aria-hidden="true">
                {enter !== null && <kbd className={styles.key}>↵</kbd>}
                {enter === 'run' && <span>{t('chat.slash.run')}</span>}
                <kbd className={styles.key}>Tab</kbd>
                <span>{t('chat.slash.complete')}</span>
              </span>
            )}
          </button>
        ))}
      </div>
      {description && isRowInView && (
        <div className={styles.beside} style={{ '--row-top': `${tipTop}px` } as CSSProperties}>
          <div className={styles.tip}>
            <p id={tipId} className={styles.description}>
              {description}
            </p>
          </div>
        </div>
      )}
    </div>
  );
}
