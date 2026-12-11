// Voice input as the background service answers it, pretending to recognize and polish:
// `voice.start` sends a few `voice.partial` events, `voice.finish` answers a canned transcript
// and, with a language model set up, a polished text after `voice.polishing` events. Keys
// are kept only as "stored or not"; tests are refused until they are.
import type { Methods } from '../methods';
import type {
  Language,
  VoiceModel,
  VoicePart,
  VoicePreferences,
  VoiceResult,
  VoiceStatus,
  VoiceStyle,
} from '../types';
import type { MockRuntime } from './runtime';
import { shippedStyles } from './voiceSettings';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** `MAX_VOICE_CHUNK_BYTES` and `MAX_VOICE_POLISH_BYTES` in cm-proto. */
const MAX_CHUNK_BYTES = 64 * 1024;
const MAX_POLISH_BYTES = 64 * 1024;
const MAX_KEY_BYTES = 4096;
/** How the mock recognizer grows its transcript while audio comes in. */
const PARTIALS = [
  '嗯 帮我把',
  '嗯 帮我把 useVoice 这个 hook',
  '嗯 帮我把 useVoice 这个 hook 改成异步的',
];
const PARTIAL_EVERY_MS = 450;
const RECOGNIZE_MS = 350;
const POLISH_STEP_MS = 120;
const TRANSCRIPT = '嗯 帮我把 useVoice 这个 hook 改成异步的 然后加一个单元测试 不要改动现有的接口';
const POLISHED: Readonly<Record<string, string>> = {
  prompt:
    '把 `useVoice` hook 改成非同步。\n\n- 改用 async／await 寫法\n- 加上單元測試\n\n限制：不要改動現有的介面。',
  light: '幫我把 useVoice 這個 hook 改成非同步的，然後加一個單元測試，不要改動現有的介面。',
};
const SAMPLE = '嗯 帮我看一下 这个 bug';
const SAMPLE_POLISHED = '幫我看一下這個 bug。';
/** What `voice.models` lists, as the services would (already tidied by the background service). */
const OPENAI_MODELS: VoiceModel[] = [
  { id: 'gpt-5', ownedBy: 'system', created: 1_754_425_777 },
  { id: 'gpt-4.1', ownedBy: 'system', created: 1_744_316_542 },
  { id: 'deepseek-chat', ownedBy: 'deepseek' },
  { id: 'deepseek-reasoner', ownedBy: 'deepseek' },
  { id: 'doubao-seed-1-6-250615', ownedBy: 'volcengine' },
  { id: 'doubao-seed-1-6-flash-250615', ownedBy: 'volcengine' },
];
const ANTHROPIC_MODELS: VoiceModel[] = [
  { id: 'claude-opus-5-5', name: 'Claude Opus 5.5', created: 1_790_812_800 },
  { id: 'claude-sonnet-5-5', name: 'Claude Sonnet 5.5', created: 1_789_430_400 },
  { id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5', created: 1_785_542_400 },
];
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** The catalog's `voice_not_configured` title, as `voice.test` words it in the app's language. */
const NOT_CONFIGURED: Readonly<Record<Language, string>> = {
  en: "Voice input isn't set up yet",
  'zh-TW': '語音輸入還沒設定好',
  'zh-CN': '语音输入还没设置好',
  ja: '音声入力の設定がまだ済んでいません',
};

interface Session {
  id: string;
  nextSeq: number;
  bytes: number;
  partial: number;
  stopPartials: () => void;
  isFinishing: boolean;
  isCancelled: boolean;
}

export class MockVoice {
  private readonly keys: Record<VoicePart, boolean> = { asr: false, llm: false };
  private session: Session | null = null;

  constructor(private readonly runtime: MockRuntime) {}

  /** Removing all data deletes the keys, as `system.reset` does. */
  forget(): void {
    this.keys.asr = false;
    this.keys.llm = false;
    this.end();
  }

  handlers() {
    const start: Handler<'voice.start'> = ({ session }) => {
      if (!UUID.test(session)) this.runtime.fail('invalid_request', 'the session is not a UUID');
      if (this.session) this.runtime.fail('busy', 'another recording is under way');
      this.checkAsr();
      const entry: Session = {
        id: session,
        nextSeq: 0,
        bytes: 0,
        partial: 0,
        stopPartials: () => {},
        isFinishing: false,
        isCancelled: false,
      };
      this.session = entry;
      this.schedulePartial(entry);
      return null;
    };
    const audio: Handler<'voice.audio'> = ({ session, seq, pcm }) => {
      const entry = this.find(session);
      if (entry.isFinishing) this.runtime.fail('invalid_request', 'the recording has ended');
      if (seq !== entry.nextSeq) {
        this.runtime.fail('invalid_request', `expected chunk ${entry.nextSeq}`, {
          expected: String(entry.nextSeq),
        });
      }
      const bytes = Math.floor((pcm.length * 3) / 4);
      if (bytes > MAX_CHUNK_BYTES) this.runtime.fail('invalid_request', 'the chunk is too large');
      entry.nextSeq += 1;
      entry.bytes += bytes;
      return null;
    };
    const finish: Handler<'voice.finish'> = async ({ session, style }) => {
      const entry = this.find(session);
      const chosen = this.style(style);
      entry.isFinishing = true;
      entry.stopPartials();
      try {
        await this.runtime.sleep(RECOGNIZE_MS);
        this.checkCancelled(entry);
        this.runtime.emit({
          event: 'voice.partial',
          data: { session, text: TRANSCRIPT, isFinal: true },
        });
        const result = await this.polish(TRANSCRIPT, chosen, entry);
        return { ...result, asrMs: RECOGNIZE_MS };
      } finally {
        if (this.session === entry) this.session = null;
      }
    };
    const cancel: Handler<'voice.cancel'> = ({ session }) => {
      if (this.session?.id === session) this.end();
      return null;
    };
    const polish: Handler<'voice.polish'> = ({ text, style }) => {
      if (new TextEncoder().encode(text).length > MAX_POLISH_BYTES) {
        this.runtime.fail('invalid_request', 'the text is too long');
      }
      return this.polish(text, this.style(style), null);
    };
    const test: Handler<'voice.test'> = async ({ part }) => {
      await this.runtime.sleep(300);
      const isReady = part === 'asr' ? this.keys.asr : this.keys.llm && this.voice().llm.model;
      if (!isReady) return { ok: false, message: NOT_CONFIGURED[this.language()], latencyMs: 0 };
      return { ok: true, message: part === 'llm' ? SAMPLE_POLISHED : '', latencyMs: 300 };
    };
    const status: Handler<'voice.status'> = () => this.status();
    const setKey: Handler<'voice.setKey'> = ({ part, key }) => {
      if (key !== null) {
        const trimmed = key.trim();
        const isValid =
          trimmed.length > 0 &&
          new TextEncoder().encode(trimmed).length <= MAX_KEY_BYTES &&
          !/[\s\p{Cc}]/u.test(trimmed);
        if (!isValid) this.runtime.fail('invalid_request', 'the key is empty or malformed');
      }
      this.keys[part] = key !== null;
      return this.status();
    };
    const models: Handler<'voice.models'> = async ({ protocol, baseUrl = '' }) => {
      if (!this.keys.llm) {
        this.runtime.fail('voice_not_configured', 'no language model key', {
          part: 'llm',
          field: 'key',
        });
      }
      await this.runtime.sleep(250);
      // Volcengine Ark lists no models: the settings offer typing the name.
      if (baseUrl.includes('ark.')) {
        this.runtime.fail('voice_models_unsupported', 'the service lists no models', {
          part: 'llm',
        });
      }
      return {
        models: structuredClone(protocol === 'anthropic' ? ANTHROPIC_MODELS : OPENAI_MODELS),
      };
    };
    return {
      'voice.models': models,
      'voice.start': start,
      'voice.audio': audio,
      'voice.finish': finish,
      'voice.cancel': cancel,
      'voice.polish': polish,
      'voice.test': test,
      'voice.status': status,
      'voice.setKey': setKey,
    };
  }

  private voice(): VoicePreferences {
    return this.runtime.state.preferences.voice;
  }

  private language(): Language {
    const language = this.runtime.state.preferences.language;
    return language === 'system' ? 'zh-TW' : language;
  }

  private status(): VoiceStatus {
    return {
      hasAsrKey: this.keys.asr,
      hasLlmKey: this.keys.llm,
      builtinStyles: shippedStyles(this.language()),
    };
  }

  private checkAsr(): void {
    if (!this.keys.asr) {
      this.runtime.fail('voice_not_configured', 'no speech recognition key', {
        part: 'asr',
        field: 'key',
      });
    }
  }

  private find(session: string): Session {
    const entry = this.session;
    if (entry?.id !== session) {
      return this.runtime.fail('not_found', `voice session ${session}`, {
        what: 'voice session',
        reference: session,
      });
    }
    return entry;
  }

  private style(id: string | undefined): VoiceStyle {
    const voice = this.voice();
    const wanted = id ?? voice.activeStyle;
    return (
      voice.styles.find((style) => style.id === wanted) ??
      this.runtime.fail('not_found', `style ${wanted}`, { what: 'style', reference: wanted })
    );
  }

  private schedulePartial(entry: Session): void {
    entry.stopPartials = this.runtime.schedule(PARTIAL_EVERY_MS, () => {
      if (this.session !== entry || entry.isFinishing) return;
      const text = PARTIALS[Math.min(entry.partial, PARTIALS.length - 1)] ?? '';
      this.runtime.emit({
        event: 'voice.partial',
        data: { session: entry.id, text, isFinal: false },
      });
      entry.partial += 1;
      if (entry.partial < PARTIALS.length) this.schedulePartial(entry);
    });
  }

  private checkCancelled(entry: Session | null): void {
    if (entry?.isCancelled) this.runtime.fail('cancelled', 'the recording was cancelled');
  }

  private async polish(
    transcript: string,
    style: VoiceStyle,
    entry: Session | null,
  ): Promise<VoiceResult> {
    const unpolished = { transcript, text: transcript, isPolished: false, asrMs: 0, polishMs: 0 };
    if (style.id === 'raw') return unpolished;
    if (!this.keys.llm || !this.voice().llm.model) {
      return { ...unpolished, polishError: 'notConfigured' };
    }
    const polished =
      transcript === TRANSCRIPT
        ? (POLISHED[style.id] ?? POLISHED.light ?? transcript)
        : transcript === SAMPLE
          ? SAMPLE_POLISHED
          : transcript.replace(/^\s*(嗯|呃|那个)\s*/u, '');
    const steps = entry ? 3 : 1;
    for (let step = 1; step <= steps; step += 1) {
      await this.runtime.sleep(POLISH_STEP_MS);
      this.checkCancelled(entry);
      if (entry) {
        const text = polished.slice(0, Math.ceil((polished.length * step) / steps));
        this.runtime.emit({ event: 'voice.polishing', data: { session: entry.id, text } });
      }
    }
    return { ...unpolished, text: polished, isPolished: true, polishMs: POLISH_STEP_MS * steps };
  }

  private end(): void {
    const entry = this.session;
    if (!entry) return;
    entry.isCancelled = true;
    entry.stopPartials();
    this.session = null;
  }
}
