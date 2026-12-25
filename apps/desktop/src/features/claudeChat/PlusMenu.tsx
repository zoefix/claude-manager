import { Plus } from 'lucide-react';
import { Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { afterOverlayCloses } from './kit/afterOverlayCloses';
import { ChatIconButton } from './kit/ChatButton';
import { ChatMenuItem, ChatPopover, menuClass } from './kit/ChatMenu';
import { ICON } from './kit/icons';

/**
 * The ＋ at the start of the message box: a file or photo to attach, a file to mention, or a slash
 * command. A box that takes no attachments or commands (協作's, for a goal still to start) leaves
 * those out.
 */
export function PlusMenu({
  isDisabled,
  onImages,
  onMention,
  onSlash,
  onDone,
  mentionLabel,
  imagesLabel,
}: {
  isDisabled: boolean;
  /** Opens the file picker, which takes the focus itself. */
  onImages?: () => void;
  /** What that item says, where the picker takes more than photos. */
  imagesLabel?: string;
  onMention: () => void;
  onSlash?: (() => void) | undefined;
  /** After a choice that leaves something to type: the caret goes back to the box. */
  onDone: () => void;
  /** What `@` names here, where it is more than files. */
  mentionLabel?: string;
}) {
  const { t } = useTranslation();
  return (
    <MenuTrigger>
      <ChatIconButton
        label={t('chat.plusMenu')}
        icon={<Plus {...ICON} />}
        isDisabled={isDisabled}
      />
      <ChatPopover placement="top start" offset={11} width={214}>
        <Menu
          aria-label={t('chat.plusMenu')}
          className={menuClass}
          onAction={(key) => {
            if (key === 'images') {
              onImages?.();
              return;
            }
            if (key === 'mention') onMention();
            else onSlash?.();
            afterOverlayCloses(onDone);
          }}
        >
          {onImages && <ChatMenuItem id="images" label={imagesLabel ?? t('chat.image.add')} />}
          <ChatMenuItem id="mention" label={mentionLabel ?? t('chat.mention.add')} />
          {onSlash && <ChatMenuItem id="slash" label={t('chat.slashCommands')} />}
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}
