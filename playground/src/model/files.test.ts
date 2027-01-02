import { describe, expect, it } from 'vitest';
import { watchEffect } from 'vue';
import { createSession, fileType, formatPermission, formatSize, HOME } from './files';
import type { Entry, Session, SortKey } from './files';

const names = (rows: Entry[]): string[] => rows.map((row) => row.name);
const filesOnly = (session: Session): string[] =>
  names(session.rows.filter((row) => !row.dir));
const dirsOnly = (session: Session): string[] => names(session.rows.filter((row) => row.dir));

const HOME_DIRS = [
  'backup',
  'chromium-cdp-2',
  'markdown',
  'penpot',
  'pgdata-16',
  'projects',
  'transfer',
  '下载',
  '图片',
  '文档',
];
const HOME_FILES = ['deploy.sh', 'notes.txt', 'README.md', 'release.zip', 'server.json'];

describe('formatSize', () => {
  it('formats bytes with reference units and one decimal at most', () => {
    expect(formatSize(0)).toBe('0 B');
    expect(formatSize(-10)).toBe('0 B');
    expect(formatSize(Number.NaN)).toBe('0 B');
    expect(formatSize(512)).toBe('512 B');
    expect(formatSize(1024)).toBe('1 KB');
    expect(formatSize(1536)).toBe('1.5 KB');
    expect(formatSize(1024 * 1024)).toBe('1 MB');
    expect(formatSize(192 * 1024 * 1024)).toBe('192 MB');
    expect(formatSize(1024 ** 3)).toBe('1 GB');
    expect(formatSize(1024 ** 4)).toBe('1 TB');
  });
});

describe('fileType', () => {
  const entry = (name: string, dir = false): Entry => ({
    name,
    dir,
    size: 0,
    time: '2026-01-01 00:00',
    mode: '0644',
  });

  it('labels folders and known file extensions', () => {
    expect(fileType(entry('projects', true))).toBe('文件夹');
    expect(fileType(entry('README.md'))).toBe('Markdown');
    expect(fileType(entry('notes.txt'))).toBe('文本文档');
    expect(fileType(entry('deploy.sh'))).toBe('Shell 脚本');
    expect(fileType(entry('server.json'))).toBe('JSON 文件');
    expect(fileType(entry('release.zip'))).toBe('压缩文件');
    expect(fileType(entry('data.tar.gz'))).toBe('压缩文件');
    expect(fileType(entry('main.rs'))).toBe('Rust 源文件');
    expect(fileType(entry('app.log'))).toBe('日志文件');
    expect(fileType(entry('banner.png'))).toBe('PNG 图片');
    expect(fileType(entry('photo.jpg'))).toBe('JPEG 图片');
    expect(fileType(entry('logo.svg'))).toBe('SVG 图片');
    expect(fileType(entry('PHOTO.PNG'))).toBe('PNG 图片');
  });

  it('falls back to 文件 for unknown or missing extensions', () => {
    expect(fileType(entry('archive.bin'))).toBe('文件');
    expect(fileType(entry('README'))).toBe('文件');
    expect(fileType(entry('.env'))).toBe('文件');
    expect(fileType(entry('name.'))).toBe('文件');
  });

  it('never returns prototype members for constructor or __proto__ extensions', () => {
    expect(fileType(entry('x.constructor'))).toBe('文件');
    expect(fileType(entry('x.__proto__'))).toBe('文件');
    expect(fileType(entry('constructor'))).toBe('文件');
    expect(fileType(entry('__proto__'))).toBe('文件');
    expect(typeof fileType(entry('x.constructor'))).toBe('string');
  });
});

describe('createSession initial state', () => {
  it('starts at HOME with the reference demo tree and no selection', () => {
    const session = createSession('serve1');
    expect(session.server).toBe('serve1');
    expect(session.cwd).toBe(HOME);
    expect(session.selected).toEqual([]);
    expect(session.query).toBe('');
    expect(session.hidden).toBe(false);
    expect(session.sort).toBe('name');
    expect(session.desc).toBe(false);
    expect(session.canBack).toBe(false);
    expect(session.canForward).toBe(false);
    expect(dirsOnly(session)).toEqual(HOME_DIRS);
    expect(filesOnly(session)).toEqual(HOME_FILES);
    expect(session.rows).toHaveLength(15);
    expect(session.rows.every((row) => !row.name.startsWith('.'))).toBe(true);
    expect(session.pins).toContain(HOME + '/projects');
    expect(session.pins).toContain(HOME + '/transfer');
    expect(session.pins.every((pin) => pin.startsWith('/'))).toBe(true);
  });

  it('exposes folder and file metadata from the reference tree', () => {
    const session = createSession('serve1');
    const projects = session.rows.find((row) => row.name === 'projects');
    expect(projects).toEqual({
      name: 'projects',
      dir: true,
      size: 0,
      time: '2026-12-31 20:15',
      mode: '0755',
    });
    const readme = session.rows.find((row) => row.name === 'README.md');
    expect(readme).toEqual({
      name: 'README.md',
      dir: false,
      size: 1832,
      time: '2026-12-30 11:20',
      mode: '0644',
    });
    expect(session.rows.find((row) => row.name === 'server.json')?.mode).toBe('0600');
  });

  it('toggles hidden dotfiles and keeps the tree multi-level', () => {
    const session = createSession('serve1');
    session.toggleHidden();
    expect(session.hidden).toBe(true);
    expect(session.rows).toHaveLength(17);
    expect(filesOnly(session)).toContain('.bashrc');
    expect(filesOnly(session)).toContain('.env');
    session.toggleHidden();
    expect(session.rows).toHaveLength(15);

    expect(session.go('~/projects/rfm/src')).toBe('');
    expect(filesOnly(session)).toEqual(['app.rs', 'lib.rs', 'main.rs']);
    expect(session.go('~/backup/db-2026-12-30')).toBe('');
    expect(filesOnly(session)).toEqual(['manifest.json', 'rfm_prod.sql.gz']);
  });

  it('applies the optional initial path and falls back to HOME when invalid', () => {
    const dev = createSession('dev-box', '~/projects');
    expect(dev.server).toBe('dev-box');
    expect(dev.cwd).toBe(HOME + '/projects');
    expect(dev.selected).toEqual([]);
    expect(dev.query).toBe('');
    expect(dev.canBack).toBe(true);
    expect(dev.canForward).toBe(false);

    const missing = createSession('fallback', '/does/not/exist');
    expect(missing.cwd).toBe(HOME);
    expect(missing.canBack).toBe(false);
  });
});

