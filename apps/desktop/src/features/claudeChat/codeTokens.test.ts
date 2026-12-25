import { describe, expect, it } from 'vitest';
import { LANGUAGES } from './codeLanguages';
import { type CodeTokenKind, codeTokens, detectLanguage } from './codeTokens';

/** Non-plain pieces as `kind:text`, in order. */
function pieces(code: string, language: string): string[] {
  return codeTokens(code, language)
    .filter((token) => token.kind !== 'plain')
    .map((token) => `${token.kind}:${token.text}`);
}

function kindsOf(code: string, language: string) {
  return Object.fromEntries(
    codeTokens(code, language)
      .filter((token) => token.kind !== 'plain')
      .map((token) => [token.text, token.kind]),
  );
}

const KINDS: readonly CodeTokenKind[] = [
  'plain',
  'keyword',
  'string',
  'number',
  'comment',
  'title',
  'attr',
  'meta',
  'type',
  'inserted',
  'deleted',
  'hunk',
];

const LANGUAGE_NAMES = [
  ...LANGUAGES.keys(),
  ...'sh bash zsh shell fish ksh console shellsession terminal diff patch'.split(' '),
  ...['text', 'log', '', 'unknown-language'],
];

/** One alias per scanner, plus the shells, diffs, plain text and the generic fallback. */
const REPRESENTATIVES = [
  ...new Map([...LANGUAGES].map(([name, spec]) => [spec, name])).values(),
  ...['bash', 'console', 'diff', '', 'unknown-language'],
];

