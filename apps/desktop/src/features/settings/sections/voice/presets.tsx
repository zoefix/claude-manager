import { BookMarked } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { VoiceLlmProtocol } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSection } from '@/ui/Menu';

export interface LlmPreset {
  id: 'ark' | 'openai' | 'deepseek' | 'openrouter' | 'anthropic';
  protocol: VoiceLlmProtocol;
  url: string;
  /** A model name the service knows, for the model field's placeholder; null where it varies. */
  model: string | null;
}

/** Services people often use, by the address that reaches each. */
export const LLM_PRESETS: readonly LlmPreset[] = [
  {
    id: 'ark',
    protocol: 'openai',
    url: 'https://ark.cn-beijing.volces.com/api/v3',
    model: null,
  },
  { id: 'openai', protocol: 'openai', url: 'https://api.openai.com/v1', model: 'gpt-4.1-mini' },
  {
    id: 'deepseek',
    protocol: 'openai',
    url: 'https://api.deepseek.com/v1',
    model: 'deepseek-chat',
  },
  {
    id: 'openrouter',
    protocol: 'openai',
    url: 'https://openrouter.ai/api/v1',
    model: 'openai/gpt-4.1-mini',
  },
  {
    id: 'anthropic',
    protocol: 'anthropic',
    url: 'https://api.anthropic.com',
    model: 'claude-haiku-4-5',
  },
];

/** Where an empty address goes: cm-model's `VOICE_OPENAI_BASE_URL` and `VOICE_ANTHROPIC_BASE_URL`. */
export function protocolDefault(protocol: VoiceLlmProtocol): LlmPreset {
  const id = protocol === 'anthropic' ? 'anthropic' : 'openai';
  return LLM_PRESETS.find((preset) => preset.id === id) as LlmPreset;
}

function bare(url: string): string {
  return url.trim().replace(/\/+$/, '').toLowerCase();
}

export function presetFor(url: string): LlmPreset | undefined {
  if (url.trim() === '') return undefined;
  return LLM_PRESETS.find((preset) => bare(preset.url) === bare(url));
}

export interface PresetMenuProps {
  current: string;
  onChoose: (preset: LlmPreset) => void;
}

/** A small menu at the end of the address field that fills in a known service. */
export function PresetMenu({ current, onChoose }: PresetMenuProps) {
  const { t } = useTranslation();
  const chosen = presetFor(current);
  return (
    <MenuTrigger>
      <IconButton size="small" label={t('settings.voice.llm.presets')} icon={<BookMarked />} />
      <Menu
        placement="bottom end"
        onAction={(key) => {
          const preset = LLM_PRESETS.find((item) => item.id === key);
          if (preset) onChoose(preset);
        }}
      >
        <MenuSection
          title={t('settings.voice.llm.presets')}
          selectionMode="single"
          selectedKeys={chosen ? [chosen.id] : []}
        >
          {LLM_PRESETS.map((preset) => (
            <MenuItem key={preset.id} id={preset.id} detail={preset.url}>
              {t(`settings.voice.llm.presetNames.${preset.id}`)}
            </MenuItem>
          ))}
        </MenuSection>
      </Menu>
    </MenuTrigger>
  );
}
