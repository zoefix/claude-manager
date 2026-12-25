import { commandOf } from '@/features/accounts/accountStatus';
import { isWithin } from '@/lib/paths';
import type { Methods } from '../methods';
import type { FolderView } from '../types';
import type { MockRuntime } from './runtime';
import { workspaceHandler } from './workspaces';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const MAX_FOLDERS = 64;
/** Linux's own folders, as cm-model's `LINUX_RESERVED_PATHS` lists them. */
const LINUX_RESERVED_PATHS = [
  '/bin',
  '/boot',
  '/dev',
  '/etc',
  '/home',
  '/lib',
  '/lib32',
  '/lib64',
  '/libx32',
  '/mnt/cm',
  '/mnt/cm-host',
  '/proc',
  '/root',
  '/run',
  '/sbin',
  '/srv',
  '/sys',
  '/tmp',
  '/usr',
  '/var',
];

interface Refusal {
  code: 'folder_forbidden' | 'folder_replaces_linux';
  params: Record<string, string>;
}

function hasControlCharacter(text: string): boolean {
  return [...text].some((character) => (character.codePointAt(0) ?? 0) < 0x20);
}

/** The folder of Linux's own that a folder bound at `path` would cover, compared name by name. */
function coveredLinuxPath(path: string): string | null {
  const names = path.split('/').filter(Boolean);
  if (names.length === 0) return '/';
  return (
    LINUX_RESERVED_PATHS.find((reserved) => {
      const parts = reserved.split('/').filter(Boolean);
      return names
        .slice(0, Math.min(names.length, parts.length))
        .every((name, index) => name === parts[index]);
    }) ?? null
  );
}

/**
 * The rules from docs/data-model.md, simplified: the mock has no real file system. Any folder
 * may be shared except Claude Manager's own and those that would cover Linux's own.
 */
function refusal(path: string, ownFolders: string[]): Refusal | null {
  if (!path.startsWith('/') || /\/\.\.?(\/|$)|\/\//.test(path) || hasControlCharacter(path)) {
    return { code: 'folder_forbidden', params: { path } };
  }
  const lower = path.toLowerCase();
  if (ownFolders.some((folder) => isWithin(lower, folder.toLowerCase()))) {
    return { code: 'folder_forbidden', params: { path } };
  }
  const linuxPath = coveredLinuxPath(path);
  return linuxPath
    ? { code: 'folder_replaces_linux', params: { path, linux_path: linuxPath } }
    : null;
}

