import { describe, expect, it } from 'vitest';
import {
  activateView,
  clearViewTasks,
  dismissViewSuggestion,
  endView,
  fallBackView,
  forgetSentImages,
  INITIAL_VIEW,
  leaveViewStart,
  noteSentImage,
  revealViewTasks,
  setViewCliTitle,
  setViewDraft,
  setViewRewind,
  showViewAtStart,
  showViewPane,
  unavailableReason,
} from './viewState';

const point = { promptId: 'user-1', ref: 'r1', text: 'hi' };

describe('what only the window knows of a conversation', () => {
  it('shows the chat once the conversation is open, and switches panes only then', () => {
    expect(showViewPane(INITIAL_VIEW, 'chat')).toBe(INITIAL_VIEW);
    const active = activateView(INITIAL_VIEW, '2.1.330');
    expect(active).toMatchObject({ phase: 'active', pane: 'chat', cli: '2.1.330' });
    expect(activateView(active, 'other')).toBe(active);
    expect(showViewPane(active, 'terminal').pane).toBe('terminal');
    expect(showViewPane(active, 'chat')).toBe(active);
  });

  it('keeps its pane under a terminal that shows for what is asked before it begins', () => {
    const active = activateView(INITIAL_VIEW);
    const there = showViewAtStart(active, 'terminal');
    expect(there).toMatchObject({ isAtStart: true, pane: 'chat' });
    expect(showViewAtStart(there, 'terminal')).toBe(there);
    expect(leaveViewStart(there)).toEqual(active);
    expect(leaveViewStart(active)).toBe(active);
    // The person goes back to the chat while it is still asked, whichever pane was theirs.
    expect(showViewAtStart(there, 'chat')).toEqual(active);
    const theirs = showViewAtStart(showViewPane(active, 'terminal'), 'terminal');
    expect(showViewAtStart(theirs, 'chat')).toEqual(active);
    expect(endView(there, 'bridge_ended').isAtStart).toBe(false);
  });

  it('falls back to the terminal as the app’s own engine does, for the reasons it has', () => {
    const view = setViewRewind(activateView(INITIAL_VIEW), point);
    expect(fallBackView(view, unavailableReason('unsupported'))).toMatchObject({
      phase: 'unavailable',
      reason: 'cli_unsupported',
      pane: 'terminal',
      pendingRewind: null,
    });
    expect(unavailableReason('failed')).toBe('bridge_failed');
    expect(unavailableReason('exited')).toBe('bridge_ended');
    expect(unavailableReason('unknown')).toBe('bridge_ended');
  });

  it('stays in the pane it was in once the conversation is over, and still switches', () => {
    const view = setViewRewind(activateView(INITIAL_VIEW), point);
    const over = endView(view, unavailableReason('exited'));
    expect(over).toMatchObject({
      phase: 'unavailable',
      reason: 'bridge_ended',
      pane: 'chat',
      pendingRewind: null,
    });
    const last = showViewPane(over, 'terminal');
    expect(last.pane).toBe('terminal');
    expect(showViewPane(last, 'chat')).toEqual(over);
  });

  it('keeps the same state when nothing changed', () => {
    const view = activateView(INITIAL_VIEW);
    expect(setViewDraft(view, false)).toBe(view);
    expect(setViewRewind(view, null)).toBe(view);
    expect(dismissViewSuggestion(view, null)).toBe(view);
    expect(clearViewTasks(view, [])).toBe(view);
    expect(revealViewTasks(view, ['x'])).toBe(view);
    expect(forgetSentImages(view, ['x'])).toBe(view);
  });

  it('remembers what this window sent, cleared and dismissed', () => {
    const file = new Blob([]);
    const sent = noteSentImage(INITIAL_VIEW, 'img1', { preview: 'blob:1', file, ext: 'png' });
    expect(sent.sentImages.img1?.preview).toBe('blob:1');
    expect(forgetSentImages(sent, ['img1']).sentImages).toEqual({});
    const cleared = clearViewTasks(INITIAL_VIEW, ['a', 'b', 'a']);
    expect(cleared.clearedTasks).toEqual(['a', 'b']);
    expect(revealViewTasks(cleared, ['a']).clearedTasks).toEqual(['b']);
    expect(dismissViewSuggestion(INITIAL_VIEW, 'Run it').dismissedSuggestion).toBe('Run it');
  });

  it('keeps Claude Code’s title for the session it names only', () => {
    const title = { session: 's1', title: 'Parser', isCustom: true };
    expect(setViewCliTitle(INITIAL_VIEW, 's2', title)).toBe(INITIAL_VIEW);
    const named = setViewCliTitle(INITIAL_VIEW, 's1', title);
    expect(named.cliTitle).toEqual(title);
    expect(setViewCliTitle(named, 's1', { ...title })).toBe(named);
  });
});