describe('navigation', () => {
  it('supports absolute, HOME, relative and parent paths with history', () => {
    const session = createSession('serve1');
    expect(session.go(HOME + '/projects')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects');
    expect(session.canBack).toBe(true);
    expect(session.canForward).toBe(false);
    expect(dirsOnly(session)).toEqual(['arke-notes', 'rfm', 'website']);

    expect(session.go('rfm')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects/rfm');
    expect(session.go('src')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects/rfm/src');
    expect(session.go('..')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects/rfm');
    expect(session.go('~')).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.go('/')).toBe('');
    expect(session.cwd).toBe('/');
    expect(session.up()).toBe('已经是根目录');
    expect(session.go('home/demo')).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.go('~/projects')).toBe('');
    expect(session.up()).toBe('');
    expect(session.cwd).toBe(HOME);
  });

  it('handles back, forward and forward-history truncation', () => {
    const session = createSession('serve1');
    expect(session.back()).toBe('没有可后退的历史记录');
    expect(session.forward()).toBe('没有可前进的历史记录');

    expect(session.go('/home/demo/projects')).toBe('');
    expect(session.go('/home/demo/markdown')).toBe('');
    expect(session.back()).toBe('');
    expect(session.cwd).toBe('/home/demo/projects');
    expect(session.canBack).toBe(true);
    expect(session.canForward).toBe(true);

    expect(session.go('/home/demo/transfer')).toBe('');
    expect(session.cwd).toBe('/home/demo/transfer');
    expect(session.canForward).toBe(false);
    expect(session.forward()).toBe('没有可前进的历史记录');

    expect(session.back()).toBe('');
    expect(session.cwd).toBe('/home/demo/projects');
    expect(session.forward()).toBe('');
    expect(session.cwd).toBe('/home/demo/transfer');
  });

  it('returns Chinese errors without changing cwd on failure', () => {
    const session = createSession('serve1');
    session.go('/home/demo/projects');
    expect(session.go('/nope')).toBe('目录不存在：/nope');
    expect(session.cwd).toBe('/home/demo/projects');
    expect(session.go('/home/demo/README.md')).toBe('不是目录：/home/demo/README.md');
    expect(session.go('~someone')).toBe('无法展开路径：~someone');
    expect(session.go('')).toBe('路径不能为空');
    expect(session.go('   ')).toBe('路径不能为空');
    expect(session.cwd).toBe('/home/demo/projects');
    expect(session.up()).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.up()).toBe('');
    expect(session.cwd).toBe('/home');
    expect(session.up()).toBe('');
    expect(session.cwd).toBe('/');
  });

  it('resets query, selection and anchor on successful navigation', () => {
    const session = createSession('serve1');
    session.pick('projects');
    session.filter('pro');
    expect(session.query).toBe('pro');
    expect(session.go(HOME + '/projects')).toBe('');
    expect(session.query).toBe('');
    expect(session.selected).toEqual([]);

    session.pick('rfm');
    expect(session.go('~')).toBe('');
    expect(session.selected).toEqual([]);
    expect(session.query).toBe('');

    // A same-directory go still resets search and selection.
    session.pick('projects');
    session.filter('pro');
    expect(session.go('~')).toBe('');
    expect(session.query).toBe('');
    expect(session.selected).toEqual([]);

    // Failed navigation keeps the current search and selection.
    session.pick('projects');
    session.filter('pro');
    expect(session.go('/missing')).not.toBe('');
    expect(session.query).toBe('pro');
    expect(session.selected).toEqual(['projects']);
  });
});

describe('create', () => {
  it('creates files and folders in the current directory and selects the new item', () => {
    const session = createSession('serve1');
    expect(session.create('newdir', true)).toBe('');
    expect(session.exists('newdir')).toBe(true);
    const dir = session.rows.find((row) => row.name === 'newdir');
    expect(dir?.dir).toBe(true);
    expect(dir?.size).toBe(0);
    expect(dir?.mode).toBe('0755');
    expect(dir?.time).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);
    expect(session.selected).toEqual(['newdir']);

    expect(session.create('new.txt', false, 123.9)).toBe('');
    const file = session.rows.find((row) => row.name === 'new.txt');
    expect(file?.dir).toBe(false);
    expect(file?.size).toBe(123);
    expect(file?.mode).toBe('0644');
    expect(session.selected).toEqual(['new.txt']);

    expect(session.create('zero.bin', false)).toBe('');
    expect(session.rows.find((row) => row.name === 'zero.bin')?.size).toBe(0);
    expect(session.selected).toEqual(['zero.bin']);
    expect(session.create('ignored-size', true, 999)).toBe('');
    expect(session.rows.find((row) => row.name === 'ignored-size')?.size).toBe(0);
  });

  it('rejects duplicates, bad names and bad sizes without changing selection', () => {
    const session = createSession('serve1');
    session.pick('projects');
    expect(session.create('projects', true)).toBe('同名项已存在：projects');
    expect(session.create('projects', false, 1)).toBe('同名项已存在：projects');
    expect(session.selected).toEqual(['projects']);
    expect(session.rows.find((row) => row.name === 'projects')?.dir).toBe(true);

    const badNames: [string, string][] = [
      ['', '名称不能为空'],
      ['   ', '名称不能全为空白'],
      ['.', '名称不能是 . 或 ..'],
      ['..', '名称不能是 . 或 ..'],
      ['a/b', '名称不能包含斜杠、反斜杠或控制字符'],
      ['a\\b', '名称不能包含斜杠、反斜杠或控制字符'],
      ['a\u0000b', '名称不能包含斜杠、反斜杠或控制字符'],
      ['a'.repeat(256), '名称过长（最多 255 个字符）'],
    ];
    for (const [name, error] of badNames) {
      expect(session.create(name, false)).toBe(error);
      expect(session.exists(name)).toBe(false);
    }
    expect(session.create('ok', false, -1)).toBe('文件大小无效：-1');
    expect(session.create('ok', false, Number.NaN)).toBe('文件大小无效：NaN');
    expect(session.create('ok', false, Number.POSITIVE_INFINITY)).toBe(
      '文件大小无效：Infinity',
    );
    expect(session.exists('ok')).toBe(false);
    expect(session.selected).toEqual(['projects']);
  });

  it('creates across directories without navigating or changing selection', () => {
    const session = createSession('serve1');
    session.pick('projects');
    expect(session.create('remote.txt', false, 10, '~/projects/rfm')).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.selected).toEqual(['projects']);
    expect(session.exists('remote.txt')).toBe(false);
    expect(session.exists('remote.txt', '~/projects/rfm')).toBe(true);
    expect(session.exists('remote.txt', '/home/demo/projects/rfm')).toBe(true);

    expect(session.go('~/projects/rfm')).toBe('');
    expect(session.selected).toEqual([]);
    expect(session.rows.find((row) => row.name === 'remote.txt')?.size).toBe(10);

    // A path that resolves to the current directory counts as current.
    expect(session.create('sub', true, 0, '.')).toBe('');
    expect(session.selected).toEqual(['sub']);
    expect(session.create('relative.txt', false, 1, '../..')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects/rfm');
    expect(session.exists('relative.txt', HOME)).toBe(true);
    expect(session.selected).toEqual(['sub']);
  });

  it('reports invalid target paths', () => {
    const session = createSession('serve1');
    expect(session.create('x', false, 0, '/missing')).toBe('目标目录不存在：/missing');
    expect(session.create('x', false, 0, '/home/demo/README.md')).toBe(
      '不是目录：/home/demo/README.md',
    );
    expect(session.create('x', false, 0, '~bad')).toBe('无法展开路径：~bad');
    expect(session.create('x', false, 0, '')).toBe('路径不能为空');
    expect(session.exists('x')).toBe(false);
  });

  it('only selects new items that are visible in the current directory', () => {
    const session = createSession('serve1');
    session.clear();
    expect(session.create('.secret', false, 5)).toBe('');
    expect(session.exists('.secret')).toBe(true);
    expect(session.selected).toEqual([]);
    session.toggleHidden();
    expect(names(session.rows)).toContain('.secret');

    session.filter('README');
    session.clear();
    expect(session.create('other.txt', false, 1)).toBe('');
    expect(session.selected).toEqual([]);
    expect(names(session.rows)).toEqual(['README.md']);
  });
});

