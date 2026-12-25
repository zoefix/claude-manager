import { describe, expect, it } from 'vitest';
import {
  fileTarget,
  guestFolder,
  guestPath,
  hostPath,
  sessionFolder,
  urlLength,
  webUrl,
} from './fileLinks';

describe('webUrl', () => {
  it('takes http and https pages only, without credentials', () => {
    expect(webUrl('https://claude.ai/settings')).toBe('https://claude.ai/settings');
    expect(webUrl('http://localhost:5173/')).toBe('http://localhost:5173/');
    for (const refused of [
      'javascript:alert(1)',
      'file:///etc/passwd',
      'https://user:secret@example.com/',
      'https://',
      'https://a.example/x y',
      'data:text/html,hi',
    ]) {
      expect(webUrl(refused), refused).toBeNull();
    }
  });

  it('leaves the sentence its punctuation and keeps brackets the address opened', () => {
    const candidate = 'https://example.com/docs.';
    expect(candidate.slice(0, urlLength(candidate))).toBe('https://example.com/docs');
    const wiki = 'https://en.wikipedia.org/wiki/Rust_(programming_language))';
    expect(wiki.slice(0, urlLength(wiki))).toBe(
      'https://en.wikipedia.org/wiki/Rust_(programming_language)',
    );
    const chinese = 'https://claude.hyo.moe/，';
    expect(chinese.slice(0, urlLength(chinese))).toBe('https://claude.hyo.moe/');
  });
});

describe('fileTarget', () => {
  it('reads paths, with a line when one follows', () => {
    expect(fileTarget('docs/setup.md', { strict: true })).toEqual({ path: 'docs/setup.md' });
    expect(fileTarget('/Users/me/app/README.md', { strict: true })).toEqual({
      path: '/Users/me/app/README.md',
    });
    expect(fileTarget('src/auth.rs:42', { strict: true })).toEqual({
      path: 'src/auth.rs',
      line: 42,
    });
    expect(fileTarget('src/auth.rs:42:7', { strict: false })).toEqual({
      path: 'src/auth.rs',
      line: 42,
    });
    expect(fileTarget('docs/guide.md#L12-L20', { strict: false })).toEqual({
      path: 'docs/guide.md',
      line: 12,
    });
    expect(fileTarget('文件/說明.md', { strict: true })).toEqual({ path: '文件/說明.md' });
  });

  it('asks running text for a folder and an extension, code spans less', () => {
    expect(fileTarget('README.md', { strict: true })).toBeNull();
    expect(fileTarget('README.md', { strict: false })).toEqual({ path: 'README.md' });
    expect(fileTarget('Dockerfile', { strict: false })).toEqual({ path: 'Dockerfile' });
    expect(fileTarget('src/features/', { strict: false })).toEqual({ path: 'src/features/' });
    expect(fileTarget('src/features/', { strict: true })).toBeNull();
  });

  it('is not fooled by words that only look like paths', () => {
    for (const word of ['and/or', 'TCP/IP', '1/2', '2026/11/10', 'km/h', 'v1.2/3']) {
      expect(fileTarget(word, { strict: true }), word).toBeNull();
    }
    for (const code of ['user.name', 'Node.js', '1.5', 'foo()', 'a b.md', '--flag', '~user/x.md']) {
      expect(fileTarget(code, { strict: false }), code).toBeNull();
    }
    expect(fileTarget('https://a.example/x.md', { strict: false })).toBeNull();
    expect(fileTarget('a//b.md', { strict: false })).toBeNull();
  });
});

describe('guestPath', () => {
  it('reads a path against the session folder and works out dots', () => {
    expect(guestPath('docs/setup.md', '/Users/me/app')).toBe('/Users/me/app/docs/setup.md');
    expect(guestPath('./a/../b.md', '/Users/me/app')).toBe('/Users/me/app/b.md');
    expect(guestPath('../other/c.md', '/Users/me/app')).toBe('/Users/me/other/c.md');
    expect(guestPath('/etc/hosts', '/Users/me/app')).toBe('/etc/hosts');
    expect(guestPath('src/', '/Users/me/app')).toBe('/Users/me/app/src');
  });

  it('reads a Windows folder the way Linux sees it', () => {
    expect(guestPath('r122-x.md', 'C:\\Users\\user1\\cmt-project-hw1')).toBe(
      '/mnt/cm-host/c/Users/user1/cmt-project-hw1/r122-x.md',
    );
    expect(guestPath('../docs/a.md', '\\\\?\\D:\\work\\中文')).toBe(
      '/mnt/cm-host/d/work/docs/a.md',
    );
    expect(guestPath('/mnt/cm-host/c/x.md', 'C:\\Users\\user1')).toBe('/mnt/cm-host/c/x.md');
    expect(guestFolder('C:\\Users\\Alice\\my project')).toBe(
      '/mnt/cm-host/c/Users/Alice/my project',
    );
    expect(guestFolder('/Users/me/app')).toBe('/Users/me/app');
    expect(guestFolder('D:\\')).toBe('/mnt/cm-host/d');
    expect(guestPath('docs/a.md', 'D:\\')).toBe('/mnt/cm-host/d/docs/a.md');
    for (const unseen of ['\\\\server\\share', 'C:work', 'C:\\a\\..\\b', 'C:\\a:stream']) {
      expect(guestFolder(unseen), unseen).toBeNull();
      expect(guestPath('x.md', unseen), unseen).toBeNull();
    }
  });

  it('cannot place the Linux home or a path above the root', () => {
    expect(guestPath('~/notes.md', '/Users/me/app')).toBeNull();
    expect(guestPath('/../../x.md', '/')).toBeNull();
  });
});

