// The same rules cm-model enforces, so forms can explain a problem before the daemon
// rejects it. The daemon stays the authority.

export type NameProblem =
  | 'empty'
  | 'too_long'
  | 'control_character'
  | 'only_digits'
  | 'looks_like_command'
  | 'looks_like_id';

const MAX_NAME_CHARS = 40;
const MAX_CREDENTIAL_BYTES = 255;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
// Control characters, the way Rust's char::is_control sees them.
const CONTROL = /\p{Cc}/u;

function displayNameProblem(name: string): NameProblem | null {
  if (name.length === 0) return 'empty';
  if ([...name].length > MAX_NAME_CHARS) return 'too_long';
  if (CONTROL.test(name)) return 'control_character';
  return null;
}

export function instanceNameProblem(input: string): NameProblem | null {
  const name = input.trim();
  const problem = displayNameProblem(name);
  if (problem) return problem;
  if (/^[0-9]+$/.test(name)) return 'only_digits';
  if (/^(claude|codex)[0-9]+$/i.test(name)) return 'looks_like_command';
  if (UUID.test(name)) return 'looks_like_id';
  return null;
}

export function proxyNameProblem(input: string): NameProblem | null {
  const name = input.trim();
  const problem = displayNameProblem(name);
  if (problem) return problem;
  if (UUID.test(name)) return 'looks_like_id';
  return null;
}

const IPV4 = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;

function isIpv6(text: string): boolean {
  if (!text.includes(':') || text.includes('%')) return false;
  try {
    new URL(`http://[${text}]/`);
    return true;
  } catch {
    return false;
  }
}

/** Converts a host name to its ASCII (punycode) form, or null when it is not valid. */
export function normalizeHost(input: string): string | null {
  const text = input.trim();
  if (text.length === 0) return null;
  const bracketed = /^\[(.+)\]$/.exec(text);
  if (bracketed?.[1]) return isIpv6(bracketed[1]) ? bracketed[1].toLowerCase() : null;
  if (IPV4.test(text)) return text;
  if (isIpv6(text)) return text.toLowerCase();
  const name = text.endsWith('.') ? text.slice(0, -1) : text;
  if (/[\s/:@?#[\]\\]/.test(name)) return null;
  let ascii: string;
  try {
    ascii = new URL(`http://${name}/`).hostname;
  } catch {
    return null;
  }
  if (ascii.length === 0 || ascii.length > 253) return null;
  const labels = ascii.split('.');
  const validLabel = (label: string) =>
    label.length >= 1 &&
    label.length <= 63 &&
    /^[a-z0-9-]+$/.test(label) &&
    !label.startsWith('-') &&
    !label.endsWith('-');
  if (!labels.every(validLabel)) return null;
  // A numeric last label would make "1.2.3" read as a shorthand IPv4 address.
  if (/^[0-9]+$/.test(labels.at(-1) ?? '')) return null;
  return ascii;
}

export function isValidPort(value: number): boolean {
  return Number.isInteger(value) && value >= 1 && value <= 65535;
}

export type CredentialsProblem = 'usernameLength' | 'passwordLength';

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

export function credentialsProblem(username: string, password: string): CredentialsProblem | null {
  const fits = (text: string) => {
    const length = utf8Length(text);
    return length >= 1 && length <= MAX_CREDENTIAL_BYTES;
  };
  if (!fits(username)) return 'usernameLength';
  if (!fits(password)) return 'passwordLength';
  return null;
}

export const RESOURCE_LIMITS = {
  cpus: { min: 1, max: 64 },
  memoryMib: { min: 2048, max: 262_144 },
  diskGib: { min: 16, max: 8192 },
} as const;

/** An account's limit of Claude's own work at once; mirrors `cm_model::MAX_TASK_LIMIT`. */
export const TASK_LIMIT = { min: 1, max: 1024 } as const;

export function isValidLocale(input: string): boolean {
  const match = /^([^.]+)\.(.+)$/.exec(input.trim());
  if (!match) return false;
  const [, name = '', codeset = ''] = match;
  if (!/^utf-?8$/i.test(codeset)) return false;
  return name === 'C' || /^[a-z]{2,3}(_([A-Z]{2}|[0-9]{3}))?$/.test(name);
}

export function isValidTimezone(input: string): boolean {
  const name = input.trim();
  if (name.length === 0 || name.length > 64) return false;
  try {
    new Intl.DateTimeFormat('en-US', { timeZone: name });
    return true;
  } catch {
    return false;
  }
}
