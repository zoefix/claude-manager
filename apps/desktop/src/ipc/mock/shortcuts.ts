import { commandsOf } from '@/features/accounts/accountCommands';
import type { ShortcutStatus } from '../types';
import type { MockRuntime } from './runtime';

const ZSHRC = '/Users/me/.zshrc';

/** The status `shortcuts.*` reports, built from the mock's commands and accounts. */
export function shortcutStatus(runtime: MockRuntime): ShortcutStatus {
  const shortcuts = runtime.state.shortcuts;
  const names = [
    { name: shortcuts.managerName as string, instance: null as string | null },
    ...runtime.sortedInstances().flatMap((entry) =>
      commandsOf(entry).map(({ command }) => ({
        name: command,
        instance: entry.instance.id as string | null,
      })),
    ),
  ];
  return {
    installed: shortcuts.installed,
    dir: shortcuts.dir,
    managerName: shortcuts.managerName,
    shell: '/bin/zsh',
    dirOnPath: shortcuts.dirOnPath,
    shellProblem: null,
    rcFile: shortcuts.rcFile,
    commands: names.map(({ name, instance }) => ({
      name,
      instance,
      link: shortcuts.installed ? 'installed' : 'missing',
      resolution:
        shortcuts.shadowed[name] ??
        (shortcuts.installed && shortcuts.dirOnPath ? { kind: 'ours' } : { kind: 'notFound' }),
    })),
  };
}

export function shortcutHandlers(runtime: MockRuntime) {
  const { state } = runtime;
  const recordPreference = () => {
    const { shortcuts } = state;
    state.preferences = {
      ...state.preferences,
      shortcuts: shortcuts.installed
        ? {
            dir: shortcuts.dir,
            nameForCm: shortcuts.managerName,
            rcFile: shortcuts.rcFile,
            rcFileCreated: false,
            program: '/Applications/Claude Manager.app/Contents/MacOS/cm',
          }
        : null,
    };
    runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
  };

  return {
    // Asking the login shell takes a moment.
    'shortcuts.status': async () => {
      await runtime.sleep(350);
      return shortcutStatus(runtime);
    },
    'shortcuts.install': async ({
      dir,
      addToPath,
    }: {
      dir?: string | null;
      addToPath: boolean;
    }) => {
      await runtime.sleep(700);
      const { shortcuts } = state;
      if (dir) shortcuts.dir = dir;
      shortcuts.installed = true;
      if (addToPath && !shortcuts.dirOnPath) {
        shortcuts.dirOnPath = true;
        shortcuts.rcFile = ZSHRC;
      }
      recordPreference();
      return shortcutStatus(runtime);
    },
    'shortcuts.uninstall': async () => {
      await runtime.sleep(500);
      const { shortcuts } = state;
      shortcuts.installed = false;
      if (shortcuts.rcFile) {
        shortcuts.rcFile = null;
        shortcuts.dirOnPath = false;
      }
      recordPreference();
      return shortcutStatus(runtime);
    },
  };
}
