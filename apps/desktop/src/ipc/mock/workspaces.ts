import { commandOf } from '@/features/accounts/accountStatus';
import { isWithin } from '@/lib/paths';
import type { Methods } from '../methods';
import type { FolderView } from '../types';
import { HOME } from './fixtures';
import type { MockRuntime } from './runtime';

// Each account's own folder on this computer ("This computer"), as `folder.workspace` makes it:
// `~/Claude Manager/<name>`, shared with that account alone. The mock has no disk, so a name
// counts as taken while a shared folder or another account's record uses it.

const PARENT = `${HOME}/Claude Manager`;
const MAX_FOLDERS = 64;
const REFUSED = new Set(['/', '\\', ':', '*', '?', '"', '<', '>', '|']);
const DEVICES = new Set(['CON', 'PRN', 'AUX', 'NUL', 'CONIN$', 'CONOUT$']);

function isDevice(name: string): boolean {
  const stem = (name.split('.')[0] ?? name).trimEnd().toUpperCase();
  return DEVICES.has(stem) || /^(COM|LPT)[1-9¹²³]$/.test(stem);
}

/** A name macOS and Windows both accept, as the daemon makes it from the account's name. */
export function folderName(name: string, fallback: string): string {
  const replaced = [...name]
    .map((character) =>
      REFUSED.has(character) || (character.codePointAt(0) ?? 0) < 0x20 ? '_' : character,
    )
    .join('');
  const trimmed = replaced.replace(/^[.\s]+|[.\s]+$/g, '');
  if (trimmed === '') return fallback;
  return isDevice(trimmed) ? `_${trimmed}` : trimmed;
}

type Handler<M extends keyof Methods> = (params: Methods[M]['params']) => Methods[M]['result'];

export function workspaceHandler(
  runtime: MockRuntime,
  changed: (folder: FolderView) => FolderView,
): Handler<'folder.workspace'> {
  const isTaken = (path: string, owner: string) => {
    const lower = path.toLowerCase();
    const records = [...runtime.state.workspaces].filter(([instance]) => instance !== owner);
    return (
      records.some(([, other]) => other.toLowerCase() === lower) ||
      runtime.state.folders.some((folder) => {
        const shared = folder.path.toLowerCase();
        return shared === lower || isWithin(shared, lower);
      })
    );
  };

  const freePath = (name: string, owner: string) => {
    for (let number = 1; ; number += 1) {
      const path = `${PARENT}/${number === 1 ? name : `${name} ${number}`}`;
      if (!isTaken(path, owner)) return path;
    }
  };

  return ({ instance }) => {
    const entry = runtime.findInstance(instance);
    const { id } = entry.instance;
    const account = commandOf(entry);
    const { state } = runtime;
    const recorded = state.workspaces.get(id);
    const path = recorded ?? freePath(folderName(entry.instance.name, account), id);
    const lower = path.toLowerCase();

    const overlapping = state.folders.filter((folder) => {
      const shared = folder.path.toLowerCase();
      return shared !== lower && (isWithin(lower, shared) || isWithin(shared, lower));
    });
    if (overlapping.length > 0) {
      runtime.fail('workspace_overlaps_shared', `${path} would overlap shared folders`, {
        path,
        folder: overlapping.map((folder) => folder.path).join(', '),
        account,
      });
    }

    const existing = state.folders.find((folder) => folder.path.toLowerCase() === lower);
    if (existing) {
      let isChanged = recorded === undefined || existing.workspaceOf !== id;
      if (!existing.instances.includes(id)) {
        existing.instances = [...existing.instances, id];
        isChanged = true;
      }
      if (existing.state !== 'ok') {
        // Made again where it was.
        existing.state = 'ok';
        isChanged = true;
      }
      state.workspaces.set(id, path);
      existing.workspaceOf = id;
      return isChanged ? changed(existing) : structuredClone(existing);
    }
    if (state.folders.length >= MAX_FOLDERS) {
      runtime.fail('too_many_folders', 'too many folders', { limit: String(MAX_FOLDERS) });
    }
    state.workspaces.set(id, path);
    const folder: FolderView = {
      id: crypto.randomUUID(),
      path,
      instances: [id],
      readOnly: [],
      state: 'ok',
      createdAt: runtime.timestamp(),
      workspaceOf: id,
    };
    state.folders.push(folder);
    return changed(folder);
  };
}
