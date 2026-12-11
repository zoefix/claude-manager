import { describe, expect, it } from 'vitest';
import motionCss from './motion.css?raw';

const sheets = import.meta.glob<string>('../**/*.css', {
  query: '?raw',
  import: 'default',
  eager: true,
});

const PLAY = 'var(--endless-play)';
/** Root marks under which a rule may stop an endless animation: inactive covers unseen too. */
const STOPPING_ROOTS = [':root[data-unseen] ', ':root[data-inactive] '];

/** Every innermost rule of a stylesheet: its selector and declarations, comments left out. */
function rules(css: string) {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '');
  return [...text.matchAll(/([^{}]*)\{([^{}]*)\}/g)].map(([, selector = '', body = '']) => ({
    selector: selector.trim(),
    declarations: body
      .split(';')
      .map((declaration) => declaration.trim())
      .filter(Boolean),
  }));
}

/** Endless animations that would keep drawing while the window is hidden or behind others. */
function restless(css: string): string[] {
  const all = rules(css);
  const goneWhenUnseen = new Set(
    all
      .filter(({ declarations }) => declarations.includes('animation: none'))
      .flatMap(({ selector }) =>
        STOPPING_ROOTS.filter((root) => selector.startsWith(root)).map((root) =>
          selector.slice(root.length),
        ),
      ),
  );
  const found: string[] = [];
  for (const { selector, declarations } of all) {
    const follows =
      declarations.includes(`animation-play-state: ${PLAY}`) || goneWhenUnseen.has(selector);
    for (const declaration of declarations) {
      if (!/\binfinite\b/.test(declaration)) continue;
      const isToken = declaration.startsWith('--');
      if (isToken ? !declaration.includes(PLAY) : !follows)
        found.push(`${selector} { ${declaration} }`);
    }
  }
  return found;
}

describe('endless motion', () => {
  it('waits everywhere while the window is unseen', () => {
    const found = Object.entries(sheets).flatMap(([path, css]) =>
      restless(css).map((rule) => `${path}: ${rule}`),
    );
    expect(found).toEqual([]);
  });

  it('reads every stylesheet', () => {
    const paths = Object.keys(sheets);
    expect(paths.length).toBeGreaterThan(200);
    expect(paths).toContain('../features/auth/CodeField.module.css');
    expect(paths).toContain('./Spinner.module.css');
  });

  it('pauses through the root mark', () => {
    expect(motionCss).toMatch(/:root\[data-unseen\] \{\s*--endless-play: paused;/);
  });

  it('is found by the check, so the check can fail', () => {
    expect(restless('.spin { animation: spin 1s linear infinite; }')).toHaveLength(1);
    expect(restless(':root { --motion-x: x 1s infinite; }')).toHaveLength(1);
  });
});
