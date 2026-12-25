import { useEffect, useRef } from 'react';
import { useFolded } from '@/lib/useFolded';
import { BuildPlacePicker } from './BuildPlacePicker';
import type { Draft } from './branch/branchActions';
import { useChatStore } from './chatStore';
import { AgentPicker } from './engine/AgentPicker';
import { EnginePicker } from './engine/EnginePicker';
import { FixedControls } from './FixedControls';
import { FolderChip } from './folder/FolderChip';
import { isShown } from './kit/isShown';
import { ModelPicker } from './ModelPicker';
import { ModePicker } from './ModePicker';
import styles from './PromptFooter.module.css';
import { useTabPlugin } from './pluginChat';
import { UsageMeter } from './UsageMeter';
import { WorktreeControl } from './worktree/WorktreeControl';

export type FooterPanel =
  | 'agent'
  | 'build'
  | 'engine'
  | 'folder'
  /** The one of usage, with each MCP server listed. */
  | 'mcp'
  | 'mode'
  | 'model'
  | 'usage'
  | 'worktree'
  | null;

/**
 * What steps back to its mark where the row is short of room, first to last. All of them are
 * words that a tooltip has too; the model's name is only then cut short.
 */
const FOLDS = ['next', 'build', 'worktree', 'mode', 'agent', 'folder', 'effort', 'model'] as const;

const SHORTCUTS: Readonly<Record<string, FooterPanel>> = { KeyM: 'mode', KeyI: 'model' };

/**
 * Under the message box, outside it: the folder, the worktree and where builds run on the left;
 * whom the conversation is with, model and effort, the permission mode and usage on the right. One
 * of their panels is open at a time. A conversation a plugin opened keeps its model, effort and
 * mode: they only show.
 */
export function PromptFooter({
  tabId,
  panel,
  onPanelChange,
  readDraft,
}: {
  tabId: string;
  panel: FooterPanel;
  onPanelChange: (panel: FooterPanel) => void;
  readDraft: () => Draft | null;
}) {
  const footer = useRef<HTMLDivElement>(null);
  const folded = useFolded(footer, FOLDS);
  const isFolded = (part: (typeof FOLDS)[number]) => folded.split(' ').includes(part);
  const isPluginChat = useTabPlugin(tabId) !== null;

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || !event.shiftKey || event.altKey) return;
      const target = SHORTCUTS[event.code];
      if (!target || !isShown(footer.current)) return;
      event.preventDefault();
      // A mode not known yet shows no menu, and none may open by itself once it is.
      const isModeKnown = useChatStore.getState().chats[tabId]?.isModeKnown !== false;
      if (target !== 'mode' || isModeKnown) onPanelChange(target);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onPanelChange, tabId]);

  const panelProps = (name: Exclude<FooterPanel, null>) => ({
    isOpen: panel === name,
    onOpenChange: (isOpen: boolean) => onPanelChange(isOpen ? name : null),
  });
  return (
    <div ref={footer} className={styles.footer} data-folded={folded || undefined}>
      <div className={styles.left}>
        <FolderChip tabId={tabId} readDraft={readDraft} {...panelProps('folder')} />
        <WorktreeControl tabId={tabId} {...panelProps('worktree')} />
        <BuildPlacePicker tabId={tabId} {...panelProps('build')} isFolded={isFolded('build')} />
      </div>
      <div className={styles.right}>
        <AgentPicker tabId={tabId} {...panelProps('agent')} />
        <EnginePicker tabId={tabId} {...panelProps('engine')} />
        {isPluginChat ? (
          <FixedControls
            tabId={tabId}
            isModelFolded={isFolded('effort')}
            isModeFolded={isFolded('mode')}
          />
        ) : (
          <>
            <ModelPicker tabId={tabId} {...panelProps('model')} isFolded={isFolded('effort')} />
            <ModePicker tabId={tabId} {...panelProps('mode')} isFolded={isFolded('mode')} />
          </>
        )}
        <UsageMeter
          tabId={tabId}
          {...panelProps('usage')}
          isOpen={panel === 'usage' || panel === 'mcp'}
          opensMcp={panel === 'mcp'}
        />
      </div>
    </div>
  );
}
