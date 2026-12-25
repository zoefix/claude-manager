// What the viewer tests share: the words options read as, and the desktop frame of an open, idle
// conversation.
import type { ChatDesktop } from '@/gen/proto';
import type { ProjectionWords } from '../toCard';
import { chatRef } from './daemonLog';

export const CLI = '2.1.330';

/** What choosing an option reads as, in words both ways share. */
export const WORDS: ProjectionWords = {
  optionLabel: (option) => `${option.kind} ${option.scope}: ${option.subjects.join(', ')}`,
  secretAnswer: () => 'answered',
};

export const DESKTOP: ChatDesktop = {
  chat: chatRef(),
  org: { usesPluginDir: true, pluginVersion: '0.1.3', tier: 'user', hasSkippedPrompt: false },
  plan: [],
  commands: [],
  modes: {
    isSwitchingFast: false,
    outputStyles: [],
    isStyleListComplete: false,
    isStyleLocked: false,
    isSwitchingStyle: false,
  },
  ultracode: { isOn: false, isSwitching: false, unanswered: 0 },
  streamChars: 0,
  tasks: [],
};
