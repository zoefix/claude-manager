import { Lock } from 'lucide-react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { useChatStore } from './chatStore';
import { ChatTooltip } from './kit/ChatTooltip';
import { ICON_XS } from './kit/icons';
import { effortName, isEffort, modelLabel, NO_ROWS } from './modelCatalog';
import styles from './PromptFooter.module.css';

/**
 * In place of the model and mode pickers, for a conversation a plugin opened: it keeps the model,
 * effort and permission mode it started with, whoever takes it up (`plugin_chats.rs`). They show
 * as they are, and say why they cannot be changed.
 */
export function FixedControls({
  tabId,
  isModelFolded = false,
  isModeFolded = false,
}: {
  tabId: string;
  /** The effort does not show, and the name may be cut short: the tooltip says both. */
  isModelFolded?: boolean;
  /** Only the mode's mark shows: the tooltip says the word. */
  isModeFolded?: boolean;
}) {
  const { t } = useTranslation();
  const model = useChatStore((state) => state.chats[tabId]?.model ?? null);
  const effort = useChatStore((state) => state.chats[tabId]?.effort ?? null);
  const mode = useChatStore((state) => state.chats[tabId]?.mode ?? 'default');
  const isModeKnown = useChatStore((state) => state.chats[tabId]?.isModeKnown !== false);
  const rows = useChatStore((state) => state.chats[tabId]?.modelChoices ?? NO_ROWS);
  const modelName = modelLabel(model, rows);
  const level = isEffort(effort) ? effortName(effort, t) : null;
  const inUse = [modelName, level].filter(Boolean).join(' ');
  const modeName = t(`chat.mode.${mode}`);
  const why = t('chat.plugin.fixed');
  return (
    <>
      {modelName && (
        <ChatTooltip
          content={isModelFolded ? `${t('chat.model.label')} · ${inUse}` : t('chat.model.label')}
          description={why}
        >
          <Focusable>
            <span
              role="img"
              className={classNames(styles.control, styles.model)}
              data-fixed=""
              aria-label={t('chat.plugin.model', { model: inUse })}
            >
              <span className={styles.modelName}>{modelName}</span>
              {level && <span className={styles.modelEffort}>{level}</span>}
            </span>
          </Focusable>
        </ChatTooltip>
      )}
      {isModeKnown && (
        <ChatTooltip
          content={isModeFolded ? `${t('chat.mode.label')} · ${modeName}` : t('chat.mode.label')}
          description={why}
        >
          <Focusable>
            <span
              role="img"
              className={styles.control}
              data-fixed=""
              aria-label={t('chat.plugin.mode', { mode: modeName })}
            >
              <Lock {...ICON_XS} className={styles.glyph} />
              <span className={styles.modeLabel}>{modeName}</span>
            </span>
          </Focusable>
        </ChatTooltip>
      )}
    </>
  );
}
