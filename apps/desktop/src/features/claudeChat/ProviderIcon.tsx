import { CodeXml, type LucideIcon, type LucideProps, Sparkle } from 'lucide-react';
import type { Provider } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './ProviderIcon.module.css';

/** The app's own marks, never the companies' logos. */
const ICONS: Record<Provider, LucideIcon> = { claude: Sparkle, codex: CodeXml };

interface ProviderIconProps extends LucideProps {
  provider: Provider;
  /** In the agent's own color, where conversations with several of them stand together. */
  isTinted?: boolean;
}

/** Stands beside words that name whose agent it is, and says nothing by itself. */
export function ProviderIcon({
  provider,
  isTinted = false,
  className,
  ...props
}: ProviderIconProps) {
  const Icon = ICONS[provider];
  return (
    <Icon
      aria-hidden="true"
      className={classNames(isTinted && styles[provider], className)}
      {...props}
    />
  );
}