export function folderHandlers(runtime: MockRuntime) {
  const resolveIds = (references: string[]) =>
    references.map((reference) => runtime.findInstance(reference).instance.id);
  const commandFor = (id: string) => commandOf(runtime.findInstance(id));
  const refusalOf = (path: string) => {
    const { dataDir, logDir } = runtime.systemStatus();
    return refusal(path, [dataDir, logDir, runtime.state.shortcuts.dir]);
  };

  const changed = (folder: FolderView) => {
    runtime.emit({ event: 'folder.changed', data: structuredClone(folder) });
    return structuredClone(folder);
  };

  const list: Handler<'folder.list'> = () => structuredClone(runtime.state.folders);

  const add: Handler<'folder.add'> = ({ path, instances, replace }) => {
    const canonical = path === '/' ? path : path.replace(/\/+$/, '');
    const refused = refusalOf(canonical);
    if (refused) runtime.fail(refused.code, `${canonical} may not be shared`, refused.params);
    if (/\/[^/]+\.[a-z0-9]{1,5}$/i.test(canonical) && !/\.(app|d)$/i.test(canonical)) {
      runtime.fail('not_a_directory', `${canonical} is not a folder`, { path: canonical });
    }
    let access = resolveIds(instances);
    let readOnly: string[] = [];
    const folders = runtime.state.folders;
    const existing = folders.find(
      (folder) => folder.path.toLowerCase() === canonical.toLowerCase(),
    );
    if (existing) {
      // Accounts that had access keep their mode; the new ones may change the folder.
      existing.instances = [...new Set([...existing.instances, ...access])];
      existing.state = 'ok';
      return changed(existing);
    }

    // Shared folders never overlap; see docs/protocol.md.
    const outer = folders
      .filter((folder) => isWithin(canonical.toLowerCase(), folder.path.toLowerCase()))
      .sort((a, b) => b.path.length - a.path.length)[0];
    if (outer) {
      const missing = access.filter((id) => !outer.instances.includes(id));
      if (missing.length === 0) return structuredClone(outer);
      runtime.fail('folder_inside_shared', `${canonical} is inside ${outer.path}`, {
        path: canonical,
        folder: outer.path,
        accounts: missing.map(commandFor).join(', '),
      });
    }
    const inner = folders.filter((folder) =>
      isWithin(folder.path.toLowerCase(), canonical.toLowerCase()),
    );
    if (inner.length > 0) {
      if (!replace) {
        runtime.fail('folder_contains_shared', `${canonical} contains shared folders`, {
          path: canonical,
          folders: inner.map((folder) => folder.path).join(', '),
          count: String(inner.length),
        });
      }
      access = [...new Set([...access, ...inner.flatMap((folder) => folder.instances)])];
      // An account that only read a folder inside keeps only reading the whole.
      readOnly = [...new Set(inner.flatMap((folder) => folder.readOnly))];
      runtime.state.folders = folders.filter((folder) => !inner.includes(folder));
      for (const folder of inner)
        runtime.emit({ event: 'folder.removed', data: { id: folder.id } });
    }

    if (runtime.state.folders.length >= MAX_FOLDERS) {
      runtime.fail('too_many_folders', 'too many folders', { limit: String(MAX_FOLDERS) });
    }
    const folder: FolderView = {
      id: crypto.randomUUID(),
      path: canonical,
      instances: [...new Set(access)],
      readOnly,
      state: 'ok',
      createdAt: runtime.timestamp(),
    };
    runtime.state.folders.push(folder);
    return changed(folder);
  };

  const setAccess: Handler<'folder.setAccess'> = ({ id, instances }) => {
    const folder = runtime.findFolder(id);
    for (const instanceId of instances) runtime.findInstance(instanceId);
    // Accounts kept keep their mode; added ones may change the folder.
    folder.instances = [...new Set(instances)];
    folder.readOnly = folder.readOnly.filter((other) => folder.instances.includes(other));
    return changed(folder);
  };

  const setReadOnly: Handler<'folder.setReadOnly'> = ({ id, instance, readOnly }) => {
    const folder = runtime.findFolder(id);
    const entry = runtime.findInstance(instance);
    const account = entry.instance.id;
    if (!folder.instances.includes(account)) {
      runtime.fail('folder_not_shared', `${folder.path} is not shared with the account`, {
        path: folder.path,
        account: commandOf(entry),
      });
    }
    folder.readOnly = folder.instances.filter((other) =>
      other === account ? readOnly : folder.readOnly.includes(other),
    );
    return changed(folder);
  };

  const remove: Handler<'folder.remove'> = ({ id }) => {
    runtime.findFolder(id);
    runtime.state.folders = runtime.state.folders.filter((folder) => folder.id !== id);
    runtime.emit({ event: 'folder.removed', data: { id } });
    return null;
  };

  const refresh: Handler<'folder.refresh'> = async ({ id }) => {
    const folder = runtime.findFolder(id);
    await runtime.sleep(400);
    if (folder.state === 'missing') {
      const params: Record<string, string> = { path: folder.path };
      if (folder.issue?.cause === 'diskMissing') params.reason = 'disk_missing';
      runtime.fail('folder_missing', `${folder.path} no longer exists`, params);
    }
    folder.state = 'ok';
    delete folder.issue;
    return changed(folder);
  };

  const check: Handler<'folder.check'> = ({ path, instance }) => {
    const entry = runtime.findInstance(instance);
    const containing = runtime.state.folders
      .filter((folder) => isWithin(path, folder.path))
      .sort((a, b) => b.path.length - a.path.length)[0];
    const isShared = containing?.instances.includes(entry.instance.id) ?? false;
    // As the daemon does: inside another shared folder, suggest that folder; otherwise the path.
    const suggestion = isShared ? null : (containing?.path ?? (refusalOf(path) ? null : path));
    return {
      folder: containing ? structuredClone(containing) : null,
      isShared,
      suggestion,
    };
  };

  return {
    'folder.list': list,
    'folder.add': add,
    'folder.setAccess': setAccess,
    'folder.setReadOnly': setReadOnly,
    'folder.remove': remove,
    'folder.refresh': refresh,
    'folder.check': check,
    'folder.workspace': workspaceHandler(runtime, changed),
  };
}

/** Whether `cwd` is inside a folder shared with the account, as `terminal.attach` checks. */
export function sharedFolderFor(runtime: MockRuntime, instanceId: string, cwd: string) {
  return runtime.state.folders.find(
    (folder) => folder.instances.includes(instanceId) && isWithin(cwd, folder.path),
  );
}