describe('rename', () => {
  it('renames in the current directory and selects the visible new name', () => {
    const session = createSession('serve1');
    session.pick('notes.txt');
    expect(session.rename('notes.txt', 'notes2.txt')).toBe('');
    expect(session.exists('notes.txt')).toBe(false);
    expect(session.exists('notes2.txt')).toBe(true);
    expect(session.selected).toEqual(['notes2.txt']);
    expect(filesOnly(session)).toEqual([
      'deploy.sh',
      'notes2.txt',
      'README.md',
      'release.zip',
      'server.json',
    ]);

    expect(session.rename('notes2.txt', 'notes2.txt')).toBe('');
    expect(session.selected).toEqual(['notes2.txt']);

    session.clear();
    expect(session.rename('README.md', 'README2.md')).toBe('');
    expect(session.selected).toEqual(['README2.md']);
    expect(session.rows.find((row) => row.name === 'README2.md')?.size).toBe(1832);
  });

  it('never overwrites and rejects invalid or missing names', () => {
    const session = createSession('serve1');
    session.pick('notes.txt');
    expect(session.rename('notes.txt', 'deploy.sh')).toBe('同名项已存在：deploy.sh');
    expect(session.exists('notes.txt')).toBe(true);
    expect(session.rename('missing', 'x')).toBe('找不到要重命名的项：missing');
    expect(session.rename('', 'x')).toBe('找不到要重命名的项');
    expect(session.rename('notes.txt', 'a/b')).toBe('名称不能包含斜杠、反斜杠或控制字符');
    expect(session.rename('notes.txt', '')).toBe('名称不能为空');
    expect(session.rename('notes.txt', '.')).toBe('名称不能是 . 或 ..');
    expect(session.exists('notes.txt')).toBe(true);
    expect(session.selected).toEqual(['notes.txt']);
  });

  it('protects HOME and its ancestors', () => {
    const session = createSession('serve1');
    expect(session.go('/home')).toBe('');
    expect(session.rename('demo', 'other')).toBe('不能重命名受保护的目录：/home/demo');
    expect(session.exists('demo')).toBe(true);
    expect(session.go('/')).toBe('');
    expect(session.rename('home', 'other')).toBe('不能重命名受保护的目录：/home');
    expect(session.exists('home')).toBe(true);
  });

  it('updates history and pins for renamed directories and descendants', () => {
    const session = createSession('serve1');
    expect(session.pin('~/projects/rfm')).toBeUndefined();
    expect(session.pins).toContain(HOME + '/projects/rfm');
    expect(session.go('~/projects')).toBe('');
    expect(session.go('rfm')).toBe('');
    expect(session.go('~')).toBe('');
    // History: HOME -> projects -> projects/rfm -> HOME.
    expect(session.rename('projects', 'workspace')).toBe('');
    expect(session.exists('projects')).toBe(false);
    expect(session.exists('workspace')).toBe(true);
    expect(session.pins).toContain(HOME + '/workspace');
    expect(session.pins).toContain(HOME + '/workspace/rfm');
    expect(session.pins).not.toContain(HOME + '/projects');
    expect(session.pins).not.toContain(HOME + '/projects/rfm');
    expect(new Set(session.pins).size).toBe(session.pins.length);

    expect(session.back()).toBe('');
    expect(session.cwd).toBe(HOME + '/workspace/rfm');
    expect(session.back()).toBe('');
    expect(session.cwd).toBe(HOME + '/workspace');
  });
});

