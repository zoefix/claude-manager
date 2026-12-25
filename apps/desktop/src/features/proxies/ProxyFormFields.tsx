import { CircleCheck, ClipboardPaste, RefreshCw } from 'lucide-react';
import { type ReactNode, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useProxies } from '@/ipc/queries';
import type { ApiError, ProxyId } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { Collapse } from '@/lib/motion/Collapse';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { SecureField } from '@/ui/SecureField';
import { Spinner } from '@/ui/Spinner';
import { TextField } from '@/ui/TextField';
import styles from './ProxyFormFields.module.css';
import { ProxyFrontField } from './ProxyFrontField';
import { ProxyLinkSummary } from './ProxyLinkSummary';
import { proxyAddress } from './proxyLink';
import { proxyToFix } from './proxyToFix';
import type { ProxyDraft } from './useProxyDraft';

export interface ProxyFormFieldsProps {
  draft: ProxyDraft;
  size?: 'regular' | 'large';
  autoFocus?: boolean;
  /** Nothing is stored for the saved proxy on this computer: its link or login is asked again. */
  isNotStored?: boolean;
  /** Offers to add the proxy to go through first. */
  onAddFront?: () => void;
  /** Opens a proxy on the way, when that is what a test found not to work. */
  onEditFront?: (proxyId: ProxyId) => void;
}

function LinkError({ error, id }: { error: ApiError; id?: string }) {
  const text = describeError(error, currentLanguage());
  return (
    <div id={id} className={styles.linkError}>
      <InlineError
        title={text.title}
        hint={text.hint}
        details={{ code: error.code, message: error.message }}
      />
    </div>
  );
}

