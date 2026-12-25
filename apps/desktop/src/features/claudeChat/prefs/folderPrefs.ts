// The effort and permission mode the person last picked for a folder of an account, and whom they
// last chose to talk with there, so a new chat tab there starts the same way. Only what the person
// picked is kept, never plan mode or full access. Saved in this window's storage like the recent
// folders, and checked when read back. The model is written and read only for an agent that keeps
// none itself: `/model` keeps the CLI's own default, and what older versions saved for Claude
// still reads back.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import type { Provider } from '@/ipc/types';
import type { ChatMode } from '../chatModel';
import { type SaidProvider, saidProvider } from '../provider';
import { isRecord } from '../wireValues';

const MAX_FOLDERS = 200;
const MAX_VALUE_CHARS = 256;
const STORAGE_KEY = 'cm:chat-folders';

export type RememberedMode = 'default' | 'acceptEdits' | 'auto';

export interface FolderPrefs {
  model: string | null;
  effort: string | null;
  mode: RememberedMode | null;
  /** Whose agent new conversations there are with, kept with Claude's; Claude goes unsaid. */
  provider?: Provider;
}

const NONE: FolderPrefs = { model: null, effort: null, mode: null };
const MODES: readonly RememberedMode[] = ['default', 'acceptEdits', 'auto'];

interface FolderPrefsState {
  /** By account and folder; the folder picked in most recently comes last. */
  folders: Record<string, FolderPrefs>;
}

/** Claude's are by account and folder alone, as they always were; another agent's say its name. */
function keyOf(instance: string, cwd: string, said: SaidProvider): string {
  const { provider } = saidProvider(said);
  return JSON.stringify(provider ? [instance, cwd, provider] : [instance, cwd]);
}

function value(raw: unknown): string | null | undefined {
  if (raw === null) return null;
  return typeof raw === 'string' && raw.length > 0 && raw.length <= MAX_VALUE_CHARS
    ? raw
    : undefined;
}

function mode(raw: unknown): RememberedMode | null | undefined {
  if (raw === null) return null;
  return MODES.find((item) => item === raw);
}

/** The new value when it is one this app may keep, else the old one. */
function kept<T>(next: T | undefined, current: T): T {
  return next === undefined ? current : next;
}

/** Prefs as stored, or null when any part of them is not what this app writes. */
function checked(raw: unknown): FolderPrefs | null {
  if (!isRecord(raw)) return null;
  const prefs = { model: value(raw.model), effort: value(raw.effort), mode: mode(raw.mode) };
  return prefs.model === undefined || prefs.effort === undefined || prefs.mode === undefined
    ? null
    : ({ ...prefs, ...saidProvider(raw.provider as SaidProvider) } as FolderPrefs);
}

function isKey(key: string): boolean {
  try {
    const parsed: unknown = JSON.parse(key);
    return (
      Array.isArray(parsed) &&
      (parsed.length === 2 || parsed.length === 3) &&
      parsed.every((part) => typeof part === 'string' && part.length > 0)
    );
  } catch {
    return false;
  }
}

/** What was saved, keeping only well-formed entries, at most the newest `MAX_FOLDERS`. */
function loaded(persisted: unknown): Record<string, FolderPrefs> {
  if (!isRecord(persisted) || !isRecord(persisted.folders)) return {};
  const entries = Object.entries(persisted.folders).flatMap(([key, raw]) => {
    const prefs = checked(raw);
    return prefs && isKey(key) ? [[key, prefs] as const] : [];
  });
  return Object.fromEntries(entries.slice(-MAX_FOLDERS));
}

export const useFolderPrefs = create<FolderPrefsState>()(
  persist(() => ({ folders: {} }), {
    name: STORAGE_KEY,
    storage: createJSONStorage(() => localStorage),
    partialize: (state) => ({ folders: state.folders }),
    merge: (persisted, current) => ({ ...current, folders: loaded(persisted) }),
  }),
);

export function readFolderPrefs(
  instance: string,
  cwd: string,
  provider?: SaidProvider,
): FolderPrefs {
  return useFolderPrefs.getState().folders[keyOf(instance, cwd, provider)] ?? NONE;
}

/**
 * What a conversation last in `mode` starts again in. Full access is asked for every time, so its
 * folder's mode goes for it, or manual approval: said to the daemon, which would otherwise go back
 * to the mode the conversation first started in.
 */
export function modeToStartAgain(
  mode: ChatMode,
  folder: { instance: string; cwd: string; provider?: SaidProvider } | null,
): ChatMode {
  if (mode !== 'bypass') return mode;
  const kept = folder && readFolderPrefs(folder.instance, folder.cwd, folder.provider);
  return kept?.mode ?? 'default';
}

/** Keeps what the person picked; a mode other than the three it may keep is left as it was. */
export function rememberFolderPrefs(
  instance: string,
  cwd: string,
  patch: Partial<FolderPrefs>,
  provider?: SaidProvider,
): void {
  if (instance === '' || cwd === '') return;
  const key = keyOf(instance, cwd, provider);
  useFolderPrefs.setState((state) => {
    const current = state.folders[key] ?? NONE;
    const next: FolderPrefs = {
      model: kept(value(patch.model), current.model),
      effort: kept(value(patch.effort), current.effort),
      mode: kept(mode(patch.mode), current.mode),
      ...saidProvider(patch.provider ?? current.provider),
    };
    if (
      next.model === current.model &&
      next.effort === current.effort &&
      next.mode === current.mode &&
      next.provider === current.provider
    ) {
      return state;
    }
    const { [key]: _previous, ...others } = state.folders;
    const entries = [...Object.entries(others), [key, next] as const];
    return { folders: Object.fromEntries(entries.slice(-MAX_FOLDERS)) };
  });
}

export function forgetFolderPrefs(): void {
  useFolderPrefs.setState({ folders: {} });
}
