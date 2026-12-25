import catalogEn from '@errors/errors.en.json';
import catalogJa from '@errors/errors.ja.json';
import windowsEn from '@errors/errors.windows.en.json';
import windowsJa from '@errors/errors.windows.ja.json';
import windowsZhCN from '@errors/errors.windows.zh-CN.json';
import windowsZhTW from '@errors/errors.windows.zh-TW.json';
import catalogZhCN from '@errors/errors.zh-CN.json';
import catalogZhTW from '@errors/errors.zh-TW.json';
import type { ApiError, ErrorCode, Language } from '@/ipc/types';
import { formatBytes, formatList } from '@/lib/format';
import { tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { diskErrorText } from './diskText';
import { i18n, languageTag } from './index';

export interface ErrorText {
  /** What happened. */
  title: string;
  /** How to fix it. */
  hint: string;
}

/** Both, where there is one line for them. */
export function inOneLine({ title, hint }: ErrorText): string {
  return `${title}${i18n.language === 'en' ? '. ' : '。'}${hint}`;
}

type Catalog = Record<string, ErrorText | undefined>;

const catalogs: Record<Language, Catalog> = {
  en: catalogEn,
  'zh-TW': catalogZhTW,
  'zh-CN': catalogZhCN,
  ja: catalogJa,
};

// The shared catalogs are worded for the Mac; on Windows these replace the entries that say so.
const windowsCatalogs: Record<Language, Catalog> = {
  en: windowsEn,
  'zh-TW': windowsZhTW,
  'zh-CN': windowsZhCN,
  ja: windowsJa,
};

function catalogEntry(code: string, language: Language): ErrorText | undefined {
  return (isWindows() ? windowsCatalogs[language][code] : undefined) ?? catalogs[language][code];
}

/**
 * Same rule as `fill_placeholders` in cm-proto, so the app and the command line tool show
 * identical text: `{name}` is replaced when a value exists and kept otherwise.
 */
export function fillPlaceholders(template: string, params: Record<string, string> = {}): string {
  return template.replace(/\{([^{}]*)\}/g, (match, name: string) => params[name] ?? match);
}

export function placeholderNames(template: string): string[] {
  return [...template.matchAll(/\{([^{}]*)\}/g)].map((match) => match[1] ?? '');
}

export function hasCatalogEntry(code: ErrorCode, language: Language): boolean {
  return catalogs[language][code] !== undefined;
}

// The daemon fills these with absolute paths, or with lists joined by ", ".
const PATH_PARAMS = new Set(['path', 'folder', 'dir', 'file']);
const LIST_PARAMS = new Set(['accounts', 'folders', 'proxies']);

/** Parameters as people read them: the home folder as `~`, lists joined the language's way. */
export function displayParams(
  params: Record<string, string> = {},
  language: Language,
): Record<string, string> {
  return Object.fromEntries(
    Object.entries(params).map(([key, value]) => {
      if (PATH_PARAMS.has(key)) return [key, tildePath(value)];
      if (LIST_PARAMS.has(key)) {
        return [key, formatList(value.split(', ').map(tildePath), languageTag(language))];
      }
      return [key, value];
    }),
  );
}

/** The UI texts that say why Windows can't run Linux, by the daemon's `reason`. */
const VIRTUALIZATION_REASONS = {
  feature_off: 'featureOff',
  restart_pending: 'restartPending',
  not_running: 'notRunning',
  runtime_verification_failed: 'runtimeVerificationFailed',
  runtime_failed: 'runtimeFailed',
} as const;

/**
 * The UI texts that say what company policy blocked about the local account Linux runs as for
 * a domain or Microsoft Entra ID user, and what IT has to allow, by the daemon's `reason`.
 */
const HELPER_REASONS = {
  windows_helper_account: 'account',
  windows_helper_logon: 'logon',
  windows_helper_conflict: 'conflict',
} as const;

/** The daemon's `reason` when the Windows runtime service isn't running and couldn't be started. */
const RUNTIME_SERVICE_STOPPED = 'windows_runtime_service_stopped';

const IN_USE_ITEMS = ['linux_disk', 'account_files', 'archive_file', 'workspace'] as const;

/** Where an account copy is saved or prepared, explained with the sizes the daemon measured. */
function archiveText(error: ApiError, language: Language): ErrorText | null {
  const params = error.params ?? {};
  const raw = params.reason ?? '';
  const t = i18n.getFixedT(language);
  const path = tildePath(params.path ?? '');
  const bytes = (value: string | undefined) => {
    const number = Number(value);
    return value && Number.isFinite(number) ? formatBytes(number, languageTag(language)) : null;
  };
  if (error.code === 'folder_access_denied' && raw === 'archive_destination') {
    return {
      title: t('accountTransfer.errors.destinationDeniedTitle', { path }),
      hint: t(
        isWindows()
          ? 'accountTransfer.errors.windows.destinationDeniedHint'
          : 'accountTransfer.errors.destinationDeniedHint',
      ),
    };
  }
  if (error.code === 'folder_missing' && raw === 'archive_destination') {
    return {
      title: t('accountTransfer.errors.destinationMissingTitle', { path }),
      hint: t('accountTransfer.errors.destinationMissingHint'),
    };
  }
  if (error.code === 'not_enough_disk' && raw === 'archive_destination') {
    const needed = bytes(params.needed);
    const available = bytes(params.available);
    return {
      title: t('accountTransfer.errors.destinationSpaceTitle'),
      hint:
        needed && available
          ? t('accountTransfer.errors.destinationSpaceHint', { needed, available })
          : t('accountTransfer.errors.destinationSpaceHintPlain'),
    };
  }
  if (error.code === 'not_enough_disk' && raw === 'archive_workspace') {
    const drive = /^[A-Z]$/.test(params.drive ?? '') ? params.drive : null;
    const needed = bytes(params.needed);
    const available = bytes(params.available);
    const shortBy = Number(params.needed) - Number(params.available);
    const missing = shortBy > 0 ? bytes(String(shortBy)) : null;
    return {
      title: drive
        ? t('accountTransfer.errors.workspaceDriveTitle', { drive })
        : t('accountTransfer.errors.workspaceSpaceTitle'),
      hint:
        needed && available && missing
          ? t('accountTransfer.errors.workspaceNeedHint', { needed, available, missing })
          : available
            ? t('accountTransfer.errors.workspaceSpaceHint', { available })
            : t('accountTransfer.errors.workspaceSpaceHintPlain'),
    };
  }
  const item = IN_USE_ITEMS.find((known) => known === params.item);
  if (error.code === 'file_in_use' && item) {
    return {
      title: t(`accountTransfer.errors.inUse.${item}`),
      hint: catalogEntry('file_in_use', language)?.hint ?? '',
    };
  }
  return null;
}

/**
 * Why a shared folder could not be opened, as the Mac says it: macOS refusing the background
 * service, the folder's own permissions, or its disk not connected. The catalog's text covers
 * every cause at once, and Windows has its own.
 */
function folderText(error: ApiError, language: Language): ErrorText | null {
  if (isWindows()) return null;
  const raw = error.params?.reason ?? '';
  const isDenial = error.code === 'folder_access_denied' && Object.hasOwn(FOLDER_DENIALS, raw);
  const cause = isDenial
    ? FOLDER_DENIALS[raw as keyof typeof FOLDER_DENIALS]
    : error.code === 'folder_missing' && raw === 'disk_missing'
      ? 'diskMissing'
      : null;
  if (!cause) return null;
  const t = i18n.getFixedT(language);
  const path = tildePath(error.params?.path ?? '');
  return {
    title: t(`folders.errors.${cause}.title`, { path }),
    hint: t(`folders.errors.${cause}.hint`),
  };
}

const FOLDER_DENIALS = { refused: 'refused', no_permission: 'noPermission' } as const;

/**
 * The catalog is about a link just pasted, cut short most of the time. This names a saved
 * proxy, and what a proxy is refused for.
 */
function proxyLinkText(error: ApiError, language: Language): ErrorText | null {
  const general = catalogEntry(error.code, language);
  if (error.code !== 'proxy_link_invalid' || !general) return null;
  const { proxy, reason = '', setting } = error.params ?? {};
  const t = i18n.getFixedT(language);
  const title = proxy ? t('errorReason.proxyLink.savedTitle', { proxy }) : general.title;
  if (Object.hasOwn(PROXY_PROBLEMS, reason)) {
    const problem = PROXY_PROBLEMS[reason as keyof typeof PROXY_PROBLEMS];
    return { title, hint: t(`errorReason.proxyLink.${problem}`) };
  }
  if (setting && Object.hasOwn(REFUSED_SETTINGS, reason)) {
    const refused = REFUSED_SETTINGS[reason as keyof typeof REFUSED_SETTINGS];
    return { title, hint: t(`errorReason.proxyLink.${refused}`, { setting }) };
  }
  return { title, hint: general.hint };
}

/** Reasons whose text names no setting. */
const PROXY_PROBLEMS = {
  repeated_setting: 'repeated',
  skips_verification: 'skipsVerification',
  front_missing: 'frontMissing',
  same_tag: 'sameTag',
  front_loop: 'frontLoop',
  several_proxies: 'severalProxies',
  credentials: 'credentials',
  one_server: 'oneServer',
  front_unclear: 'frontUnclear',
} as const;

const REFUSED_SETTINGS = {
  forbidden_setting: 'forbidden',
  environment_value: 'environment',
  forbidden_mask: 'mask',
} as const;

/**
 * The proxies one goes through first. The catalog names the saved one on the way; front nodes
 * pasted together with a proxy have no name, and each refusal has its own reason.
 */
function proxyFrontText(error: ApiError, language: Language): ErrorText | null {
  const general = catalogEntry(error.code, language);
  if (!general) return null;
  const params = displayParams(error.params, language);
  const { proxy, front, proxies, reason, limit } = params;
  const t = i18n.getFixedT(language);
  switch (error.code) {
    case 'proxy_in_use':
      if (!proxies) return null;
      return {
        title: fillPlaceholders(general.title, params),
        hint: t('errorReason.proxyFront.inUse', { proxies }),
      };
    case 'proxy_front_unreachable':
      if (front || !proxy) return null;
      return {
        title: t('errorReason.proxyFront.ownUnreachableTitle', { proxy }),
        hint: t('errorReason.proxyFront.ownUnreachableHint'),
      };
    case 'proxy_exit_unreachable':
      if (front || !proxy) return null;
      return {
        title: t('errorReason.proxyFront.ownWorksTitle', { proxy }),
        hint: t('errorReason.proxyFront.ownWorksHint', { proxy }),
      };
    case 'proxy_front_invalid': {
      if (reason === 'export_size' && proxy) {
        return {
          title: t('errorReason.proxyFront.exportTitle', { proxy }),
          hint: t('errorReason.proxyFront.exportSize', { proxy }),
        };
      }
      let hint = fillPlaceholders(general.hint, params);
      if (reason === 'loop') hint = t('errorReason.proxyFront.loop');
      else if (reason === 'udp') hint = t('errorReason.proxyFront.udp');
      else if (reason === 'too_many' && proxy && limit) {
        hint = t('errorReason.proxyFront.tooMany', { proxy, limit });
      } else if (reason === 'servers' && proxy && limit) {
        hint = t('errorReason.proxyFront.servers', { proxy, limit });
      }
      const title = proxy
        ? fillPlaceholders(general.title, params)
        : t('errorReason.proxyFront.title');
      return { title, hint };
    }
    default:
      return null;
  }
}

/** What kept a conversation from its worktree, by the word its sandbox has for it. */
const WORKTREE_REASONS = {
  no_git: 'noGit',
  not_repository: 'notRepository',
  no_commits: 'noCommits',
  gone: 'gone',
  taken: 'taken',
  branch: 'branch',
  slow: 'slow',
} as const;

/** Why a conversation could not begin in its worktree; for any other reason, as git put it. */
function worktreeText(error: ApiError, language: Language): ErrorText | null {
  const general = catalogEntry(error.code, language);
  if (error.code !== 'worktree_failed' || !general) return null;
  const { reason = '', detail } = error.params ?? {};
  const { title } = general;
  const t = i18n.getFixedT(language);
  if (Object.hasOwn(WORKTREE_REASONS, reason)) {
    const why = WORKTREE_REASONS[reason as keyof typeof WORKTREE_REASONS];
    return { title, hint: t(`errorReason.worktree.${why}`) };
  }
  return detail ? { title, hint: t('errorReason.worktree.failed', { detail }) } : null;
}

/**
 * The keychain answers and keeps nothing for the proxy, whose settings came from another computer
 * or whose item was deleted: it has to be entered again, and trying again does not help.
 */
export function isProxyNotStored(error: ApiError): boolean {
  return error.code === 'keychain_failed' && error.params?.reason === 'not_stored';
}

/** Known reasons refine a general protocol code without displaying raw daemon text. */
function reasonText(error: ApiError, language: Language): ErrorText | null {
  const raw = error.params?.reason ?? '';
  const t = i18n.getFixedT(language);
  const archive = archiveText(error, language);
  if (archive) return archive;
  const folder = folderText(error, language);
  if (folder) return folder;
  const disk = diskErrorText(error, language, catalogEntry(error.code, language));
  if (disk) return disk;
  // Over by itself: Claude Desktop opened it a moment before its own Claude Code is there.
  if (error.code === 'conversation_in_use' && error.params?.place === 'desktop') {
    return {
      title: t('continueInDesktop.takingUp.title'),
      hint: t('continueInDesktop.takingUp.hint'),
    };
  }
  if (error.code === 'conversation_in_use' && error.params?.place === 'openInDesktop') {
    if (error.params.unsure) {
      return {
        title: t('continueInDesktop.problem.unsure.title'),
        hint: t('continueInDesktop.openThere.unsure'),
      };
    }
    return {
      title: t('continueInDesktop.openThere.title'),
      hint: t('continueInDesktop.openThere.hint'),
    };
  }
  // It has no window there that could be closed: it ends once what was asked of it is done.
  if (error.code === 'conversation_in_use' && error.params?.place === 'terminal') {
    return { title: t('errorReason.inTerminal.title'), hint: t('errorReason.inTerminal.hint') };
  }
  // Not a layout or version mismatch, which is what the catalog's text is about.
  if (error.code === 'account_archive_unsupported' && raw === 'linux_disk_damaged') {
    return {
      title: t('accountTransfer.diskDamagedTitle'),
      hint: t('accountTransfer.diskDamagedHint'),
    };
  }
  const proxy = proxyLinkText(error, language) ?? proxyFrontText(error, language);
  if (proxy) return proxy;
  if (isProxyNotStored(error)) {
    const name = error.params?.proxy;
    // Only one that the company manages has no name to say.
    if (!name) {
      return {
        title: t('errorReason.proxyNotStored.unnamed'),
        hint: t('managedProxy.problemHint'),
      };
    }
    return {
      title: t('errorReason.proxyNotStored.title', { proxy: name }),
      hint: t('errorReason.proxyNotStored.hint'),
    };
  }
  // The catalog's own title is about proxy passwords; its hint fits the phone pairings too.
  if (error.code === 'keychain_failed' && raw === 'phone_pairings') {
    return {
      title: t('errorReason.phonePairings.title'),
      hint: catalogEntry('keychain_failed', language)?.hint ?? '',
    };
  }
  if (error.code === 'invalid_request' && raw === 'terminal_image_limit') {
    return {
      title: t('errorReason.terminalImage.limit.title'),
      hint: t('errorReason.terminalImage.limit.hint'),
    };
  }
  // A build connected to another computer's background service leaves some things to the app
  // on that computer.
  if (error.code === 'invalid_request' && raw === 'remote_daemon') {
    return {
      title: t('errorReason.remoteDaemon.title'),
      hint: t('errorReason.remoteDaemon.hint'),
    };
  }
  if (error.code === 'invalid_request' && (raw === 'locked' || raw === 'page_locked')) {
    return {
      title: t('sharePages.errors.lockedTitle'),
      hint: t('sharePages.errors.lockedHint'),
    };
  }
  // The person's own link: trying again as it is would only say so again.
  if (error.code === 'codex_not_removed' && raw === 'linked') {
    return {
      title: catalogEntry('codex_not_removed', language)?.title ?? '',
      hint: t('errorReason.codexLinked'),
    };
  }
  if (error.code === 'claude_not_removed' && raw === 'linked') {
    return {
      title: catalogEntry('claude_not_removed', language)?.title ?? '',
      hint: t('errorReason.claudeLinked'),
    };
  }
  // No file is wrong by itself: two of them reach a server of one name in different ways.
  const server = error.params?.server;
  if (error.code === 'codex_settings_broken' && server) {
    return {
      title: t('errorReason.codexSameServer.title'),
      hint: t('errorReason.codexSameServer.hint', { server }),
    };
  }
  // The person's own `codex` had a server listening first, and that one is what does not go along.
  const version = error.params?.version;
  if (error.code === 'codex_server_failed' && version) {
    return {
      title: t('errorReason.codexOtherVersion.title'),
      hint: t('errorReason.codexOtherVersion.hint', { version }),
    };
  }
  const worktree = worktreeText(error, language);
  if (worktree) return worktree;
  if (error.code === 'update_failed' && raw === 'elevation_declined') {
    return {
      title: t('errorReason.updateDeclined.title'),
      hint: t('errorReason.updateDeclined.hint'),
    };
  }
  // The catalog names Claude Desktop; Google Chrome keeps its secrets in the same keyring.
  if (error.code === 'desktop_keyring_failed' && error.params?.app === 'chrome') {
    return {
      title: t('errorReason.chromeKeyring.title'),
      hint: catalogEntry('desktop_keyring_failed', language)?.hint ?? '',
    };
  }
  if (error.code === 'desktop_install_failed' && error.params?.app === 'chrome') {
    return {
      title: t('errorReason.chromeInstall.title'),
      hint: catalogEntry('desktop_install_failed', language)?.hint ?? '',
    };
  }
  if (error.code === 'desktop_unsupported' && error.params?.app === 'chrome') {
    return {
      title: t('errorReason.chromeUnsupported.title'),
      hint: t('errorReason.chromeUnsupported.hint'),
    };
  }
  // Only the Mac's 桌面版 helper app sends it: one from before an update went away unclosed.
  if (error.code === 'disconnected' && raw === 'desktop_helper_left') {
    return {
      title: t('errorReason.desktopHelperLeft.title'),
      hint: t('errorReason.desktopHelperLeft.hint'),
    };
  }
  if (error.code === 'cancelled' && raw === 'terminal_image_ended') {
    return {
      title: t('errorReason.terminalImage.ended.title'),
      hint: t('errorReason.terminalImage.ended.hint'),
    };
  }
  if (error.code === 'vm_start_failed' && isWindows() && Object.hasOwn(HELPER_REASONS, raw)) {
    const helper = HELPER_REASONS[raw as keyof typeof HELPER_REASONS];
    return {
      title: t(`errorReason.windowsHelper.${helper}.title` as const),
      hint: t(`errorReason.windowsHelper.${helper}.hint` as const),
    };
  }
  // Stopped, and the background service may not start it: it starts again with Windows.
  if (error.code === 'vm_start_failed' && isWindows() && raw === RUNTIME_SERVICE_STOPPED) {
    return {
      title: t('errorReason.windowsRuntimeService.title'),
      hint: t('errorReason.windowsRuntimeService.hint'),
    };
  }
  if (error.code !== 'virtualization_unavailable' || !isWindows()) return null;
  if (!Object.hasOwn(VIRTUALIZATION_REASONS, raw)) return null;
  const reason = VIRTUALIZATION_REASONS[raw as keyof typeof VIRTUALIZATION_REASONS];
  return {
    title: t(`errorReason.virtualizationUnavailable.${reason}.title` as const),
    hint: t(`errorReason.virtualizationUnavailable.${reason}.hint` as const),
  };
}

export function describeError(error: ApiError, language: Language): ErrorText {
  const special = reasonText(error, language);
  if (special) return special;
  const text = catalogEntry(error.code, language);
  if (!text) return { title: error.message, hint: '' };
  const params = displayParams(error.params, language);
  if (params.component !== BASE_IMAGE) {
    return {
      title: fillPlaceholders(text.title, params),
      hint: fillPlaceholders(text.hint, params),
    };
  }
  const named = { ...params, component: BASE_IMAGE_NAMES[language] };
  return {
    title: fillPlaceholders(hugComponent(text.title), named),
    hint: fillPlaceholders(hugComponent(text.hint), named),
  };
}

/**
 * Same rule as `base_image` in cm-proto: the daemon names the base image "Linux" in
 * `{component}` for every language and for apps from before it was the sandbox base image.
 */
const BASE_IMAGE = 'Linux';
const BASE_IMAGE_NAMES: Record<Language, string> = {
  en: 'the sandbox base image',
  'zh-TW': '沙箱基底映像',
  'zh-CN': '沙箱基础镜像',
  ja: 'サンドボックスのベースイメージ',
};

/** Drops the space a template keeps between `{component}` and CJK text for Latin names. */
function hugComponent(template: string): string {
  return template
    .replace(/(?<=[^\p{ASCII}]) \{component\}/u, '{component}')
    .replace(/\{component\} (?=[^\p{ASCII}])/u, '{component}');
}
