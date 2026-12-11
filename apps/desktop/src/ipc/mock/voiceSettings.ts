// Voice input's settings as the background service keeps them (`Preferences.voice` in
// cm-model): the defaults, the built-in styles, and the tidying `prefs.update` does before it
// checks a client's settings. A built-in style's `prompt` stays "" until the person edits it;
// meanwhile the text shipped in the app's language is used.
import { isWindows } from '@/lib/platform';
import type { Language, VoiceBuiltinStyle, VoicePreferences, VoiceStyle } from '../types';
import { SHIPPED_STYLE_TEXTS } from './voiceStyleTexts';

const BUILTIN_IDS = ['prompt', 'light', 'raw'] as const;
const LANGUAGES: readonly Language[] = ['en', 'zh-TW', 'zh-CN', 'ja'];

function shipped(id: string, language: Language): string | undefined {
  if (id === 'raw') return '';
  if (id === 'prompt' || id === 'light') return SHIPPED_STYLE_TEXTS[id][language];
  return undefined;
}

export function builtinStyles(): VoiceStyle[] {
  return BUILTIN_IDS.map((id) => ({ id, name: '', prompt: '', isBuiltin: true }));
}

/** `VoiceStatus.builtinStyles`: the shipped texts in `language`. */
export function shippedStyles(language: Language): VoiceBuiltinStyle[] {
  return BUILTIN_IDS.map((id) => ({ id, prompt: shipped(id, language) ?? '' }));
}

export function defaultVoice(): VoicePreferences {
  return {
    enabled: false,
    hotkey: {
      kind: 'single',
      key: isWindows() ? 'RightControl' : 'RightOption',
      modifiers: [],
    },
    mode: 'auto',
    asr: {
      resourceId: 'volc.seedasr.sauc.duration',
      endpoint: 'wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async',
    },
    llm: {
      protocol: 'openai',
      baseUrl: '',
      model: '',
      temperature: 0.3,
      maxTokens: 4096,
      timeoutSecs: 30,
    },
    styles: builtinStyles(),
    activeStyle: 'prompt',
    glossary: [],
    outputLanguage: 'app',
    proxy: 'direct',
    restoreClipboard: true,
    sounds: true,
    showCapsule: true,
    muteWhileRecording: true,
  };
}

/**
 * As `VoicePreferences::normalized`: missing built-in styles back in front; a built-in prompt
 * that is blank or a shipped text in any language back to "" (it follows the app's language
 * again); glossary terms trimmed without blanks or repeats; a vanished active style replaced
 * by 「程式提示詞」.
 */
export function normalizeVoice(voice: VoicePreferences): VoicePreferences {
  const missing = builtinStyles().filter(
    (builtin) => !voice.styles.some((style) => style.id === builtin.id),
  );
  const styles = [...missing, ...voice.styles].map((style): VoiceStyle => {
    const isBuiltin = shipped(style.id, 'en') !== undefined;
    const text = style.prompt.trim();
    const isShipped =
      text === '' || LANGUAGES.some((language) => shipped(style.id, language) === text);
    const prompt = style.id === 'raw' || (isBuiltin && isShipped) ? '' : style.prompt;
    return { ...style, name: style.name.trim(), prompt, isBuiltin };
  });
  const glossary = [...new Set(voice.glossary.map((term) => term.trim()))].filter(Boolean);
  const activeStyle = styles.some((style) => style.id === voice.activeStyle)
    ? voice.activeStyle
    : 'prompt';
  return { ...voice, styles, glossary, activeStyle };
}