describe('remove', () => {
  it('deletes files and folders and clears deleted selections', () => {
    const session = createSession('serve1');
    session.pick('notes.txt');
    session.pick('release.zip', true);
    expect(session.remove(['notes.txt', 'missing'])).toBe('找不到项目：missing');
    expect(session.exists('notes.txt')).toBe(true);
    expect(session.selected).toEqual(['notes.txt', 'release.zip']);

    expect(session.remove(['notes.txt', 'notes.txt'])).toBe('');
    expect(session.exists('notes.txt')).toBe(false);
    expect(session.selected).toEqual(['release.zip']);

    expect(session.remove([])).toBe('');
    expect(session.remove([''])).toBe('名称必须是字符串');
    expect(session.remove(['README.md'])).toBe('');
    expect(session.exists('README.md')).toBe(false);
    expect(session.selected).toEqual(['release.zip']);
  });

  it('protects HOME and ancestors and validates the whole batch first', () => {
    const session = createSession('serve1');
    expect(session.go('/home')).toBe('');
    expect(session.remove(['demo'])).toBe('不能删除受保护的目录：/home/demo');
    expect(session.exists('demo')).toBe(true);
    expect(session.go('/')).toBe('');
    expect(session.remove(['home'])).toBe('不能删除受保护的目录：/home');
    expect(session.exists('home')).toBe(true);

    expect(session.go('~')).toBe('');
    expect(session.remove(['projects', 'does-not-exist'])).toBe(
      '找不到项目：does-not-exist',
    );
    expect(session.exists('projects')).toBe(true);
  });

  it('prunes history, pins and anchor for deleted directories', () => {
    const session = createSession('serve1');
    expect(session.pin('~/projects/rfm')).toBeUndefined();
    expect(session.go('/home/demo/projects/rfm')).toBe('');
    expect(session.go('/home/demo')).toBe('');
    session.pick('projects');
    expect(session.remove(['projects'])).toBe('');
    expect(session.exists('projects')).toBe(false);
    expect(session.selected).toEqual([]);
    expect(session.pins).not.toContain(HOME + '/projects');
    expect(session.pins).not.toContain(HOME + '/projects/rfm');
    // History had HOME -> projects -> rfm -> HOME; pruning keeps one HOME.
    expect(session.canBack).toBe(false);
    expect(session.back()).toBe('没有可后退的历史记录');

    session.pick('notes.txt');
    expect(session.remove(['notes.txt'])).toBe('');
    session.pick('README.md', false, true);
    expect(session.selected).toEqual(['README.md']);
  });
});

describe('exists', () => {
  it('checks the current directory or a resolved path', () => {
    const session = createSession('serve1');
    expect(session.exists('projects')).toBe(true);
    expect(session.exists('missing')).toBe(false);
    expect(session.exists('.env')).toBe(true);
    expect(session.exists('rfm', '~/projects')).toBe(true);
    expect(session.exists('rfm', 'projects')).toBe(true);
    expect(session.exists('projects', '/home/demo/projects')).toBe(false);
    expect(session.exists('README.md', '/home/demo/projects/rfm/README.md')).toBe(false);
    expect(session.exists('x', '/missing')).toBe(false);
    expect(session.exists('x', '~bad')).toBe(false);
  });
});

