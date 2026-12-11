import { screen, waitFor } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { forgetDraft, readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { enableVoice, type FakeVoice, fakeVoice, resetVoice } from '@/features/voice/voiceTestKit';
import type { CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock } from '../crewTestKit';
import { TaskComposer } from './TaskComposer';
import { taskDraftKey } from './useTaskSend';

const TASK = 'th0009';
const KEY = taskDraftKey(TASK);
let voice: FakeVoice;
let dispose: (() => void) | null = null;

function Box({ task }: { task: CrewTask }) {
  const field = useRef<HTMLTextAreaElement>(null);
  return (
    <TaskComposer
      task={task}
      answering={false}
      fieldRef={field}
      onAnswer={() => {}}
      onStop={() => {}}
      isStopping={false}
    />
  );
}

async function mount(isEnabled: boolean) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  // The showcase's tasks, the one with a command to approve among them.
  crew.showOps();
  if (isEnabled) await enableVoice(connection);
  const view = renderWithProviders(<Box task={crew.task(TASK)} />, { connection });
  await screen.findByRole('textbox');
  return view;
}

describe('a task’s message box with voice input', () => {
  beforeEach(() => {
    forgetDraft(KEY);
    voice = fakeVoice();
  });

  afterEach(() => {
    resetVoice();
    forgetDraft(KEY);
    dispose?.();
    dispose = null;
  });

  it('has no microphone while voice input is off', async () => {
    await mount(false);
    await screen.findByRole('button', { name: '新增相片' });
    expect(screen.queryByRole('button', { name: '語音輸入' })).toBeNull();
  });

  it('puts the microphone between the text and Send, and starts a session into this box', async () => {
    setDraftText(KEY, 'x');
    const { user } = await mount(true);
    const mic = await screen.findByRole('button', { name: '語音輸入' });
    const send = screen.getByRole('button', { name: '傳送' });
    const field = screen.getByRole('textbox');
    expect(field.compareDocumentPosition(mic) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(mic.compareDocumentPosition(send) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await user.click(mic);
    expect(voice.bridge.toggle).toHaveBeenCalledWith(KEY);
  });

  it('fills the draft at the caret without sending it', async () => {
    setDraftText(KEY, 'please');
    await mount(true);
    await screen.findByRole('button', { name: '語音輸入' });
    const field = screen.getByRole<HTMLTextAreaElement>('textbox');
    field.setSelectionRange(6, 6);
    voice.state({ session: 's', phase: 'recording', target: 'composer', tab: KEY });
    voice.insert({ session: 's', text: 'check the redirect', tab: KEY });
    await waitFor(() => expect(readDraft(KEY).text).toBe('please check the redirect'));
    await waitFor(() => expect(field.selectionStart).toBe(field.value.length));
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });
});
