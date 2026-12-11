import type { KeyboardEvent } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import styles from './PanelTabs.module.css';

export type PanelTab = 'tasks' | 'board';

/** What a tab's panel says of itself: its id, and the tab that names it. */
export interface TabPanel {
  id: string;
  tab: string;
}

/** The props that make an element the shown tab's panel. */
export function tabPanelProps(panel: TabPanel) {
  return { role: 'tabpanel', id: panel.id, 'aria-labelledby': panel.tab } as const;
}

const TABS: readonly PanelTab[] = ['tasks', 'board'];

/**
 * 「任務｜討論」 as the right column's title: the shown one in full ink, the other a step back. The
 * tasks say how many there are; the board only how many threads wait for the person. Arrow keys
 * move between them and show the one they reach.
 */
export function PanelTabs({
  tab,
  panels,
  tasks,
  forYou,
  isBoardOff,
  onTab,
}: {
  tab: PanelTab;
  /** Each tab's panel, by id; a tab is that id's with `-tab`. */
  panels: Readonly<Record<PanelTab, string>>;
  /** Tasks in the list; null while they are read. */
  tasks: number | null;
  /** Threads passed to the person. */
  forYou: number;
  /** There is no goal to have a board. */
  isBoardOff: boolean;
  onTab: (tab: PanelTab) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key) || isBoardOff) return;
    event.preventDefault();
    const next =
      event.key === 'Home'
        ? 'tasks'
        : event.key === 'End'
          ? 'board'
          : tab === 'tasks'
            ? 'board'
            : 'tasks';
    onTab(next);
    event.currentTarget.querySelector<HTMLButtonElement>(`[data-panel-tab="${next}"]`)?.focus();
  };
  const name = (id: PanelTab) => (id === 'tasks' ? t('crew.rail.title') : t('crew.board.tab'));
  /** Said after the name: how many tasks, or how many threads wait for the person. */
  const more = (id: PanelTab) => {
    if (id === 'tasks') return tasks === null ? null : t('crew.rail.count', { count: tasks });
    return forYou > 0 ? t('crew.board.forYou', { count: forYou }) : null;
  };
  return (
    <div className={styles.tabs} role="tablist" aria-label={t('crew.board.tabs')} onKeyDown={move}>
      {TABS.map((id) => {
        const isSelected = id === tab;
        const isDisabled = id === 'board' && isBoardOff;
        return (
          <button
            key={id}
            type="button"
            role="tab"
            id={`${panels[id]}-tab`}
            className={styles.tab}
            data-panel-tab={id}
            aria-selected={isSelected}
            aria-controls={isSelected ? panels[id] : undefined}
            aria-disabled={isDisabled || undefined}
            tabIndex={isSelected ? 0 : -1}
            onClick={() => {
              if (!isDisabled) onTab(id);
            }}
          >
            {name(id)}
            {more(id) && (
              <span className="visually-hidden">{`${t('common.listSeparator')}${more(id)}`}</span>
            )}
            {id === 'tasks' && (
              <span className={styles.count} aria-hidden="true">
                {tasks === null ? '–' : format.number(tasks)}
              </span>
            )}
            {id === 'board' && forYou > 0 && (
              <span className={styles.badge} aria-hidden="true">
                {format.number(forYou)}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
