import { describe, expect, it } from 'vitest';
import { HOME } from '../model/files';
import {
  baseName,
  breadcrumbPaths,
  isConsoleKeyword,
  joinPath,
  layoutBreadcrumbs,
  tildePath,
} from './paths';
import type { Crumb } from './paths';

describe('shell paths', () => {
  it('names the home and root directories in Chinese', () => {
    expect(baseName(HOME)).toBe('主目录');
    expect(baseName('/')).toBe('根目录');
    expect(baseName('/home/demo/projects')).toBe('projects');
    expect(baseName('/home')).toBe('home');
    expect(baseName('/home/demo/下载/')).toBe('下载');
  });

  it('joins absolute paths', () => {
    expect(joinPath('/', 'home')).toBe('/home');
    expect(joinPath('/home/demo', 'projects')).toBe('/home/demo/projects');
    expect(joinPath('/home/demo', '.env')).toBe('/home/demo/.env');
  });

  it('builds breadcrumbs from home when under the home directory', () => {
    expect(breadcrumbPaths(HOME)).toEqual([{ path: HOME, label: '主目录', icon: 'home' }]);
    expect(breadcrumbPaths(HOME + '/projects/rfm')).toEqual([
      { path: HOME, label: '主目录', icon: 'home' },
      { path: HOME + '/projects', label: 'projects', icon: '' },
      { path: HOME + '/projects/rfm', label: 'rfm', icon: '' },
    ]);
    expect(breadcrumbPaths(HOME + '/图片')).toEqual([
      { path: HOME, label: '主目录', icon: 'home' },
      { path: HOME + '/图片', label: '图片', icon: '' },
    ]);
  });

  it('builds breadcrumbs from the root for paths outside home', () => {
    expect(breadcrumbPaths('/')).toEqual([{ path: '/', label: '根目录', icon: 'disk' }]);
    expect(breadcrumbPaths('/home')).toEqual([
      { path: '/', label: '根目录', icon: 'disk' },
      { path: '/home', label: 'home', icon: '' },
    ]);
    expect(breadcrumbPaths('/home/demo2')).toEqual([
      { path: '/', label: '根目录', icon: 'disk' },
      { path: '/home', label: 'home', icon: '' },
      { path: '/home/demo2', label: 'demo2', icon: '' },
    ]);
  });

  it('abbreviates the home prefix for the console preview', () => {
    expect(tildePath(HOME)).toBe('~');
    expect(tildePath(HOME + '/projects')).toBe('~/projects');
    expect(tildePath('/home')).toBe('/home');
    expect(tildePath('/')).toBe('/');
  });

  it('recognises console keywords only as complete commands', () => {
    for (const input of ['cmd', ' CMD ', 'cmd.exe', 'PowerShell', 'powershell.exe', '\tCMD.EXE\n']) {
      expect(isConsoleKeyword(input), input).toBe(true);
    }
    for (const input of ['cm', 'c', 'cmd/', 'cmd2', 'powershell -c', 'pwsh', 'cmd .exe', '']) {
      expect(isConsoleKeyword(input), input).toBe(false);
    }
  });
});