describe('selection', () => {
  it('supports single, ctrl toggle, shift range and ctrl+shift union', () => {
    const session = createSession('serve1');
    session.pick('projects');
    expect(session.selected).toEqual(['projects']);

    session.pick('markdown');
    expect(session.selected).toEqual(['markdown']);
    session.pick('transfer', false, true);
    expect(session.selected).toEqual([
      'markdown',
      'penpot',
      'pgdata-16',
      'projects',
      'transfer',
    ]);
    // Anchor stays on markdown, so another shift-click starts there.
    session.pick('backup', false, true);
    expect(session.selected).toEqual(['backup', 'chromium-cdp-2', 'markdown']);
    session.pick('penpot', true, true);
    expect(session.selected).toEqual(['backup', 'chromium-cdp-2', 'markdown', 'penpot']);
    session.pick('backup', false, true);
    expect(session.selected).toEqual(['backup', 'chromium-cdp-2', 'markdown']);

    session.pick('markdown', true);
    expect(session.selected).toEqual(['backup', 'chromium-cdp-2']);
    session.pick('markdown', true);
    expect(session.selected).toEqual(['backup', 'chromium-cdp-2', 'markdown']);
    session.pick('not-visible', true);
    session.pick('not-visible');
    expect(session.selected).toEqual(['backup', 'chromium-cdp-2', 'markdown']);
  });

  it('resets anchor on clear and falls back to single selection without an anchor', () => {
    const session = createSession('serve1');
    session.pick('backup');
    session.clear();
    expect(session.selected).toEqual([]);
    session.pick('projects', false, true);
    expect(session.selected).toEqual(['projects']);
    session.pick('markdown', false, true);
    expect(session.selected).toEqual([
      'markdown',
      'penpot',
      'pgdata-16',
      'projects',
    ]);
  });

  it('selects all visible rows and uses the visible row order', () => {
    const session = createSession('serve1');
    session.selectAll();
    expect(session.selected).toEqual(names(session.rows));
    expect(session.selected).toHaveLength(15);
    expect(session.selected).not.toContain('.env');

    // selectAll clears the anchor, so shift-click behaves like a single pick.
    session.pick('penpot', false, true);
    expect(session.selected).toEqual(['penpot']);

    session.filter('pro');
    session.selectAll();
    expect(session.selected).toEqual(['projects']);

    session.filter('read');
    session.selectAll();
    expect(session.selected).toEqual(['README.md']);
  });

  it('drops invisible selections when filtering or hiding', () => {
    const session = createSession('serve1');
    session.pick('projects');
    session.pick('README.md', true);
    expect(session.selected).toEqual(['projects', 'README.md']);

    session.filter('pro');
    expect(session.selected).toEqual(['projects']);
    session.filter('README.md');
    expect(session.selected).toEqual([]);

    session.filter('');
    session.clear();
    session.toggleHidden();
    session.pick('.bashrc');
    session.pick('projects', true);
    expect(session.selected).toEqual(['.bashrc', 'projects']);
    session.toggleHidden();
    expect(session.selected).toEqual(['projects']);
    session.pick('.env');
    expect(session.selected).toEqual(['projects']);

    session.clear();
    session.toggleHidden();
    session.pick('.env');
    expect(session.selected).toEqual(['.env']);
    session.toggleHidden();
    expect(session.selected).toEqual([]);
  });
});

describe('order', () => {
  it('toggles descending on the same key and resets it on a new key', () => {
    const session = createSession('serve1');
    session.order('name');
    expect(session.sort).toBe('name');
    expect(session.desc).toBe(true);
    expect(dirsOnly(session)).toEqual([...HOME_DIRS].reverse());
    expect(filesOnly(session)).toEqual([...HOME_FILES].reverse());

    session.order('size');
    expect(session.sort).toBe('size');
    expect(session.desc).toBe(false);
    session.order('size');
    expect(session.desc).toBe(true);
    session.order('name' as SortKey);
    expect(session.sort).toBe('name');
    expect(session.desc).toBe(false);
  });

  it('keeps folders first for every key and direction', () => {
    const session = createSession('serve1');
    const keys: SortKey[] = ['name', 'size', 'time', 'mode', 'type'];
    for (const key of keys) {
      session.order(key);
      session.order(key); // desc = true
      expect(dirsOnly(session)).toHaveLength(10);
      expect(session.rows.slice(0, 10).every((row) => row.dir)).toBe(true);
      expect(filesOnly(session)).toHaveLength(5);
    }
  });

  it('sorts files by size, time, mode and extension', () => {
    const session = createSession('serve1');

    session.order('size');
    expect(filesOnly(session)).toEqual([
      'notes.txt',
      'server.json',
      'README.md',
      'deploy.sh',
      'release.zip',
    ]);
    session.order('size');
    expect(filesOnly(session)).toEqual([
      'release.zip',
      'deploy.sh',
      'README.md',
      'server.json',
      'notes.txt',
    ]);

    session.order('time');
    expect(filesOnly(session)).toEqual([
      'deploy.sh',
      'README.md',
      'notes.txt',
      'release.zip',
      'server.json',
    ]);

    session.order('mode');
    expect(filesOnly(session)).toEqual([
      'server.json',
      'notes.txt',
      'README.md',
      'release.zip',
      'deploy.sh',
    ]);

    session.order('type');
    expect(filesOnly(session)).toEqual([
      'server.json',
      'README.md',
      'deploy.sh',
      'notes.txt',
      'release.zip',
    ]);
    session.order('type');
    expect(filesOnly(session)).toEqual([
      'release.zip',
      'notes.txt',
      'deploy.sh',
      'README.md',
      'server.json',
    ]);
  });

  it('sorts English names naturally before Chinese names', () => {
    const session = createSession('serve1');
    const rows = session.rows;
    expect(names(rows).indexOf('markdown')).toBeLessThan(names(rows).indexOf('图片'));
    expect(names(rows).indexOf('projects')).toBeLessThan(names(rows).indexOf('文档'));

    expect(session.go('/home/demo/transfer/incoming')).toBe('');
    expect(names(session.rows)).toEqual([
      'archive-part1.7z',
      'archive-part2.7z',
      'big-backup.tar.rfmpart',
    ]);
  });
});

