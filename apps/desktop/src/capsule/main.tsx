import '@/ui/tokens.css';
import '@/ui/motion.css';
import './capsule.css';
import '@/i18n/types';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import { i18n, isLanguage, languageFromLocale, languageTag } from '@/i18n';
import { UNSEEN } from '@/lib/pageVisibility';
import { detectHost } from '@/lib/platform';
import { Capsule } from './Capsule';

// Voice input's floating capsule (docs/voice-input.md, 〈膠囊視窗〉). The shell names the app's
// language and appearance in the address: capsule.html?lang=zh-TW&theme=dark.

const root = document.getElementById('capsule');
if (!root) throw new Error('capsule.html is missing #capsule');

const params = new URLSearchParams(window.location.search);
const asked = params.get('lang') ?? '';
const language = isLanguage(asked) ? asked : languageFromLocale(navigator.language || 'en');
void i18n.changeLanguage(language);
const page = document.documentElement;
page.lang = languageTag(language);
const theme = params.get('theme');
if (theme === 'light' || theme === 'dark') page.dataset.theme = theme;

// The window never takes the focus, so only hiding it stops the endless motion.
const markHidden = () => page.toggleAttribute(UNSEEN, document.visibilityState === 'hidden');
markHidden();
document.addEventListener('visibilitychange', markHidden);

createRoot(root).render(
  <StrictMode>
    <I18nextProvider i18n={i18n}>
      <Capsule />
    </I18nextProvider>
  </StrictMode>,
);

if (import.meta.env.DEV && detectHost() === 'browser') {
  void import('./demo').then(({ startDemo }) => startDemo(params));
}
