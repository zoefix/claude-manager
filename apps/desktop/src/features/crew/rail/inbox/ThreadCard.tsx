// A thread of the board passed to the person (`thread`): who opened it on what goal, its first
// words, and the person's ways on: reply, decide it, or give it to 駕駛員.
import { useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewThread } from '@/ipc/crewBoardQueries';
import { Spinner } from '@/ui/Spinner';
import { questionOf } from '../../board/boardModel';
import { KindMark } from '../../board/KindMark';
import { MemberAvatar } from '../../people/MemberAvatar';
import { TalkButton } from '../../ui/TalkButton';
import talk from '../../ui/TalkButton.module.css';
import { useCrewNav } from '../../useCrewNav';
import { CardHead, CardText } from './CardParts';
import type { CardProps } from './cardSetting';
import styles from './InboxCard.module.css';
import { ReplyBox } from './ReplyBox';
import { useAnswers } from './useAnswers';
import { openReply, useReplies } from './useReplies';

export function ThreadCard({ item, task, setting }: CardProps) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const card = `thread:${item.id ?? item.key}`;
  const answers = useAnswers(setting.project.id, card);
  const isWriting = useReplies((state) => state.open[card] === true);
  const [writes, setWrites] = useState<'reply' | 'decide'>('reply');
  const back = useRef<HTMLButtonElement>(null);
  const thread = item.id;
  const goal = item.goal;
  const member = setting.context.memberOf(task?.member);
  // An answer goes only where the thread holds a question someone else asked; the daemon takes
  // no other. Elsewhere the person decides, gives it to 駕駛員, or asks in the thread.
  const { data: shown } = useCrewThread(thread ?? '', thread !== undefined);
  const canAnswer = shown !== undefined && questionOf(shown) !== undefined;
  const busy = answers.running;
  const open = () => {
    if (thread) go({ thread, tab: 'chat' });
  };
  const write = (mode: 'reply' | 'decide') => {
    setWrites(mode);
    openReply(card);
  };
  return (
    <>
      <CardHead
        face={
          member ? (
            <MemberAvatar project={setting.project.id} member={member} size={18} />
          ) : (
            <KindMark kind="plain" size="small" />
          )
        }
        who={task?.memberName ?? t('crew.board.tab')}
        about={setting.goalOf(goal)?.title ?? item.title}
        at={item.at}
        onOpen={open}
      />
      {item.text && <CardText text={item.text} />}
      <div className={styles.actions}>
        {canAnswer && !(isWriting && writes === 'reply') && (
          <Button
            ref={back}
            className={talk.button}
            data-variant="card"
            data-size="small"
            isDisabled={busy !== null}
            onPress={() => write('reply')}
          >
            {t('crew.board.actions.reply')}
          </Button>
        )}
        {shown !== undefined && !canAnswer && (
          <Button
            ref={back}
            className={talk.button}
            data-variant="card"
            data-size="small"
            onPress={open}
          >
            {t('crew.board.inbox.look')}
          </Button>
        )}
        <TalkButton
          size="small"
          variant="primary"
          isDisabled={busy !== null}
          onPress={() => write('decide')}
        >
          {t('crew.board.actions.decide')}
        </TalkButton>
        <Button
          className={styles.quiet}
          data-end=""
          isPending={busy === 'lead'}
          isDisabled={busy !== null && busy !== 'lead'}
          onPress={() => thread && void answers.passThread(thread)}
        >
          {busy === 'lead' && <Spinner size="small" />}
          {t('crew.board.actions.passUp')}
        </Button>
      </div>
      {isWriting && thread && goal && (
        <ReplyBox
          card={card}
          label={t(writes === 'decide' ? 'crew.board.actions.decide' : 'crew.board.actions.reply')}
          placeholder={t(
            writes === 'decide'
              ? 'crew.board.compose.decidePlaceholder'
              : 'crew.board.compose.replyPlaceholder',
          )}
          isSending={busy === 'text' || busy === 'decide'}
          onSend={(text) =>
            void (writes === 'decide'
              ? answers.decideThread(thread, text)
              : answers.replyThread(goal, thread, text))
          }
          onClose={() => requestAnimationFrame(() => back.current?.focus())}
        />
      )}
    </>
  );
}