describe('sessionFolder', () => {
  const inWorktree = (folder: string) => `${folder}/.claude/worktrees/fix-login`;

  it('is the worktree the session is in, else the tab’s folder', () => {
    expect(sessionFolder('/Users/me/app', null)).toBe('/Users/me/app');
    expect(sessionFolder('/Users/me/app', inWorktree('/Users/me/app'))).toBe(
      '/Users/me/app/.claude/worktrees/fix-login',
    );
  });

  it('reads a worktree of a Windows folder the way Linux sees it', () => {
    const folder = sessionFolder('C:\\work\\app', inWorktree('/mnt/cm-host/c/work/app'));
    expect(guestPath('src/a.ts', folder)).toBe(
      '/mnt/cm-host/c/work/app/.claude/worktrees/fix-login/src/a.ts',
    );
  });

  it('stays the tab’s own folder when that one lies in the worktree', () => {
    const own = `${inWorktree('/Users/me/app')}/packages/web`;
    expect(sessionFolder(own, inWorktree('/Users/me/app'))).toBe(own);
  });
});

describe('hostPath', () => {
  it('leaves a path as it is on the Mac, where Linux names folders the same way', () => {
    const path = '/Users/me/app/.claude/worktrees/fix-login';
    expect(hostPath(path, '/Users/me/app')).toBe(path);
    expect(hostPath('/mnt/cm-host/c/x', '/Users/me/app')).toBe('/mnt/cm-host/c/x');
  });

  it('turns a shared Windows folder back into its drive path', () => {
    expect(
      hostPath('/mnt/cm-host/c/Users/user1/app/.claude/worktrees/fix', 'C:\\Users\\user1\\app'),
    ).toBe('C:\\Users\\user1\\app\\.claude\\worktrees\\fix');
    expect(hostPath('/mnt/cm-host/d/work/中文', '\\\\?\\D:\\work')).toBe('D:\\work\\中文');
    expect(hostPath('/mnt/cm-host/c', 'C:\\Users')).toBe('C:\\');
    expect(hostPath('/mnt/cm-host/c/', 'C:\\Users')).toBe('C:\\');
  });

  it('leaves a Linux name that would climb on Windows as it is', () => {
    const tab = 'C:\\Users\\user1\\app';
    for (const guest of [
      '/mnt/cm-host/c/Users/user1/app/..\\..\\..\\Windows',
      '/mnt/cm-host/c/Users/user1/app/src\\..\\..',
      '/mnt/cm-host/c/Users/user1/app/../x',
    ]) {
      expect(hostPath(guest, tab)).toBe(guest);
    }
    expect(hostPath('/mnt/cm-host/c/Users/user1/app/src\\lib', tab)).toBe(
      'C:\\Users\\user1\\app\\src\\lib',
    );
  });

  it('is the way back from `guestFolder`', () => {
    for (const folder of ['C:\\Users\\Alice\\my project', 'D:\\work\\中文']) {
      expect(hostPath(guestFolder(folder) ?? '', folder)).toBe(folder);
    }
  });

  it('leaves a path only Linux has as it is', () => {
    expect(hostPath('/home/user/.claude/x', 'C:\\Users\\user1')).toBe('/home/user/.claude/x');
    expect(hostPath('/mnt/cm-host/CC/x', 'C:\\Users\\user1')).toBe('/mnt/cm-host/CC/x');
    expect(hostPath('/mnt/cm-hostile/c/x', 'C:\\Users\\user1')).toBe('/mnt/cm-hostile/c/x');
  });
});
