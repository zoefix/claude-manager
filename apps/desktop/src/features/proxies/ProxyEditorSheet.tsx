import { TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isActive } from '@/features/accounts/accountStatus';
import { useInstances, useProxies, useProxy } from '@/ipc/queries';
import type { Provider, ProxyId, ProxyServer } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './ProxyEditorSheet.module.css';
import { ProxyFormFields } from './ProxyFormFields';
import { accountsThrough } from './proxyRoute';
import { useProxyDraft } from './useProxyDraft';

interface EditorOptions extends ModalProps {
  /** Off for the sheet opened on top of another proxy's, which offers this choice itself. */
  offersFront?: boolean;
  /** Whose way out it is meant to be, where it is opened for one account. */
  providers?: readonly Provider[];
  /** Nothing is stored for it on this computer: opens at what has to be entered again. */
  isNotStored?: boolean;
  /** Hands back the proxy as saved, before the sheet closes. */
  onSaved?: (proxy: ProxyServer) => void;
}

export interface ProxyEditorSheetProps extends EditorOptions {
  proxyId?: ProxyId;
}

/** Adds a proxy, or edits one; the proxy is only saved when the person says so. */
export function ProxyEditorSheet({ proxyId, ...props }: ProxyEditorSheetProps) {
  const existing = useProxy(proxyId);
  if (proxyId && !existing) return null;
  return <Editor key={existing?.id ?? 'new'} existing={existing} {...props} />;
}

function Editor({
  existing,
  offersFront = true,
  providers,
  isNotStored,
  onSaved,
  ...props
}: EditorOptions & { existing: ProxyServer | undefined }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  // The sheet on top of this one: a new proxy to go through, or the one on the way that fails.
  const [onTop, setOnTop] = useState<{ proxyId?: ProxyId } | null>(null);
  // Saved settings reach running accounts at once, cutting what they have open: those that use
  // this proxy, and those whose proxy goes through it.
  const running = existing
    ? accountsThrough(existing.id, proxies ?? [], instances ?? [])
        .filter((view) => isActive(view.status.state))
        .map((view) => view.instance.name)
    : [];
  const draft = useProxyDraft(existing, {
    offersFront,
    providers,
    onSaved: (proxy) => {
      onSaved?.(proxy);
      props.onOpenChange(false);
      showToast({
        title: existing
          ? t('proxies.editor.saved', { name: proxy.name })
          : t('proxies.editor.created', { name: proxy.name }),
        tone: 'success',
      });
    },
  });
  return (
    <Sheet
      {...props}
      title={
        existing
          ? t('proxies.editor.editTitle', { name: existing.name })
          : t('proxies.editor.createTitle')
      }
      isDismissable={!draft.hasInput}
      footer={(close) => (
        <>
          {running.length > 0 && (
            <p className={styles.warning}>
              <TriangleAlert aria-hidden="true" />
              <span>{t('proxies.editor.liveWarning', { accounts: format.list(running) })}</span>
            </p>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={draft.isSaving} onPress={draft.save}>
            {existing ? t('proxies.editor.save') : t('proxies.editor.create')}
          </Button>
        </>
      )}
    >
      {/* The draft checks what is needed itself, so fields a pasted link folds away never block. */}
      <form
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          draft.save();
        }}
      >
        <ProxyFormFields
          draft={draft}
          autoFocus
          isNotStored={isNotStored}
          onAddFront={offersFront ? () => setOnTop({}) : undefined}
          onEditFront={(proxyId) => setOnTop({ proxyId })}
        />
        <button type="submit" hidden />
      </form>
      {onTop && (
        <ProxyEditorSheet
          isOpen
          onOpenChange={() => setOnTop(null)}
          proxyId={onTop.proxyId}
          offersFront={false}
          providers={providers}
          onSaved={(proxy) => {
            if (onTop.proxyId) draft.forgetTest();
            else draft.setFront(proxy.id);
          }}
        />
      )}
    </Sheet>
  );
}
