import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useProxyMutation } from '@/ipc/mutations';
import { checkProxy, type ProxyReport, rememberReport, runCheck } from '@/ipc/proxyChecks';
import { useInstances, useProxies } from '@/ipc/queries';
import type {
  ApiError,
  CredentialsChange,
  DraftProxy,
  FrontChange,
  Provider,
  ProxyId,
  ProxyLinkPreview,
  ProxyProtocol,
  ProxyServer,
} from '@/ipc/types';
import { credentialsProblem, isValidPort, normalizeHost, proxyNameProblem } from '@/lib/validation';
import { isSavedOverUdp } from './proxyFront';
import { isLinkProxy, nameFromHost, suggestedName } from './proxyLink';
import { possibleFronts } from './proxyRoute';
import { saidInTest, usualProviders } from './testedFor';
import { useProxyPaste } from './useProxyPaste';

export interface ProxyDraftErrors {
  name?: string;
  host?: string;
  port?: string;
  credentials?: string;
  /** The background service refused the link when saving or testing. */
  link?: ApiError;
  /** It refused the proxy to go through first. */
  front?: ApiError;
  general?: ApiError;
}

export interface ProxyLinkDraft {
  /** The link or Xray JSON as pasted, secrets included: only ever sent to the background service. */
  text: string;
  preview: ProxyLinkPreview;
}

/** The server a link describes, in place of the SOCKS5 fields. */
export interface ProxyLinkSummary {
  protocol: ProxyProtocol;
  host: string;
  port: number;
  detail: string | null;
  hasCredentials: boolean;
  /** Read from a link pasted now, not the saved one. */
  isNew: boolean;
  unencrypted: boolean;
}

const DEFAULT_PORT = 1080;

export interface ProxyDraftOptions {
  /** Offers to go through another saved proxy; off, only one that already does shows the choice. */
  offersFront?: boolean;
  /** The agents of the account a new one is meant for: it is tested for them alone. */
  providers?: readonly Provider[];
  onSaved?: (proxy: ProxyServer) => void;
}

/**
 * Form state for adding or editing a proxy, shared by the editor sheet and the first-run
 * flow. A proxy is either the SOCKS5 fields or a link kept by the background service (any other
 * protocol, or SOCKS5 behind a front node). Credentials and links are only sent when they change.
 */
