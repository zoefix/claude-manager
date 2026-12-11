import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { type CrewSearch, parseCrewSearch } from './crewSearch';

/** The address after `patch`, whatever older words the one before used. */
export function nextCrewSearch(
  previous: Record<string, unknown>,
  patch: Partial<CrewSearch>,
): CrewSearch {
  const shown = parseCrewSearch(previous);
  // Another task opens at the side unless it says otherwise.
  const at = 'task' in patch ? patch.at : shown.at;
  // A task and a thread take the same place: opening one puts the other away.
  const next = { ...shown, ...patch, at };
  if (patch.task) next.thread = undefined;
  if (patch.thread) {
    next.task = undefined;
    next.at = undefined;
  }
  return parseCrewSearch(next);
}

/** Moves within the 協作 page: what is given replaces what the address had. */
export function useCrewNav() {
  const navigate = useNavigate();
  return useCallback(
    (patch: Partial<CrewSearch>) => {
      void navigate({
        to: '/team',
        search: (previous) => nextCrewSearch(previous as Record<string, unknown>, patch),
        replace: true,
      });
    },
    [navigate],
  );
}
