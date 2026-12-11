// The limits cm-model checks voice settings against (`preferences/voice/*.rs`) and cm-proto
// checks keys against (`voice.rs`), checked here first so no patch the daemon would refuse is
// ever sent. Each check answers the problem to show, or null. Lengths are counted as Rust does:
// `len()` is UTF-8 bytes, `chars().count()` code points.

export const MAX_MODEL = 128;
export const MAX_URL = 2048;
export const MAX_STYLES = 30;
export const MAX_STYLE_NAME = 40;
export const MAX_STYLE_PROMPT = 8000;
export const MAX_GLOSSARY_TERMS = 200;
export const MAX_GLOSSARY_TERM = 64;
export const MAX_KEY_BYTES = 4096;
export const MAX_POLISH_BYTES = 64 * 1024;
export const MAX_TOKENS = { min: 1, max: 65_536 } as const;
export const TIMEOUT_SECS = { min: 5, max: 300 } as const;
export const TEMPERATURE = { min: 0, max: 2 } as const;

export type FieldProblem =
  /** Nothing typed where something is needed. */
  | 'required'
  | 'tooLong'
  /** Spaces or control characters where none may be. */
  | 'spaces'
  /** Characters outside what the field takes. */
  | 'characters'
  /** Not an address the service could be reached at. */
  | 'address'
  /** A plain `http`/`ws` address to another computer. */
  | 'insecure';

const LOCAL_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]']);
/** Rust's `char::is_control`: C0, DEL and C1. */
const CONTROL = /\p{Cc}/u;
const WHITESPACE_OR_CONTROL = /[\s\p{Cc}]/u;
const ASCII_GRAPHIC = /^[\x21-\x7e]*$/;

/** Characters as Rust counts them: by code point, so an emoji is one. */
export function characterCount(text: string): number {
  return [...text].length;
}

export function byteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

export function modelProblem(text: string): 'tooLong' | 'spaces' | null {
  if (byteLength(text) > MAX_MODEL) return 'tooLong';
  return WHITESPACE_OR_CONTROL.test(text) ? 'spaces' : null;
}

/**
 * As `is_service_url`: `secure://host[:port][/path]`, or `insecure://` to this computer; no
 * user name, query or fragment, ASCII only. Empty means the service's own address.
 */
export function serviceUrlProblem(
  text: string,
  secure: 'https' | 'wss',
  insecure: 'http' | 'ws',
): 'address' | 'insecure' | null {
  if (text === '') return null;
  if (byteLength(text) > MAX_URL || !ASCII_GRAPHIC.test(text)) return 'address';
  const separator = text.indexOf('://');
  if (separator < 0) return 'address';
  const scheme = text.slice(0, separator);
  const rest = text.slice(separator + 3);
  if (/[?#]/.test(rest)) return 'address';
  const authority = rest.split('/')[0] ?? '';
  if (authority === '' || authority.includes('@')) return 'address';
  const colon = authority.lastIndexOf(':');
  const hasPort = colon >= 0 && !authority.slice(colon).includes(']');
  const host = hasPort ? authority.slice(0, colon) : authority;
  const port = hasPort ? authority.slice(colon + 1) : null;
  if (port !== null && !/^\d{1,5}$/.test(port)) return 'address';
  if (host === '' || !/^[A-Za-z0-9.\-[\]:]+$/.test(host)) return 'address';
  if (scheme === secure) return null;
  if (scheme === insecure) return LOCAL_HOSTS.has(host.toLowerCase()) ? null : 'insecure';
  return 'address';
}

/** A key as `voice.setKey` takes it: 1–4096 bytes once trimmed, no spaces inside. */
export function keyProblem(text: string): 'required' | 'tooLong' | 'spaces' | null {
  const key = text.trim();
  if (key === '') return 'required';
  if (byteLength(key) > MAX_KEY_BYTES) return 'tooLong';
  return WHITESPACE_OR_CONTROL.test(key) ? 'spaces' : null;
}

/** A built-in style may go back to its own name by leaving it empty; a person's needs one. */
export function styleNameProblem(
  name: string,
  isBuiltin: boolean,
): 'required' | 'tooLong' | 'characters' | null {
  if (!isBuiltin && name.trim() === '') return 'required';
  if (characterCount(name.trim()) > MAX_STYLE_NAME) return 'tooLong';
  return CONTROL.test(name) ? 'characters' : null;
}

export function stylePromptProblem(prompt: string): 'tooLong' | 'characters' | null {
  if (characterCount(prompt) > MAX_STYLE_PROMPT) return 'tooLong';
  const withoutBreaks = prompt.replace(/[\n\t]/g, '');
  return CONTROL.test(withoutBreaks) ? 'characters' : null;
}

export type GlossaryProblem =
  | { kind: 'tooMany'; count: number }
  | { kind: 'tooLong'; line: number }
  | { kind: 'characters'; line: number };

/**
 * The terms of the glossary as typed, one a line: trimmed, without blank lines or repeats, as
 * the daemon tidies them; or the first problem, by its line.
 */
export function parseGlossary(text: string): { terms: string[]; problem: GlossaryProblem | null } {
  const terms: string[] = [];
  const lines = text.split(/\r?\n/);
  for (const [index, line] of lines.entries()) {
    const term = line.trim();
    if (term === '') continue;
    if (characterCount(term) > MAX_GLOSSARY_TERM) {
      return { terms, problem: { kind: 'tooLong', line: index + 1 } };
    }
    if (CONTROL.test(term)) return { terms, problem: { kind: 'characters', line: index + 1 } };
    if (!terms.includes(term)) terms.push(term);
  }
  if (terms.length > MAX_GLOSSARY_TERMS) {
    return { terms, problem: { kind: 'tooMany', count: terms.length } };
  }
  return { terms, problem: null };
}

/** A style id of a person's own: what cm-model takes, unlike any built-in one. */
export function newStyleId(): string {
  return `style-${crypto.randomUUID().slice(0, 8)}`;
}