describe('codeTokens', () => {
  it('reads keywords, strings, numbers, calls and comments', () => {
    expect(kindsOf('let a = refresh("x", 42); // note', 'rust')).toEqual({
      let: 'keyword',
      refresh: 'title',
      '"x"': 'string',
      '42': 'number',
      '// note': 'comment',
    });
  });

  it('reads the language from the first word of the fence info string', () => {
    expect(kindsOf('let x', 'Rust title="main.rs"')).toEqual({ let: 'keyword' });
    expect(kindsOf('let x', 'rust,ignore')).toEqual({ let: 'keyword' });
    expect(kindsOf('let x: string', ' TypeScript ')).toEqual({ let: 'keyword', string: 'type' });
  });

  it('keeps keywords inside the language that owns them', () => {
    expect(kindsOf('fi = esac + echo', 'python')).toEqual({});
    expect(kindsOf('local done = not_a', 'rust')).toEqual({});
    expect(kindsOf('let type', 'bash')).toEqual({ let: 'title' });
    expect(kindsOf('x = not y', 'ts')).toEqual({});
  });

  it('leaves flags and members alone when they only look like keywords', () => {
    expect(kindsOf('cargo test --package auth', 'bash')).toEqual({ cargo: 'title' });
    expect(kindsOf('a.type = 1', 'ts')).toEqual({ '1': 'number' });
    expect(kindsOf('token.type(x)', 'ts')).toEqual({ type: 'title' });
  });

  it('reads TypeScript templates, decorators, types and regexes', () => {
    expect(
      pieces(
        // biome-ignore lint/suspicious/noTemplateCurlyInString: TypeScript source shown as text.
        '@Component\nfunction load(users: Map<string, User>) {\n  return `a\n${b}`.replace(/\'/g, "") / 2;\n}',
        'tsx',
      ),
    ).toEqual([
      'meta:@Component',
      'keyword:function',
      'title:load',
      'type:Map',
      'type:string',
      'type:User',
      'keyword:return',
      // biome-ignore lint/suspicious/noTemplateCurlyInString: TypeScript source shown as text.
      'string:`a\n${b}`',
      'title:replace',
      "string:/'/g",
      'string:""',
      'number:2',
    ]);
    expect(pieces('const half = total / 2 / 3;', 'js')).toEqual([
      'keyword:const',
      'number:2',
      'number:3',
    ]);
  });

  it('reads a Rust lifetime as a keyword, not a string', () => {
    expect(pieces("fn f<'a>(x: &'a str) -> &'static Self {", 'rs')).toEqual([
      'keyword:fn',
      'title:f',
      "keyword:'a",
      "keyword:'a",
      'type:str',
      "keyword:'static",
      'type:Self',
    ]);
  });

  it('reads Rust char literals, macros and attributes', () => {
    expect(kindsOf("let c = '\\n'; let e = '\\u{1F600}'; let q = 'x';", 'rust')).toMatchObject({
      "'\\n'": 'string',
      "'\\u{1F600}'": 'string',
      "'x'": 'string',
    });
    expect(
      pieces(
        '#![allow(dead_code)]\n#[derive(Debug)]\nprintln!("{}", v.iter().collect::<Vec<u8>>());',
        'rust',
      ),
    ).toEqual([
      'meta:#![allow(dead_code)]',
      'meta:#[derive(Debug)]',
      'title:println!',
      'string:"{}"',
      'title:iter',
      'title:collect',
      'type:Vec',
      'type:u8',
    ]);
  });

  it('keeps a URL fragment out of a shell comment', () => {
    expect(pieces('curl https://x.dev/#a a#b # note', 'bash')).toEqual([
      'title:curl',
      'comment:# note',
    ]);
    expect(pieces('rm /tmp/* && ls /tmp/*.log', 'sh')).toEqual(['title:rm', 'title:ls']);
  });

  it('colours shell variables, command words and keywords', () => {
    // biome-ignore lint/suspicious/noTemplateCurlyInString: shell source shown as text.
    expect(pieces('echo "$HOME/x" ${PATH} $1 $@ $?', 'bash')).toEqual([
      'title:echo',
      'string:"',
      'attr:$HOME',
      'string:/x"',
      // biome-ignore lint/suspicious/noTemplateCurlyInString: shell source shown as text.
      'attr:${PATH}',
      'attr:$1',
      'attr:$@',
      'attr:$?',
    ]);
    expect(kindsOf('cd src && cargo test | grep ok; ls $(which node) || true', 'zsh')).toEqual({
      cd: 'title',
      cargo: 'title',
      grep: 'title',
      ls: 'title',
      which: 'title',
      true: 'title',
    });
    expect(pieces('for f in *.rs; do echo "$f"; done', 'bash')).toEqual([
      'keyword:for',
      'keyword:in',
      'keyword:do',
      'title:echo',
      'string:"',
      'attr:$f',
      'string:"',
      'keyword:done',
    ]);
    expect(pieces('FOO=1 make; export PATH="$HOME/bin"', 'bash')).toEqual([
      'attr:FOO',
      'title:make',
      'keyword:export',
      'attr:PATH',
      'string:"',
      'attr:$HOME',
      'string:/bin"',
    ]);
  });

  it('reads a heredoc body as one string', () => {
    const code = `git commit -m "$(cat <<'EOF'\nFix: it's # done\nEOF\n)" && ls`;
    expect(pieces(code, 'bash')).toEqual([
      'title:git',
      'string:"',
      'title:cat',
      "string:'EOF'",
      "string:Fix: it's # done\nEOF",
      'string:"',
      'title:ls',
    ]);
  });

  it('marks a leading prompt and leaves console output plain', () => {
    expect(pieces('$ npm test\n! git status', 'bash')).toEqual([
      'meta:$ ',
      'title:npm',
      'meta:! ',
      'title:git',
    ]);
    expect(pieces('$ ls -la\nfile.txt # out\nuser@box:~/x$ echo hi\nhi', 'console')).toEqual([
      'meta:$ ',
      'title:ls',
      'meta:user@box:~/x$ ',
      'title:echo',
    ]);
  });

  it('reads PowerShell variables, cmdlets, operators and comments', () => {
    expect(
      pieces(
        'Get-ChildItem -Path $env:HOME | Where-Object { $_.Length -gt 1 } # big\n<# a #>',
        'ps1',
      ),
    ).toEqual([
      'title:Get-ChildItem',
      'attr:$env:HOME',
      'title:Where-Object',
      'attr:$_',
      'keyword:-gt',
      'number:1',
      'comment:# big',
      'comment:<# a #>',
    ]);
    expect(kindsOf('[string]$x = $true', 'pwsh')).toEqual({
      '[string]': 'type',
      $x: 'attr',
      $true: 'keyword',
    });
  });

  it('reads Python triple-quoted strings, prefixes and decorators', () => {
    expect(
      pieces(
        '@dataclass\nclass User:\n    """doc\n    # not a comment"""\n    def f(self): return rb"x" if True else None  # c',
        'py',
      ),
    ).toEqual([
      'meta:@dataclass',
      'keyword:class',
      'type:User',
      'string:"""doc\n    # not a comment"""',
      'keyword:def',
      'title:f',
      'keyword:self',
      'keyword:return',
      'string:rb"x"',
      'keyword:if',
      'keyword:True',
      'keyword:else',
      'keyword:None',
      'comment:# c',
    ]);
    expect(kindsOf("x = f'''a\nb'''", 'python')).toEqual({ "f'''a\nb'''": 'string' });
  });

  it('reads Go, the C family, Java, Kotlin and Swift with their own words', () => {
    expect(kindsOf('func main() { var n int = 0x1F; fmt.Println(`raw`) }', 'go')).toEqual({
      func: 'keyword',
      main: 'title',
      var: 'keyword',
      int: 'type',
      '0x1F': 'number',
      Println: 'title',
      '`raw`': 'string',
    });
    expect(pieces('#include <stdio.h>\nint main(void) { return 0; }', 'c')).toEqual([
      'meta:#include <stdio.h>',
      'type:int',
      'title:main',
      'type:void',
      'keyword:return',
      'number:0',
    ]);
    expect(kindsOf('@Override public String name() { return null; }', 'java')).toEqual({
      '@Override': 'meta',
      public: 'keyword',
      String: 'type',
      name: 'title',
      return: 'keyword',
      null: 'keyword',
    });
    expect(kindsOf('string s = @"C:\\path";', 'cs')).toEqual({
      string: 'type',
      '@"C:\\path"': 'string',
    });
    expect(kindsOf('fun greet(name: String) = """hi"""', 'kotlin')).toEqual({
      fun: 'keyword',
      greet: 'title',
      String: 'type',
      '"""hi"""': 'string',
    });
    expect(kindsOf('guard let x = y else { return }', 'swift')).toEqual({
      guard: 'keyword',
      let: 'keyword',
      else: 'keyword',
      return: 'keyword',
    });
  });

  it('reads PHP, Ruby and Lua', () => {
    expect(kindsOf('<?php $name = "x"; echo strlen($name); ?>', 'php')).toEqual({
      '<?php': 'meta',
      $name: 'attr',
      '"x"': 'string',
      echo: 'keyword',
      strlen: 'title',
      '?>': 'meta',
    });
    expect(kindsOf('def greet(name) puts "hi #{name}" end # c\n@count = :sym', 'ruby')).toEqual({
      def: 'keyword',
      greet: 'title',
      '"hi #{name}"': 'string',
      end: 'keyword',
      '# c': 'comment',
      '@count': 'attr',
      ':sym': 'string',
    });
    expect(kindsOf('local function f() -- note\nend', 'lua')).toEqual({
      local: 'keyword',
      function: 'keyword',
      f: 'title',
      '-- note': 'comment',
      end: 'keyword',
    });
  });

  it('reads SQL keywords in any case', () => {
    expect(
      kindsOf("SELECT id FROM users WHERE name = 'it''s' -- c\nselect count(*) from t", 'sql'),
    ).toEqual({
      SELECT: 'keyword',
      FROM: 'keyword',
      WHERE: 'keyword',
      "'it''s'": 'string',
      '-- c': 'comment',
      select: 'keyword',
      count: 'title',
      from: 'keyword',
    });
  });

  it('reads CSS properties apart from selectors with pseudo-classes', () => {
    expect(pieces('.card:hover,\na:focus { color: #fff; margin:0 auto; } /* c */', 'css')).toEqual([
      'title:.card',
      'attr:color',
      'number:#fff',
      'attr:margin',
      'number:0',
      'comment:/* c */',
    ]);
    expect(kindsOf('@media (x) { a { b: url(http://x/a.png); } } // note', 'scss')).toMatchObject({
      '@media': 'keyword',
      b: 'attr',
      '// note': 'comment',
    });
  });

  it('reads HTML tags, attributes, comments and embedded scripts', () => {
    expect(
      pieces(
        '<!-- c --><a href="/x" class=\'y\' disabled>Link</a><script>const a = 1;</script>',
        'html',
      ),
    ).toEqual([
      'comment:<!-- c -->',
      'keyword:a',
      'attr:href',
      'string:"/x"',
      'attr:class',
      "string:'y'",
      'attr:disabled',
      'keyword:a',
      'keyword:script',
      'keyword:const',
      'number:1',
      'keyword:script',
    ]);
  });

  it('marks JSON keys apart from their values', () => {
    expect(kindsOf('{"a": "b"}', 'json')).toEqual({ '"a"': 'attr', '"b"': 'string' });
    expect(kindsOf('{"n": -1.5e3, "ok": true, "x": null} // c', 'jsonc')).toEqual({
      '"n"': 'attr',
      '1.5e3': 'number',
      '"ok"': 'attr',
      true: 'keyword',
      '"x"': 'attr',
      null: 'keyword',
      '// c': 'comment',
    });
  });

  it('reads YAML keys, list items and comments without touching URL fragments', () => {
    expect(
      pieces(
        '# c\nname: app\nitems:\n  - key: "v" # t\n  - plain\nurl: http://x/#frag\nok: true',
        'yml',
      ),
    ).toEqual([
      'comment:# c',
      'attr:name',
      'attr:items',
      'meta:-',
      'attr:key',
      'string:"v"',
      'comment:# t',
      'meta:-',
      'attr:url',
      'attr:ok',
      'keyword:true',
    ]);
    expect(kindsOf("msg: it's fine", 'yaml')).toEqual({ msg: 'attr' });
  });

  it('reads TOML and INI sections, keys and comments', () => {
    expect(pieces('[package]\nname = "x" # c\nversion = 1\n[[bin]]\n; ini note', 'toml')).toEqual([
      'title:[package]',
      'attr:name',
      'string:"x"',
      'comment:# c',
      'attr:version',
      'number:1',
      'title:[[bin]]',
      'comment:; ini note',
    ]);
  });

  it('reads Dockerfile instructions but not continuation lines', () => {
    expect(
      pieces('FROM node AS build\nRUN npm ci \\\n    env X=1\nENV PATH=$PATH', 'Dockerfile'),
    ).toEqual([
      'keyword:FROM',
      'keyword:AS',
      'keyword:RUN',
      'number:1',
      'keyword:ENV',
      'attr:$PATH',
    ]);
  });

  it('reads Makefile variables and targets', () => {
    expect(pieces('CC := gcc\nall: build\n\t$(CC) -o app main.c # c', 'makefile')).toEqual([
      'attr:CC',
      'title:all',
      'attr:$(CC)',
      'comment:# c',
    ]);
  });

  it('reads a diff one line at a time, using hunk counts for removed `--` lines', () => {
    const code =
      'diff --git a/x.sql b/x.sql\nindex 1..2 100644\n--- a/x.sql\n+++ b/x.sql\n' +
      '@@ -1,2 +1,2 @@\n--- old note\n+-- new note\n select 1;\n';
    const tokens = codeTokens(code, 'diff');
    expect(tokens.map((token) => token.kind)).toEqual([
      'meta',
      'meta',
      'meta',
      'meta',
      'hunk',
      'deleted',
      'inserted',
      'plain',
    ]);
    expect(tokens[5]?.text).toBe('--- old note\n');
    expect(codeTokens('@@ helpers @@\n-a\n+b\n+c', 'patch').map((token) => token.kind)).toEqual([
      'hunk',
      'deleted',
      'inserted',
      'inserted',
    ]);
  });

  it('leaves plain text and huge blocks alone', () => {
    expect(codeTokens('let a', '')).toEqual([{ kind: 'plain', text: 'let a' }]);
    expect(codeTokens('let a = 1', 'text')).toEqual([{ kind: 'plain', text: 'let a = 1' }]);
    expect(codeTokens('x'.repeat(100_001), 'rust')).toHaveLength(1);
  });

  it('colours unlabeled fences only when the language is clear', () => {
    expect(kindsOf('{"a": 1}', '')).toEqual({ '"a"': 'attr', '1': 'number' });
    expect(pieces('$ ls\nout', '')).toEqual(['meta:$ ', 'title:ls']);
  });

  it('keeps every character, in order, and only emits known kinds', () => {
    const samples = [
      'const a = `x`;\n/* c */ f(1)\n',
      'let a = 1;\r\n// c\r\nfn f() {}\r\n',
      'echo "a\r\nb" # c\r\n$ ls\r\nout\r\n',
      "name: 'x'\r\n- a: b\r\n",
      '@@ -1 +1 @@\r\n-a\r\n+b\r\n',
      '"unterminated \\" string',
      "'lonely",
      '/* never closed',
      // biome-ignore lint/suspicious/noTemplateCurlyInString: source shown as text.
      '`never closed ${x}',
      '$(( $((x $( <<EOF\nbody',
      '<a href="x\n<script>',
      '"""open triple',
      "r#\"raw\" b'x' '\\u{1F600}",
      '\u0000\u0007\r\r\n\t\v\f \u00a0 😀 中文 ',
      '',
      '\n',
      '\\',
      '$',
      '#',
      '<<',
    ];
    for (const language of LANGUAGE_NAMES) {
      for (const sample of samples) {
        const tokens = codeTokens(sample, language);
        expect(tokens.map((token) => token.text).join('')).toBe(sample);
        for (const token of tokens) {
          expect(KINDS).toContain(token.kind);
          expect(token.text === '' && tokens.length > 1).toBe(false);
        }
      }
    }
  });

  it('builds every scanner from capture-free rules', () => {
    for (const spec of new Set(LANGUAGES.values())) {
      for (const [, source] of spec.rules)
        expect(new RegExp(`${source}|`).exec('')).toHaveLength(1);
    }
  });

  const fill = (unit: string) => (length: number) => unit.repeat(Math.floor(length / unit.length));
  const ADVERSARIAL = [
    fill('"\\\'`/*<!--$(${#[@a:b=1 -x '),
    fill('"\\\'`/*<!--$(${#[@a:b=1 -x \n'),
    fill('"\\'),
    fill("'a"),
    fill('/*'),
    fill('$('),
    fill('<<A '),
    fill('<a "'),
    fill(' '),
    fill('a '),
    fill('a:'),
    fill('x='),
    fill('[('),
    fill('@@ -1 +1 @@\n-a\n'),
    (length: number) => `${'a'.repeat(length - 1)}(`,
  ];
  const PARTS = 32;
  const MOST_GROWTH = 4;

  /**
   * How many times as long a text takes as `PARTS` short ones of its kind, which are as long
   * together: once while the scanner is linear, up to `PARTS` times where it reads the same text
   * again and again. A slow or busy computer holds up both alike, and only ever adds to a time, so
   * the best of a few tries counts.
   */
  function growth(textOf: (length: number) => string, language: string): number {
    const whole = textOf(16_000);
    const part = textOf(16_000 / PARTS);
    let ofWhole = Number.POSITIVE_INFINITY;
    let ofParts = Number.POSITIVE_INFINITY;
    for (let tries = 0; tries < 6; tries += 1) {
      const started = performance.now();
      for (let count = 0; count < PARTS; count += 1) codeTokens(part, language);
      const between = performance.now();
      codeTokens(whole, language);
      ofWhole = Math.min(ofWhole, performance.now() - between);
      ofParts = Math.min(ofParts, between - started);
      if (tries > 0 && ofWhole < MOST_GROWTH * ofParts) break;
    }
    return ofWhole / ofParts;
  }

  it.each(REPRESENTATIVES)('stays linear on adversarial input in %j', (language) => {
    for (const textOf of ADVERSARIAL) {
      expect(growth(textOf, language)).toBeLessThan(MOST_GROWTH);
      // As long as any text that is coloured at all.
      expect(codeTokens(textOf(99_990), language).length).toBeGreaterThan(0);
    }
  });
});

describe('detectLanguage', () => {
  it('detects JSON, diffs and shell prompts', () => {
    expect(detectLanguage('  {"a": [1, 2]}\n')).toBe('json');
    expect(detectLanguage('[1, 2]')).toBe('json');
    expect(detectLanguage('diff --git a/x b/x\n--- a/x\n+++ b/x')).toBe('diff');
    expect(detectLanguage('@@ -1 +1 @@\n-a\n+b')).toBe('diff');
    expect(detectLanguage('\n$ npm test\nok')).toBe('console');
    expect(detectLanguage('! git status')).toBe('console');
  });

  it('stays unsure about prose, lists, code and near misses', () => {
    expect(detectLanguage('Hello there, this is plain prose.')).toBe('');
    expect(detectLanguage('- one\n- two\n+ three')).toBe('');
    expect(detectLanguage('def f(x):\n    return {x: 1}\n')).toBe('');
    expect(detectLanguage('{not: json}')).toBe('');
    expect(detectLanguage('[link](https://x.dev)')).toBe('');
    expect(detectLanguage('$5 is cheap')).toBe('');
    expect(detectLanguage('$  spaced')).toBe('');
    expect(detectLanguage(`[${'1,'.repeat(20_000)}1]`)).toBe('');
  });
});