describe('pin', () => {
  it('toggles the current directory by default and resolves paths to absolute', () => {
    const session = createSession('serve1');
    expect(session.pins).toEqual([
      HOME + '/projects',
      HOME + '/markdown',
      HOME + '/transfer',
      HOME + '/图片',
      HOME + '/下载',
    ]);

    session.pin();
    expect(session.pins).toContain(HOME);
    session.pin(HOME);
    expect(session.pins).not.toContain(HOME);

    session.pin('projects');
    expect(session.pins).not.toContain(HOME + '/projects');
    session.pin('~/projects');
    expect(session.pins).toContain(HOME + '/projects');

    expect(session.pin('/home/demo/projects/../projects/rfm')).toBeUndefined();
    expect(session.pins).toContain(HOME + '/projects/rfm');
    session.pin();
    expect(session.pins).toContain(HOME);
    expect(session.pins.filter((pin) => pin === HOME)).toHaveLength(1);
  });

  it('toggles the current directory after navigation and ignores invalid tilde paths', () => {
    const session = createSession('serve1');
    expect(session.go('~/markdown')).toBe('');
    session.pin();
    expect(session.pins).not.toContain(HOME + '/markdown');
    session.pin();
    expect(session.pins).toContain(HOME + '/markdown');

    const before = [...session.pins];
    session.pin('~nobody');
    expect(session.pins).toEqual(before);
  });
});

describe('reactivity and session isolation', () => {
  it('updates rows, selection and navigation flags through Vue reactivity', () => {
    const session = createSession('serve1');
    const rowSnapshots: string[] = [];
    const selectionSnapshots: string[] = [];
    const navSnapshots: string[] = [];

    const stopRows = watchEffect(
      () => {
        rowSnapshots.push(session.rows.map((row) => row.name).join('|'));
      },
      { flush: 'sync' },
    );
    const stopSelection = watchEffect(
      () => {
        selectionSnapshots.push(session.selected.join(','));
      },
      { flush: 'sync' },
    );
    const stopNav = watchEffect(
      () => {
        navSnapshots.push(`${session.cwd}:${session.canBack}:${session.canForward}`);
      },
      { flush: 'sync' },
    );

    const rowRuns = rowSnapshots.length;
    const selectionRuns = selectionSnapshots.length;
    const navRuns = navSnapshots.length;

    expect(session.create('react.txt', false, 1)).toBe('');
    expect(rowSnapshots.length).toBeGreaterThan(rowRuns);
    expect(rowSnapshots[rowSnapshots.length - 1]).toContain('react.txt');
    expect(selectionSnapshots.length).toBeGreaterThan(selectionRuns);
    expect(selectionSnapshots[selectionSnapshots.length - 1]).toBe('react.txt');

    expect(session.go('/home/demo/projects')).toBe('');
    expect(navSnapshots.length).toBeGreaterThan(navRuns);
    expect(navSnapshots[navSnapshots.length - 1]).toBe(
      '/home/demo/projects:true:false',
    );
    expect(rowSnapshots[rowSnapshots.length - 1]).toBe('arke-notes|rfm|website');

    expect(session.rename('rfm', 'rfm-core')).toBe('');
    expect(rowSnapshots[rowSnapshots.length - 1]).toBe(
      'arke-notes|rfm-core|website',
    );
    expect(session.remove(['rfm-core'])).toBe('');
    expect(rowSnapshots[rowSnapshots.length - 1]).toBe('arke-notes|website');

    stopRows();
    stopSelection();
    stopNav();
  });

  it('keeps all file state isolated between sessions', () => {
    const serve1 = createSession('serve1');
    const devBox = createSession('dev-box', '~/projects');
    expect(serve1.server).toBe('serve1');
    expect(devBox.server).toBe('dev-box');
    expect(serve1.cwd).toBe(HOME);
    expect(devBox.cwd).toBe(HOME + '/projects');

    // App initial selection on one session does not leak into the other.
    serve1.pick('projects');
    expect(serve1.selected).toEqual(['projects']);
    expect(devBox.selected).toEqual([]);

    expect(serve1.create('only-serve1.txt', false, 1)).toBe('');
    expect(serve1.exists('only-serve1.txt')).toBe(true);
    expect(devBox.exists('only-serve1.txt')).toBe(false);

    expect(devBox.create('only-dev-box', true)).toBe('');
    expect(serve1.exists('only-dev-box')).toBe(false);

    devBox.order('size');
    devBox.filter('only');
    devBox.toggleHidden();
    devBox.pin('/tmp');
    expect(serve1.sort).toBe('name');
    expect(serve1.query).toBe('');
    expect(serve1.hidden).toBe(false);
    expect(serve1.pins).not.toContain('/tmp');
    expect(serve1.rows).not.toBe(devBox.rows);

    expect(serve1.go('/tmp')).toBe('');
    expect(devBox.cwd).toBe(HOME + '/projects');
    expect(serve1.canBack).toBe(true);
    expect(devBox.canBack).toBe(true);
  });
});

