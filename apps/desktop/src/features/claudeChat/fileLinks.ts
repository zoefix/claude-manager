// Which words of a message are files or web pages someone can open. A path is only a guess at
// what the model meant: whether it exists, and where, is the shell's to check.
import { isInWorktree } from './worktree/worktreeModel';

export interface FileTarget {
  /** As written: absolute, `~/…`, or relative to the session's folder. */
  path: string;
  line?: number;
}

const MAX_PATH_CHARS = 1024;
const MAX_URL_CHARS = 8192;
const PATH_CHARS = /^[\p{L}\p{N}_@+.~/-]+$/u;
const LINE_SUFFIX = /(?::(\d{1,7})(?::\d{1,5})?|#L(\d{1,7})(?:-L?\d{1,7})?)$/;
const EXTENSION = /\.([A-Za-z0-9][A-Za-z0-9_-]{0,9})$/;
const STEM_LETTER = /\p{L}/u;

/** A bare file name needs one of these to count as a file rather than, say, `user.name`. */
const KNOWN_EXTENSIONS = new Set([
  ...['md', 'mdx', 'markdown', 'txt', 'rst', 'adoc', 'csv', 'tsv', 'log', 'pdf'],
  ...['json', 'jsonc', 'json5', 'yaml', 'yml', 'toml', 'ini', 'cfg', 'conf', 'env', 'lock', 'xml'],
  ...['ts', 'tsx', 'js', 'jsx', 'mjs', 'cjs', 'mts', 'cts', 'vue', 'svelte', 'astro'],
  ...['css', 'scss', 'sass', 'less', 'html', 'htm', 'svg'],
  ...['rs', 'py', 'pyi', 'go', 'java', 'kt', 'kts', 'swift', 'm', 'mm', 'c', 'h', 'cc', 'cpp'],
  ...['hpp', 'cs', 'fs', 'rb', 'php', 'pl', 'lua', 'r', 'scala', 'dart', 'ex', 'exs', 'erl'],
  ...['hs', 'ml', 'zig', 'nim', 'sql', 'graphql', 'gql', 'proto', 'gradle', 'tf', 'hcl'],
  ...['sh', 'bash', 'zsh', 'fish', 'ps1', 'bat', 'cmd'],
]);
/** Names of projects that read like files; a bare `App.js` still is one. */
const NOT_FILES = new Set(
  ['node.js', 'next.js', 'nuxt.js', 'vue.js', 'react.js', 'express.js', 'three.js', 'd3.js'].concat(
    ['chart.js', 'deno.js', 'ember.js', 'backbone.js', 'socket.io', 'alpine.js', 'solid.js'],
  ),
);
const KNOWN_NAMES = new Set([
  ...['Dockerfile', 'Makefile', 'Justfile', 'Gemfile', 'Rakefile', 'Procfile', 'LICENSE'],
  ...['README', 'CHANGELOG', '.gitignore', '.gitattributes', '.editorconfig', '.npmrc', '.env'],
]);

const URL_END = /[.,;:!?'"*_~)\]}>。，、；：！？」』）】〉》…]+$/u;

/** A web page's address, or null. Credentials and anything but http(s) are refused. */
export function webUrl(text: string): string | null {
  if (text.length > MAX_URL_CHARS || /[\s<>"`]/.test(text)) return null;
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return null;
  }
  const isWeb = url.protocol === 'https:' || url.protocol === 'http:';
  return isWeb && url.hostname !== '' && url.username === '' && url.password === '' ? text : null;
}

/**
 * How much of what follows `http(s)://` in running text belongs to the address: trailing
 * punctuation ends the sentence, and a `)` closes a bracket opened before the address.
 */
export function urlLength(candidate: string): number {
  let end = candidate.replace(URL_END, '').length;
  let opened = 0;
  for (const character of candidate.slice(0, end)) {
    if (character === '(') opened += 1;
    else if (character === ')') opened -= 1;
  }
  // Keep the closing brackets that balance ones inside the address, such as Wikipedia's.
  while (opened > 0 && candidate[end] === ')') {
    end += 1;
    opened -= 1;
  }
  return end;
}

/**
 * The file a piece of text names, or null. `strict` is for running text, where a word needs a
 * folder and an extension (`docs/setup.md`); code spans may also name a bare file
 * (`README.md`) or a folder (`src/`).
 */
export function fileTarget(text: string, { strict }: { strict: boolean }): FileTarget | null {
  const trimmed = text.trim();
  if (trimmed === '' || trimmed.length > MAX_PATH_CHARS || trimmed.includes('://')) return null;
  const suffix = LINE_SUFFIX.exec(trimmed);
  const path = suffix ? trimmed.slice(0, suffix.index) : trimmed;
  const line = suffix ? Number(suffix[1] ?? suffix[2]) : undefined;
  if (!PATH_CHARS.test(path) || path.startsWith('-') || path.includes('//')) return null;
  if (path.startsWith('~') && !path.startsWith('~/')) return null;

  const segments = path.split('/').filter((segment) => segment !== '');
  const name = segments[segments.length - 1] ?? '';
  const hasFolder = path.includes('/');
  const isFolder = path.endsWith('/') && segments.length > 0;
  const extension = EXTENSION.exec(name)?.[1];
  const stem = extension === undefined ? name : name.slice(0, -extension.length - 1);
  const isNamedFile =
    (extension !== undefined && (stem === '' || STEM_LETTER.test(stem))) || KNOWN_NAMES.has(name);

  let isFile: boolean;
  if (strict) {
    isFile = hasFolder && !isFolder && extension !== undefined && STEM_LETTER.test(stem);
  } else if (hasFolder) {
    isFile = isFolder || isNamedFile;
  } else if (NOT_FILES.has(name.toLowerCase())) {
    isFile = false;
  } else {
    isFile =
      KNOWN_NAMES.has(name) ||
      (extension !== undefined &&
        KNOWN_EXTENSIONS.has(extension.toLowerCase()) &&
        STEM_LETTER.test(stem));
  }
  if (!isFile) return null;
  return line !== undefined && line > 0 ? { path, line } : { path };
}

const DRIVE_PATH = /^(?:\\\\\?\\)?([A-Za-z]):\\(.*)$/;

/**
 * Where a folder of this computer appears inside Linux, as `cm_model::guest_path` has it: the
 * same path on the Mac; on Windows, `C:\…` under `/mnt/cm-host/c/…`, the root of a drive too.
 * Null for a Windows path Linux cannot see that way.
 */
export function guestFolder(hostPath: string): string | null {
  if (hostPath.startsWith('/')) return hostPath;
  const drive = DRIVE_PATH.exec(hostPath);
  if (!drive?.[1]) return null;
  const root = `/mnt/cm-host/${drive[1].toLowerCase()}`;
  if (!drive[2]) return root;
  const parts = drive[2].split('\\');
  const isPlain = parts.every(
    (part) =>
      part !== '' && part !== '.' && part !== '..' && !/[:/]/.test(part) && !/\p{Cc}/u.test(part),
  );
  return isPlain ? `${root}/${parts.join('/')}` : null;
}

const GUEST_DRIVE = /^\/mnt\/cm-host\/([a-z])(?:\/(.*))?$/;

/**
 * A Linux path as this computer names it: unchanged on the Mac, `/mnt/cm-host/c/…` → `C:\…`
 * when `tabCwd` is a Windows path. A path only Linux has stays as it is, and so does one that
 * would climb on Windows: a `\` there is a separator, so `..\..` in a Linux name would climb.
 */
export function hostPath(guest: string, tabCwd: string): string {
  if (!DRIVE_PATH.test(tabCwd)) return guest;
  const drive = GUEST_DRIVE.exec(guest);
  if (!drive?.[1]) return guest;
  const parts = (drive[2] ?? '').split(/[\\/]/).filter((part) => part !== '' && part !== '.');
  if (parts.includes('..')) return guest;
  return `${drive[1].toUpperCase()}:\\${parts.join('\\')}`;
}

/**
 * The folder a session's relative paths start from: the worktree it is in (as Linux names it),
 * else the tab's own. A tab whose folder already lies in that worktree keeps its own.
 */
export function sessionFolder(tabCwd: string, worktree: string | null): string {
  if (worktree === null) return tabCwd;
  const folder = guestFolder(tabCwd);
  return folder !== null && isInWorktree(folder, { path: worktree }) ? tabCwd : worktree;
}

/**
 * `target` as an absolute Linux path, with `.` and `..` worked out against the session's
 * folder (`cwd`, as this computer or Linux names it). Null for a path in the Linux user's home
 * (`~/…`), which this computer cannot see, and for one that climbs above `/`.
 */
export function guestPath(target: string, cwd: string): string | null {
  if (target.startsWith('~')) return null;
  let base = '';
  if (!target.startsWith('/')) {
    const folder = guestFolder(cwd);
    if (folder === null) return null;
    base = folder;
  }
  const parts: string[] = [];
  for (const segment of `${base}/${target}`.split('/')) {
    if (segment === '' || segment === '.') continue;
    if (segment === '..') {
      if (parts.length === 0) return null;
      parts.pop();
    } else {
      parts.push(segment);
    }
  }
  return `/${parts.join('/')}`;
}