export function useProxyDraft(
  existing?: ProxyServer,
  { offersFront = true, providers, onSaved }: ProxyDraftOptions = {},
) {
  const { t } = useTranslation();
  const { data: proxies } = useProxies();
  const { data: instances } = useInstances();
  const [name, setName] = useState(existing?.name ?? '');
  const [host, setHost] = useState(existing?.host ?? '');
  const [port, setPort] = useState<number>(existing?.port ?? DEFAULT_PORT);
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [clearCredentials, setClearCredentials] = useState(false);
  const [link, setLink] = useState<ProxyLinkDraft | null>(null);
  // Undefined until the person picks one, or a direct connection (null).
  const [chosenFront, setChosenFront] = useState<ProxyId | null>();
  const [submitted, setSubmitted] = useState(false);
  const [serverError, setServerError] = useState<ApiError | null>(null);
  const [testResult, setTestResult] = useState<ProxyReport | null>(null);
  // A name the person typed, or the saved one, is never replaced by a suggestion.
  const nameIsOwn = useRef(existing !== undefined);

  const editing = existing !== undefined;
  const savedAsLink = editing && isLinkProxy(existing);
  const usesLink = link !== null || savedAsLink;
  const keepsStoredCredentials =
    editing && !usesLink && existing.hasCredentials && !clearCredentials && !username && !password;
  // Stored credentials stay with the background service, so they can only be tried on the
  // saved address.
  const addressChanged =
    editing && (normalizeHost(host) !== existing.host || port !== existing.port);
  const needsCredentialsToTest = keepsStoredCredentials && addressChanged;

  const isOverUdp = link
    ? link.preview.overUdp
    : existing !== undefined && isSavedOverUdp(existing);
  const savedFront = existing?.frontId ?? null;
  // A choice made before a link that can't have one was pasted is never sent along.
  const frontId = isOverUdp ? null : chosenFront === undefined ? savedFront : chosenFront;
  let frontChange: FrontChange = 'keep';
  if (frontId !== savedFront) frontChange = frontId === null ? 'clear' : { set: frontId };
  const frontOptions = useMemo(() => {
    const all = proxies ?? [];
    if (!offersFront && savedFront === null) return [];
    const possible = new Set(possibleFronts(existing?.id ?? null, all).map((proxy) => proxy.id));
    return all.filter((proxy) => possible.has(proxy.id) || proxy.id === savedFront);
  }, [proxies, existing, savedFront, offersFront]);
  const showsFront = frontOptions.length > 0;

  const touch = () => {
    setServerError(null);
    setTestResult(null);
  };
  const suggestName = (next: string) => {
    if (!nameIsOwn.current && next) setName(next);
  };

  const paste = useProxyPaste({
    readsEverythingAsLink: savedAsLink,
    onFields: (parsed) => {
      setLink(null);
      setHost(parsed.host);
      setPort(parsed.port);
      if (parsed.username && parsed.password) {
        setUsername(parsed.username);
        setPassword(parsed.password);
        setClearCredentials(false);
      }
      suggestName(nameFromHost(parsed.host));
      touch();
    },
    onLink: (text, preview) => {
      setLink({ text, preview });
      suggestName(suggestedName(preview));
      touch();
    },
  });

  const errors = useMemo<ProxyDraftErrors>(() => {
    const result: ProxyDraftErrors = {};
    const trimmed = name.trim();
    if (submitted && proxyNameProblem(trimmed)) result.name = t('proxies.editor.errors.name');
    else if (
      trimmed &&
      proxies?.some(
        (proxy) => proxy.id !== existing?.id && proxy.name.toLowerCase() === trimmed.toLowerCase(),
      )
    ) {
      result.name = t('proxies.editor.errors.nameTaken', { name: trimmed });
    }
    if (!usesLink) {
      if (submitted && !normalizeHost(host)) result.host = t('proxies.editor.errors.host');
      if (!isValidPort(port)) result.port = t('proxies.editor.errors.port');
      if ((username || password) && credentialsProblem(username, password)) {
        if (submitted || (username && password))
          result.credentials = t('proxies.editor.errors.credentials');
      }
    }
    if (serverError) {
      switch (serverError.code) {
        case 'invalid_name':
          result.name ??= t('proxies.editor.errors.name');
          break;
        case 'name_taken':
          result.name ??= t('proxies.editor.errors.nameTaken', { name: trimmed });
          break;
        case 'invalid_host':
          result.host ??= t('proxies.editor.errors.host');
          break;
        case 'invalid_port':
          result.port ??= t('proxies.editor.errors.port');
          break;
        case 'proxy_link_invalid':
          result.link = serverError;
          break;
        case 'proxy_front_invalid':
          if (showsFront) result.front = serverError;
          else result.general = serverError;
          break;
        default:
          result.general = serverError;
      }
    }
    return result;
  }, [
    name,
    host,
    port,
    username,
    password,
    usesLink,
    submitted,
    serverError,
    showsFront,
    proxies,
    existing,
    t,
  ]);

  const credentials = username || password ? { username, password } : null;
  const credentialsChange: CredentialsChange = clearCredentials
    ? 'clear'
    : credentials
      ? { set: credentials }
      : 'keep';
  // Nothing but the name and the front differ, so what is stored is tested, secrets included.
  const keepsDefinition =
    !link && (savedAsLink || (editing && !addressChanged && credentialsChange === 'keep'));

  const client = useDaemon();
  const queries = useQueryClient();
  const testedFor = existing ? usualProviders(existing.id, instances ?? []) : providers;
  const saidOf = (saved: ProxyId | null) =>
    testedFor && saidInTest(testedFor, saved, instances ?? []);
  const onSuccess = (proxy: ProxyServer) => onSaved?.(proxy);
  const onError = (error: unknown) => setServerError(toApiError(error));
  const create = useProxyMutation('proxy.create', {
    onSuccess: (proxy) => {
      // The test ran on exactly these settings: editing any field clears its result.
      if (testResult) rememberReport(queries, proxy.id, testResult, saidOf(null));
      onSuccess(proxy);
    },
    onError,
  });
  const update = useProxyMutation('proxy.update', { onSuccess, onError });
  const check = useMutation<ProxyReport | null, Error, void>({
    mutationFn: () => {
      if (existing && keepsDefinition && frontChange === 'keep') {
        return checkProxy(client, queries, existing.id);
      }
      const nothingTyped = { host: '', port: 0, credentials: null, link: null };
      let definition: DraftProxy = { host: host.trim(), port, credentials };
      if (link) definition = { ...nothingTyped, link: link.text };
      else if (existing && keepsDefinition) definition = { ...nothingTyped, saved: existing.id };
      const said = saidOf(definition.saved ?? null);
      return runCheck(() =>
        client.call('proxy.testDraft', {
          ...definition,
          front: frontId,
          ...(said && { providers: [...said] }),
        }),
      );
    },
    onSuccess: (report) => setTestResult(report),
    onError,
  });

  // A link still being read, or one that couldn't be, comes before anything else.
  const pasteIsPending = paste.isReading || paste.state === 'failed';

  const isValid = () =>
    !proxyNameProblem(name.trim()) &&
    !errors.name &&
    (usesLink ||
      (normalizeHost(host) !== null &&
        isValidPort(port) &&
        !(credentials && credentialsProblem(username, password))));

  let summary: ProxyLinkSummary | null = null;
  if (link) {
    const { protocol, host: server, port: serverPort, detail, hasCredentials } = link.preview;
    summary = {
      protocol,
      host: server,
      port: serverPort,
      detail,
      hasCredentials,
      isNew: true,
      unencrypted: link.preview.insecure,
    };
  } else if (existing && savedAsLink) {
    summary = {
      protocol: existing.protocol,
      host: existing.host,
      port: existing.port,
      detail: existing.detail,
      hasCredentials: false,
      isNew: false,
      unencrypted: false,
    };
  }

  return {
    editing,
    existing,
    values: { name, host, port, username, password },
    keepsStoredCredentials,
    clearCredentials,
    errors,
    testResult,
    /** A changed address with stored credentials: they must be entered again to test it. */
    needsCredentialsToTest,
    isTesting: check.isPending,
    isSaving: create.isPending || update.isPending,
    paste,
    /** Editing a proxy saved from a link: the paste field replaces that link. */
    savedAsLink,
    /** The proxy is a link (new, or saved), not the SOCKS5 fields. */
    usesLink,
    /** A link pasted now, to save in place of the fields or the saved link. */
    link,
    summary,
    /** The saved proxy that connections to this one go through first; null connects directly. */
    frontId,
    /** The saved proxies to choose it from; none hides the choice. */
    frontOptions,
    /** This computer reaches the proxy over UDP, which another proxy may not carry. */
    isOverUdp,
    /** Whether the sheet holds anything worth asking before it closes. */
    hasInput: Boolean(host || name || link || frontId),
    setName: (value: string) => {
      nameIsOwn.current = value.trim() !== '';
      setName(value);
      touch();
    },
    setHost: (value: string) => {
      setHost(value);
      touch();
    },
    setPort: (value: number) => {
      setPort(value);
      touch();
    },
    setUsername: (value: string) => {
      setUsername(value);
      setClearCredentials(false);
      touch();
    },
    setPassword: (value: string) => {
      setPassword(value);
      setClearCredentials(false);
      touch();
    },
    removeCredentials: () => {
      setUsername('');
      setPassword('');
      setClearCredentials(true);
      touch();
    },
    /** Back to the SOCKS5 fields, or to the saved link. */
    removeLink: () => {
      setLink(null);
      paste.clear();
      touch();
    },
    setFront: (value: ProxyId | null) => {
      setChosenFront(value);
      touch();
    },
    /** A proxy on the way changed, so what the last test found no longer holds. */
    forgetTest: touch,
    test: () => {
      setSubmitted(true);
      setTestResult(null);
      setServerError(null);
      if (pasteIsPending) return;
      if (!usesLink && (!normalizeHost(host) || !isValidPort(port) || needsCredentialsToTest)) {
        return;
      }
      check.mutate();
    },
    save: () => {
      setSubmitted(true);
      if (pasteIsPending || !isValid()) return;
      const trimmed = name.trim();
      if (existing) {
        update.mutate({
          id: existing.id,
          patch: link
            ? { name: trimmed, link: link.text }
            : usesLink
              ? { name: trimmed }
              : { name: trimmed, host: host.trim(), port },
          credentials: usesLink ? 'keep' : credentialsChange,
          front: frontChange,
        });
      } else {
        const definition = link
          ? { host: '', port: 0, credentials: null, link: link.text }
          : { host: host.trim(), port, credentials };
        create.mutate({ name: trimmed, ...definition, front: frontId });
      }
    },
  };
}

export type ProxyDraft = ReturnType<typeof useProxyDraft>;