describe('layoutBreadcrumbs', () => {
  const measure = (label: string): number => label.length * 10;
  const exportsCrumbs = breadcrumbPaths(HOME + '/penpot/exports');

  it('keeps every crumb complete when the full trail fits', () => {
    // 主目录(67) + penpot(76) + exports(86) + 2 separators(24) + 4 gaps(8) = 261.
    expect(layoutBreadcrumbs(exportsCrumbs, 273, measure)).toEqual({
      start: 0,
      ellipsis: false,
      lastTruncated: false,
      lastTextWidth: null,
      lastMaxWidth: null,
    });
    expect(layoutBreadcrumbs(exportsCrumbs, 400, measure).ellipsis).toBe(false);
  });

  it('replaces only the leading prefix with an ellipsis when the tail fits', () => {
    // At 272 the budget is 260: full 261 does not fit, ┄ + penpot + exports = 220 fits.
    const at272 = layoutBreadcrumbs(exportsCrumbs, 272, measure);
    expect(at272).toEqual({
      start: 1,
      ellipsis: true,
      lastTruncated: false,
      lastTextWidth: null,
      lastMaxWidth: null,
    });
    // Budget 220 fits exactly; 219 drops penpot and keeps ┄ + exports (128).
    expect(layoutBreadcrumbs(exportsCrumbs, 232, measure).start).toBe(1);
    const at231 = layoutBreadcrumbs(exportsCrumbs, 231, measure);
    expect(at231.start).toBe(2);
    expect(at231.ellipsis).toBe(true);
    expect(at231.lastTruncated).toBe(false);
  });

  it('truncates only the last crumb when even ┄ + last does not fit', () => {
    // At 140 budget 128 fits ┄ + exports (86 + 26 + 12 + 4); at 139 it does not.
    expect(layoutBreadcrumbs(exportsCrumbs, 140, measure).lastTruncated).toBe(false);
    const at139 = layoutBreadcrumbs(exportsCrumbs, 139, measure);
    expect(at139).toEqual({
      start: 2,
      ellipsis: true,
      lastTruncated: true,
      lastTextWidth: 69,
      lastMaxWidth: 85,
    });
    // At 70 budget 58 equals the ellipsis chrome plus the last shell.
    expect(layoutBreadcrumbs(exportsCrumbs, 70, measure)).toMatchObject({
      start: 2,
      ellipsis: true,
      lastTruncated: true,
      lastTextWidth: 0,
      lastMaxWidth: 16,
    });
    // At 69 there is no room for the ellipsis chrome; only the last shell remains.
    expect(layoutBreadcrumbs(exportsCrumbs, 69, measure)).toEqual({
      start: 2,
      ellipsis: false,
      lastTruncated: true,
      lastTextWidth: 41,
      lastMaxWidth: 57,
    });
  });

  it('truncates a single overlong crumb without adding an ellipsis', () => {
    const home = breadcrumbPaths(HOME);
    // 主目录 = 16 padding + 21 icon/gap + 30 text = 67; budget 66 at width 78.
    expect(layoutBreadcrumbs(home, 79, measure).lastTruncated).toBe(false);
    expect(layoutBreadcrumbs(home, 78, measure)).toEqual({
      start: 0,
      ellipsis: false,
      lastTruncated: true,
      lastTextWidth: 29,
      lastMaxWidth: 66,
    });

    const longDir = breadcrumbPaths(HOME + '/very-long-directory-name');
    const narrow = layoutBreadcrumbs(longDir, 200, measure);
    expect(narrow).toEqual({
      start: 1,
      ellipsis: true,
      lastTruncated: true,
      lastTextWidth: 130,
      lastMaxWidth: 146,
    });
    expect(narrow.ellipsis).toBe(true);
    expect(longDir.length).toBe(2);
  });

  it('measures the last crumb separately and omits whole leading crumbs only', () => {
    const calls: { label: string; isLast: boolean }[] = [];
    const weighted = (label: string, isLast: boolean): number => {
      calls.push({ label, isLast });
      return label.length * (isLast ? 20 : 10);
    };
    const crumbs: Crumb[] = [
      { path: HOME, label: '主目录', icon: 'home' },
      { path: HOME + '/a', label: 'a', icon: '' },
    ];
    // 主目录 67 + a (16 + 20) + separator 12 + gaps 4 = 119; budget 120 fits.
    expect(layoutBreadcrumbs(crumbs, 132, weighted).ellipsis).toBe(false);
    expect(calls).toContainEqual({ label: 'a', isLast: true });
    expect(calls).toContainEqual({ label: '主目录', isLast: false });

    const laid = layoutBreadcrumbs(exportsCrumbs, 150, measure);
    expect(laid.start).toBeGreaterThan(0);
    expect(laid.start).toBeLessThanOrEqual(exportsCrumbs.length - 1);
    expect(laid.lastMaxWidth === null || laid.lastTextWidth !== null).toBe(true);
  });

  it('returns the full empty layout for no crumbs', () => {
    expect(layoutBreadcrumbs([], 300, measure)).toEqual({
      start: 0,
      ellipsis: false,
      lastTruncated: false,
      lastTextWidth: null,
      lastMaxWidth: null,
    });
  });
});