/** Paste a URL or share link, or fill the fields; test before saving. */
export function ProxyFormFields({
  draft,
  size = 'regular',
  autoFocus,
  isNotStored = false,
  onAddFront,
  onEditFront,
}: ProxyFormFieldsProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: proxies } = useProxies();
  const pasteRef = useRef<HTMLInputElement>(null);
  // The browser's paste arrives as a change right after the paste event.
  const isPasting = useRef(false);
  const linkErrorId = useId();
  const { values, errors, testResult, paste, summary } = draft;
  const language = currentLanguage();

  // A link in the paste field defines the proxy, even before it is read or when it can't be.
  // While it is being read the typed fields stay, so the sheet changes size once, not twice.
  const isLinkFailed = paste.state === 'failed';
  const healthy = testResult?.state === 'healthy';
  const front = proxies?.find((proxy) => proxy.id === draft.frontId);
  const failure = testResult?.error;
  // Front nodes pasted with this proxy have no name, and are fixed in its own link.
  const brokenFront =
    failure?.code === 'proxy_front_unreachable' && failure.params?.front
      ? proxyToFix(failure, proxies)
      : undefined;
  const windows = isWindows();
  let storedPlaceholder: string | undefined = t('proxies.editor.optional');
  let storedHint = t(
    windows ? 'proxies.editor.windows.passwordKeepHint' : 'proxies.editor.passwordKeepHint',
  );
  if (isNotStored) {
    storedPlaceholder = undefined;
    storedHint = t('proxies.editor.passwordNotStored');
  } else if (draft.keepsStoredCredentials) {
    storedPlaceholder = t(
      windows ? 'proxies.editor.windows.passwordStored' : 'proxies.editor.passwordStored',
    );
  }
  // A new proxy starts at its link and a saved one at its name. One that is not stored starts at
  // what is missing: its link, or its user name, which was kept with the password.
  const startsAtLink = isNotStored ? draft.savedAsLink : !draft.editing;

  let status: ReactNode;
  let announcement = '';
  if (paste.state === 'reading') {
    status = (
      <span className={styles.reading}>
        <Spinner size="small" />
        {t('proxies.editor.linkReading')}
      </span>
    );
  } else if (paste.state === 'filled' || paste.state === 'linked') {
    const message = t(
      paste.state === 'filled' ? 'proxies.editor.pasteFilled' : 'proxies.editor.linkRead',
    );
    status = (
      <span className={styles.filled}>
        <CircleCheck aria-hidden="true" />
        {message}
      </span>
    );
    announcement =
      paste.state === 'linked' && summary
        ? t('proxies.editor.linkReadAnnouncement', {
            protocol: t(`proxies.protocols.${summary.protocol}`),
            address: proxyAddress(summary.host, summary.port),
          })
        : message;
  } else if (paste.state === 'unreadable') {
    announcement = t('proxies.editor.pasteInvalid');
  } else if (paste.error) {
    announcement = describeError(paste.error, language).title;
  }

  return (
    <div className={styles.fields}>
      {errors.general && <ErrorNotice error={errors.general} />}
      <div className={styles.paste}>
        <TextField
          label={t(draft.savedAsLink ? 'proxies.editor.replaceLink' : 'proxies.editor.paste')}
          placeholder={t(
            draft.savedAsLink
              ? 'proxies.editor.replacePlaceholder'
              : 'proxies.editor.pastePlaceholder',
          )}
          value={paste.text}
          isMono
          size={size}
          autoFocus={autoFocus && startsAtLink}
          leading={<ClipboardPaste />}
          inputRef={pasteRef}
          autoComplete="off"
          spellCheck="false"
          onPaste={(event) => {
            if (paste.pasteLines(event.clipboardData.getData('text/plain'))) {
              event.preventDefault();
            } else isPasting.current = true;
          }}
          onChange={(text) => {
            paste.change(text, isPasting.current);
            isPasting.current = false;
          }}
          onBlur={paste.blur}
          errorMessage={paste.state === 'unreadable' ? t('proxies.editor.pasteInvalid') : undefined}
          aria-describedby={paste.error ? linkErrorId : undefined}
          description={status}
        />
        {paste.error && <LinkError error={paste.error} id={linkErrorId} />}
        <span className="visually-hidden" role="status">
          {announcement}
        </span>
      </div>
      <TextField
        label={t('proxies.editor.name')}
        placeholder={t('proxies.editor.namePlaceholder')}
        value={values.name}
        onChange={draft.setName}
        errorMessage={errors.name}
        size={size}
        autoFocus={autoFocus && draft.editing && !isNotStored}
        isRequired
      />
      <Collapse isOpen={Boolean(summary)} gap="16px">
        {summary && (
          <ProxyLinkSummary
            summary={summary}
            editing={draft.editing}
            isNotStored={isNotStored}
            size={size}
            onRemove={
              summary.isNew
                ? () => {
                    draft.removeLink();
                    pasteRef.current?.focus();
                  }
                : undefined
            }
          />
        )}
      </Collapse>
      <Collapse isOpen={!summary && !isLinkFailed} gap="16px" className={styles.manual}>
        <div className={styles.address}>
          <TextField
            label={t('proxies.editor.host')}
            placeholder={t('proxies.editor.hostPlaceholder')}
            value={values.host}
            onChange={draft.setHost}
            errorMessage={errors.host}
            isMono
            size={size}
            autoComplete="off"
            spellCheck="false"
            isRequired
          />
          <TextField
            label={t('proxies.editor.port')}
            value={Number.isFinite(values.port) && values.port > 0 ? String(values.port) : ''}
            onChange={(text) => draft.setPort(Number(text.replace(/\D/g, '').slice(0, 5)) || 0)}
            inputMode="numeric"
            errorMessage={errors.port}
            isMono
            size={size}
            isRequired
          />
        </div>
        <div className={styles.credentials}>
          <TextField
            label={t('proxies.editor.username')}
            placeholder={storedPlaceholder}
            value={values.username}
            onChange={draft.setUsername}
            autoFocus={autoFocus && isNotStored && !startsAtLink}
            autoComplete="off"
            spellCheck="false"
            size={size}
          />
          <SecureField
            label={t('proxies.editor.password')}
            placeholder={storedPlaceholder}
            value={values.password}
            onChange={draft.setPassword}
            size={size}
          />
        </div>
        {errors.credentials && <p className={styles.error}>{errors.credentials}</p>}
        {draft.editing && (draft.keepsStoredCredentials || draft.clearCredentials) && (
          <div className={styles.stored}>
            <span>
              {draft.clearCredentials ? t('proxies.editor.credentialsCleared') : storedHint}
            </span>
            {!draft.clearCredentials && (
              <Button size="small" variant="plain" onPress={draft.removeCredentials}>
                {t('proxies.editor.clearCredentials')}
              </Button>
            )}
          </div>
        )}
      </Collapse>
      {errors.link && <LinkError error={errors.link} />}
      {draft.frontOptions.length > 0 && <ProxyFrontField draft={draft} onAddProxy={onAddFront} />}
      <div className={styles.test}>
        <Button
          icon={<RefreshCw />}
          isPending={draft.isTesting}
          isDisabled={draft.needsCredentialsToTest}
          onPress={draft.test}
        >
          {t('proxies.editor.test')}
        </Button>
        {draft.needsCredentialsToTest && (
          <span className={styles.hint}>{t('proxies.editor.testNeedsCredentials')}</span>
        )}
        {healthy && testResult.exitIp && (
          <span className={styles.result} role="status">
            <CircleCheck aria-hidden="true" />
            {testResult.country
              ? t('proxyHealth.connected', {
                  ip: testResult.exitIp,
                  country: format.country(testResult.country),
                  latency: format.latency(testResult.latencyMs ?? 0),
                })
              : t('proxyHealth.connectedNoCountry', {
                  ip: testResult.exitIp,
                  latency: format.latency(testResult.latencyMs ?? 0),
                })}
            {front && ` · ${joinedCjk(t('proxies.editor.through', { name: front.name }))}`}
          </span>
        )}
      </div>
      <Collapse isOpen={Boolean(testResult && !healthy && testResult.error)} gap="16px">
        {testResult?.error && (
          <InlineError
            title={describeError(testResult.error, language).title}
            hint={describeError(testResult.error, language).hint}
            details={{ code: testResult.error.code, message: testResult.error.message }}
            actions={
              brokenFront &&
              onEditFront && (
                <Button size="small" onPress={() => onEditFront(brokenFront.id)}>
                  {t('proxies.editor.frontEdit', { name: brokenFront.name })}
                </Button>
              )
            }
          />
        )}
      </Collapse>
    </div>
  );
}
