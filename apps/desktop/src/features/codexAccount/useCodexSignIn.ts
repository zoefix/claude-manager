import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useCallback, useMemo, useRef, useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  ApiError,
  CodexSignInStep,
  CodexSignInWay,
  CodexStatus,
  InstanceId,
  InstanceView,
} from '@/ipc/types';
import { codexStage, codexStatusOf } from './codexModel';

export interface CodexSignInFlow {
  /** Through the page in the account's own Chrome, or with a code typed into one. */
  way: CodexSignInWay;
  /** Where it stands while it runs; null while none does. */
  step: CodexSignInStep | null;
  /** Why the last one came to nothing, until it is put aside or tried again. */
  error: ApiError | null;
  /**
   * The last one is gone without an end, and nobody called it off here: that was in another
   * window, or the account or the background service stopped.
   */
  isStopped: boolean;
  start: (way: CodexSignInWay) => void;
  /** Opens the page again, in the account's Chrome. */
  openPage: () => void;
  /** Calls it off, or puts a failed one aside. */
  cancel: () => void;
}

const STARTING: CodexSignInStep = { kind: 'starting', isPreparingBrowser: false };

const viewIn = (queryClient: QueryClient, id: InstanceId) =>
  queryClient
    .getQueryData<InstanceView[]>(queryKeys.instances)
    ?.find((view) => view.instance.id === id);

/** An answer goes in where no event came since it was asked for: those are never older. */
function keepAnswer(
  queryClient: QueryClient,
  before: InstanceView | undefined,
  codex: CodexStatus,
): void {
  queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
    list?.map((view) =>
      view.instance.id === before?.instance.id && view.status === before.status
        ? { ...view, status: { ...view.status, codex } }
        : view,
    ),
  );
}

/**
 * Signing an account's Codex in. The background service holds how it goes, so wherever it shows
 * it is the same one, also after the window was closed over it.
 */
export function useCodexSignIn(view: InstanceView): CodexSignInFlow {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const { id } = view.instance;
  // An answer is in the list a moment before `view` is handed down anew: until then the sign-in
  // before it would show again.
  const latest = useInstanceById(id) ?? view;
  const held = codexStatusOf(latest).signingIn;
  /** The way just asked for, until the service answers. */
  const [asked, setAsked] = useState<CodexSignInWay | null>(null);
  const request = useRef<{ isCalledOff: boolean } | null>(null);
  const [lastWay, setLastWay] = useState<CodexSignInWay>('browser');
  /** The request itself was refused. */
  const [refused, setRefused] = useState<ApiError | null>(null);
  /** When the one called off had started: out of sight before the service says so. */
  const [calledOff, setCalledOff] = useState<string | null>(null);

  const signingIn = held && held.startedAt !== calledOff ? held : undefined;
  const failed = signingIn?.step.kind === 'failed' ? signingIn.step.error : null;
  const step = asked ? STARTING : signingIn && !failed ? signingIn.step : null;
  const error = asked ? null : (refused ?? failed);
  const way = asked ?? signingIn?.way ?? lastWay;
  /** When the last one the service spoke of had started. */
  const seen = useRef<string | null>(null);
  if (asked) seen.current = null;
  else if (held) seen.current = held.startedAt;
  const isStopped =
    seen.current !== null &&
    seen.current !== calledOff &&
    !held &&
    codexStage(latest) !== 'signedIn';

  const callOff = useCallback(
    (startedAt: string) => {
      setCalledOff(startedAt);
      client.call('codex.cancelSignIn', { instance: id }).catch((reason: unknown) => {
        setCalledOff(null);
        showError(reason, { instanceId: id });
      });
    },
    [client, id, showError],
  );
  const start = useCallback(
    (next: CodexSignInWay) => {
      const mine = { isCalledOff: false };
      request.current = mine;
      const before = viewIn(queryClient, id);
      setAsked(next);
      setLastWay(next);
      setRefused(null);
      client
        .call('codex.signIn', { instance: id, way: next })
        .then((codex) => {
          keepAnswer(queryClient, before, codex);
          if (mine.isCalledOff && codex.signingIn) callOff(codex.signingIn.startedAt);
        })
        .catch((reason: unknown) => {
          if (!mine.isCalledOff) setRefused(toApiError(reason));
        })
        .finally(() => {
          if (request.current !== mine) return;
          request.current = null;
          setAsked(null);
        });
    },
    [client, queryClient, id, callOff],
  );
  const openPage = useCallback(() => {
    client
      .call('codex.openSignInPage', { instance: id })
      .catch((reason: unknown) => showError(reason, { instanceId: id }));
  }, [client, id, showError]);
  const startedAt = held?.startedAt ?? null;
  const cancel = useCallback(() => {
    setRefused(null);
    if (request.current) {
      request.current.isCalledOff = true;
      setAsked(null);
    } else if (startedAt !== null) callOff(startedAt);
  }, [startedAt, callOff]);

  return useMemo(
    () => ({ way, step, error, isStopped, start, openPage, cancel }),
    [way, step, error, isStopped, start, openPage, cancel],
  );
}