describe('formatPermission', () => {
  const entry = (dir: boolean, mode: string): Entry => ({
    name: dir ? 'projects' : 'README.md',
    dir,
    size: 0,
    time: '2026-01-01 00:00',
    mode,
  });

  it('formats four-digit numeric modes with the requested format', () => {
    expect(formatPermission(entry(true, '0755'))).toBe('0755');
    expect(formatPermission(entry(true, '0755'), 'numeric')).toBe('0755');
    expect(formatPermission(entry(false, '0644'), 'numeric')).toBe('0644');
    expect(formatPermission(entry(false, '755'), 'numeric')).toBe('0755');
    expect(formatPermission(entry(true, '0755'), 'rwx')).toBe('drwxr-xr-x');
    expect(formatPermission(entry(false, '0644'), 'rwx')).toBe('-rw-r--r--');
    expect(formatPermission(entry(false, '0600'), 'rwx')).toBe('-rw-------');
    expect(formatPermission(entry(true, '0700'), 'rwx')).toBe('drwx------');
    expect(formatPermission(entry(false, '0755'), 'rwx')).toBe('-rwxr-xr-x');
  });

  it('formats sticky, setuid and setgid bits in the rwx form', () => {
    expect(formatPermission(entry(true, '1777'), 'rwx')).toBe('drwxrwxrwt');
    expect(formatPermission(entry(false, '4755'), 'rwx')).toBe('-rwsr-xr-x');
    expect(formatPermission(entry(false, '4644'), 'rwx')).toBe('-rwSr--r--');
    expect(formatPermission(entry(false, '2755'), 'rwx')).toBe('-rwxr-sr-x');
    expect(formatPermission(entry(true, '2750'), 'rwx')).toBe('drwxr-s---');
  });

  it('falls back to a dash for missing or invalid modes', () => {
    expect(formatPermission(entry(false, ''))).toBe('—');
    expect(formatPermission(entry(false, 'abc'), 'rwx')).toBe('—');
    expect(formatPermission(entry(false, '0888'), 'numeric')).toBe('—');
  });

  it('uses displayName for search entries when labelling file types', () => {
    const searchEntry: Entry = {
      name: 'projects/rfm/README',
      displayName: 'README.md',
      dir: false,
      size: 1,
      time: '2026-01-01 00:00',
      mode: '0644',
    };
    expect(fileType(searchEntry)).toBe('Markdown');
  });
});

describe('recursive search', () => {
  it('starts non-recursive and only shows tree results for a non-empty query', () => {
    const session = createSession('serve1');
    expect(session.recursive).toBe(false);
    expect(session.searchingTree).toBe(false);

    session.setRecursive(true);
    expect(session.recursive).toBe(true);
    expect(session.searchingTree).toBe(false);
    expect(session.rows).toHaveLength(15);

    session.filter('   ');
    expect(session.searchingTree).toBe(false);
    expect(session.rows).toHaveLength(15);

    session.filter('README');
    expect(session.searchingTree).toBe(true);
  });

  it('finds nested entries with relative-path keys and display metadata', () => {
    const session = createSession('serve1');
    session.setRecursive(true);
    session.filter('  README  ');
    expect(session.searchingTree).toBe(true);
    expect(names(session.rows)).toEqual([
      'README.md',
      'backup/README.txt',
      'projects/rfm/README.md',
    ]);
    expect(session.rows[0]).toMatchObject({
      name: 'README.md',
      displayName: 'README.md',
      location: '当前目录',
      dir: false,
      size: 1832,
      time: '2026-12-30 11:20',
      mode: '0644',
    });
    expect(session.rows[1]).toMatchObject({
      name: 'backup/README.txt',
      displayName: 'README.txt',
      location: 'backup',
      dir: false,
      size: 320,
    });
    expect(session.rows[2]).toMatchObject({
      name: 'projects/rfm/README.md',
      displayName: 'README.md',
      location: 'projects/rfm',
      dir: false,
      size: 5230,
    });

    session.filter('main.rs');
    expect(names(session.rows)).toEqual(['projects/rfm/src/main.rs']);
    expect(session.rows[0]).toMatchObject({
      displayName: 'main.rs',
      location: 'projects/rfm/src',
      dir: false,
      size: 18420,
    });

    session.filter('website');
    expect(names(session.rows)).toEqual(['projects/website']);
    expect(session.rows[0]).toMatchObject({
      displayName: 'website',
      location: 'projects',
      dir: true,
    });

    session.filter('src');
    expect(names(session.rows)).toEqual(['projects/rfm/src']);
    expect(session.rows[0]?.dir).toBe(true);
  });

  it('groups results by directory, folders first, then natural name order', () => {
    const session = createSession('serve1');
    expect(session.create('match-dir', true)).toBe('');
    expect(session.create('Match.txt', false, 10)).toBe('');
    expect(session.create('a-match.txt', false, 10)).toBe('');
    expect(session.create('nested', true)).toBe('');
    expect(session.create('x-match.md', false, 10, '~/nested')).toBe('');
    session.setRecursive(true);
    session.filter('match');
    expect(names(session.rows)).toEqual([
      'match-dir',
      'a-match.txt',
      'Match.txt',
      'nested/x-match.md',
    ]);
    expect(session.rows[0]?.dir).toBe(true);
    expect(session.rows[3]?.location).toBe('nested');
  });

  it('respects hidden items and hidden directories while walking the tree', () => {
    const session = createSession('serve1');
    session.setRecursive(true);
    session.filter('.env');
    expect(session.rows).toEqual([]);
    session.toggleHidden();
    expect(names(session.rows)).toEqual(['.env']);
    expect(session.rows[0]).toMatchObject({ displayName: '.env', location: '当前目录' });
    session.toggleHidden();
    expect(session.rows).toEqual([]);

    expect(session.create('.secret', true)).toBe('');
    expect(session.create('inside.txt', false, 5, '~/.secret')).toBe('');
    session.filter('inside');
    expect(session.rows).toEqual([]);
    session.toggleHidden();
    expect(names(session.rows)).toEqual(['.secret/inside.txt']);
    expect(session.rows[0]).toMatchObject({
      displayName: 'inside.txt',
      location: '.secret',
    });
  });

  it('prunes selections that disappear when toggling tree scope', () => {
    const session = createSession('serve1');
    session.setRecursive(true);
    session.filter('README');
    session.pick('backup/README.txt');
    session.pick('projects/rfm/README.md', true);
    expect(session.selected).toEqual(['backup/README.txt', 'projects/rfm/README.md']);

    session.filter('main');
    expect(session.selected).toEqual([]);
    session.selectAll();
    expect(session.selected).toEqual(['projects/rfm/src/main.rs']);

    session.filter('README');
    session.selectAll();
    expect(session.selected).toEqual([
      'README.md',
      'backup/README.txt',
      'projects/rfm/README.md',
    ]);

    session.pick('projects/rfm/README.md');
    session.setRecursive(false);
    expect(session.searchingTree).toBe(false);
    expect(names(session.rows)).toEqual(['README.md']);
    expect(session.selected).toEqual([]);

    session.setRecursive(true);
    session.filter('README');
    session.pick('projects/rfm/README.md');
    session.recursive = false;
    expect(session.recursive).toBe(false);
    expect(session.selected).toEqual([]);
  });

  it('keeps search keys relative to a nested current path', () => {
    const session = createSession('serve1');
    expect(session.go('~/projects')).toBe('');
    session.setRecursive(true);
    session.filter('README');
    expect(names(session.rows)).toEqual(['rfm/README.md']);
    expect(session.rows[0]).toMatchObject({
      name: 'rfm/README.md',
      displayName: 'README.md',
      location: 'rfm',
    });
    expect(session.locate('rfm/README.md')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects/rfm');
    expect(session.selected).toEqual(['README.md']);
  });
});

describe('locate', () => {
  it('enters the parent directory, clears the search and selects a nested file', () => {
    const session = createSession('serve1');
    session.setRecursive(true);
    session.filter('main.rs');
    expect(session.searchingTree).toBe(true);
    expect(session.locate('projects/rfm/src/main.rs')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects/rfm/src');
    expect(session.query).toBe('');
    expect(session.searchingTree).toBe(false);
    expect(session.recursive).toBe(true);
    expect(session.selected).toEqual(['main.rs']);
    expect(filesOnly(session)).toEqual(['app.rs', 'lib.rs', 'main.rs']);

    expect(session.back()).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.selected).toEqual([]);
  });

  it('selects directories and root-level results alike', () => {
    const session = createSession('serve1');
    session.setRecursive(true);
    session.filter('website');
    expect(session.locate('projects/website')).toBe('');
    expect(session.cwd).toBe(HOME + '/projects');
    expect(session.query).toBe('');
    expect(session.selected).toEqual(['website']);
    expect(dirsOnly(session)).toContain('website');

    expect(session.go('~')).toBe('');
    session.filter('notes');
    expect(names(session.rows)).toEqual(['notes.txt', 'projects/arke-notes']);
    expect(session.locate('notes.txt')).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.query).toBe('');
    expect(session.selected).toEqual(['notes.txt']);
    expect(session.canBack).toBe(true);
  });

  it('reveals a matching hidden item and selects it', () => {
    const session = createSession('serve1');
    session.setRecursive(true);
    session.toggleHidden();
    session.filter('.env');
    expect(session.locate('.env')).toBe('');
    expect(session.cwd).toBe(HOME);
    expect(session.query).toBe('');
    expect(session.searchingTree).toBe(false);
    expect(session.hidden).toBe(true);
    expect(session.selected).toEqual(['.env']);
    expect(names(session.rows)).toContain('.env');

    session.clear();
    session.toggleHidden();
    expect(session.hidden).toBe(false);
    expect(session.locate('.env')).toBe('');
    expect(session.hidden).toBe(true);
    expect(session.selected).toEqual(['.env']);
  });

  it('locates nested paths from the root and returns Chinese errors without side effects', () => {
    const session = createSession('serve1');
    expect(session.go('/')).toBe('');
    expect(session.locate('home/demo')).toBe('');
    expect(session.cwd).toBe('/home');
    expect(session.selected).toEqual(['demo']);

    const beforeCwd = session.cwd;
    session.setRecursive(true);
    session.filter('main.rs');
    const beforeRows = names(session.rows);
    expect(beforeRows).toEqual(['demo/projects/rfm/src/main.rs']);
    for (const bad of [
      '',
      'missing.rs',
      '../demo/README.md',
      '/home/demo/README.md',
      'demo/../README.md',
      'demo//README.md',
      'demo/nope/file.txt',
    ]) {
      expect(session.locate(bad)).not.toBe('');
    }
    expect(session.cwd).toBe(beforeCwd);
    expect(session.query).toBe('main.rs');
    expect(session.searchingTree).toBe(true);
    expect(names(session.rows)).toEqual(beforeRows);
    expect(session.selected).toEqual([]);
  });
});
