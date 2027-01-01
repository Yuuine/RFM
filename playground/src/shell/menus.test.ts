import { describe, expect, it } from 'vitest';
import { buildMenuItems } from './menus';
import type { MenuContext, MenuItem } from './menus';

const ctx: MenuContext = {
  selectedCount: 0,
  selectedDirName: null,
  cwd: '/home/demo',
  pins: ['/home/demo/projects'],
  density: '',
  hidden: false,
  info: false,
  online: true,
  searchingTree: false,
  server: 'serve1',
  fileTab: true,
  permissionActive: false,
  reconnectActive: false,
};

function labels(items: MenuItem[]): (string | undefined)[] {
  return items.map((item) =>
    item.kind === 'section'
      ? `#${item.label ?? ''}`
      : item.kind === 'divider'
        ? '---'
        : item.label,
  );
}

function find(items: MenuItem[], action: string, value?: string): MenuItem | undefined {
  return items.find(
    (item) => item.kind === 'item' && item.action === action && (value === undefined || item.value === value),
  );
}

describe('shell menus', () => {
  it('builds new and upload menus with shortcut hints', () => {
    const items = buildMenuItems('new', ctx);
    expect(labels(items)).toEqual(['新建文件夹', '新建文件']);
    expect(find(items, 'mkdir')?.hint).toBe('Ctrl+Shift+N');

    const upload = buildMenuItems('upload', ctx);
    expect(labels(upload)).toEqual(['上传文件', '上传文件夹', '---', '粘贴上传']);
    expect(find(upload, 'upFile')?.hint).toBe('Ctrl+U');
    expect(find(upload, 'upFolder')?.hint).toBe('Ctrl+Shift+U');
    expect(find(upload, 'paste')?.hint).toBe('Ctrl+V');
  });

  it('disables writing and upload entries while offline or in cross-directory search', () => {
    const offline = buildMenuItems('blank', { ...ctx, online: false });
    expect(find(offline, 'mkdir')?.disabled).toBe(true);
    expect(find(offline, 'touch')?.disabled).toBe(true);
    expect(find(offline, 'upFile')?.disabled).toBe(true);
    expect(find(offline, 'paste')?.disabled).toBe(true);
    expect(find(offline, 'all')?.disabled).toBeUndefined();

    const tree = buildMenuItems('blank', { ...ctx, searchingTree: true });
    expect(find(tree, 'mkdir')?.disabled).toBe(true);
    expect(find(tree, 'upFolder')?.disabled).toBe(true);
    expect(find(tree, 'paste')?.disabled).toBe(true);
  });

  it('marks the current density and toggles in the view menu', () => {
    const view = buildMenuItems('view', { ...ctx, density: 'dense', hidden: true, info: true });
    expect(find(view, 'density', 'dense')?.checked).toBe(true);
    expect(find(view, 'density', '')?.checked).toBe(false);
    expect(find(view, 'density', 'air')?.checked).toBe(false);
    expect(find(view, 'hidden')?.checked).toBe(true);
    expect(find(view, 'detail')?.checked).toBe(true);
    expect(labels(view)).toEqual([
      '#列表密度',
      '紧凑',
      '标准',
      '宽松',
      '---',
      '显示隐藏文件',
      '详细信息',
    ]);
  });

  it('disables selection-dependent row actions and adapts to search results', () => {
    const none = buildMenuItems('context', ctx);
    expect(find(none, 'open')?.disabled).toBe(true);
    expect(find(none, 'download')?.disabled).toBe(true);
    expect(find(none, 'copy')?.disabled).toBe(true);
    expect(find(none, 'rename')?.disabled).toBe(true);
    expect(find(none, 'delete')?.disabled).toBe(true);
    expect(find(none, 'delete')?.danger).toBe(true);
    expect(find(none, 'delete')?.hint).toBe('Delete');

    const one = buildMenuItems('context', { ...ctx, selectedCount: 1, selectedDirName: 'rfm' });
    expect(find(one, 'open')?.disabled).toBe(false);
    expect(find(one, 'rename')?.disabled).toBe(false);
    expect(find(one, 'pin')?.label).toBe('固定到快捷访问');
    expect(find(one, 'pin')?.value).toBe('/home/demo/rfm');

    const two = buildMenuItems('context', { ...ctx, selectedCount: 2, selectedDirName: 'rfm' });
    expect(find(two, 'open')?.disabled).toBe(true);
    expect(find(two, 'rename')?.disabled).toBe(true);
    expect(find(two, 'download')?.disabled).toBe(false);
    expect(find(two, 'pin')).toBeUndefined();

    const tree = buildMenuItems('context', {
      ...ctx,
      searchingTree: true,
      selectedCount: 1,
      selectedDirName: 'rfm',
    });
    expect(find(tree, 'open')?.label).toBe('定位到所在目录');
    expect(find(tree, 'open')?.disabled).toBe(false);
    expect(find(tree, 'rename')?.disabled).toBe(true);
    expect(find(tree, 'delete')?.disabled).toBe(true);
    expect(find(tree, 'download')?.disabled).toBe(true);
    expect(find(tree, 'pin')).toBeUndefined();
  });

  it('builds blank-area menu with create, upload, select and view entries', () => {
    const blank = buildMenuItems('blank', ctx);
    expect(labels(blank)).toEqual([
      '新建文件夹',
      '新建文件',
      '---',
      '上传文件',
      '上传文件夹',
      '---',
      '粘贴上传',
      '---',
      '全选',
      '刷新',
      '---',
      '显示隐藏文件',
      '详细信息',
    ]);
    expect(find(blank, 'all')?.hint).toBe('Ctrl+A');
    expect(find(blank, 'refresh')?.hint).toBe('F5');
  });

  it('toggles pin labels for current and selected directories', () => {
    const choose = buildMenuItems('choosePin', { ...ctx, selectedCount: 1, selectedDirName: 'rfm' });
    expect(find(choose, 'pin', '')?.label).toBe('固定当前目录');
    expect(find(choose, 'pin', '/home/demo/rfm')?.label).toBe('固定所选目录');

    const pinnedChooser = buildMenuItems('choosePin', {
      ...ctx,
      cwd: '/home/demo/projects',
      selectedCount: 1,
      selectedDirName: 'rfm',
    });
    expect(find(pinnedChooser, 'pin', '')?.label).toBe('取消固定当前目录');

    const tree = buildMenuItems('choosePin', {
      ...ctx,
      searchingTree: true,
      selectedCount: 1,
      selectedDirName: 'rfm',
    });
    expect(find(tree, 'pin', '/home/demo/rfm')).toBeUndefined();
  });

  it('reflects the simulated connection state in the environment menu', () => {
    const online = buildMenuItems('env', ctx);
    expect(labels(online)).toEqual([
      '#连接模拟',
      '模拟断线',
      '模拟重名上传（冲突）',
      '#异常模拟',
      '权限不足（当前标签）',
      '自动重连（当前标签）',
      '启动恢复（配置损坏）',
      '程序错误（崩溃）',
      '---',
      '重置演示',
    ]);
    expect(find(online, 'disconnect')?.label).toBe('模拟断线');
    expect(find(online, 'disconnect')?.disabled).toBe(false);
    expect(find(online, 'conflict')?.disabled).toBe(false);
    expect(find(online, 'sim-permission')?.disabled).toBe(false);
    expect(find(online, 'sim-reconnect')?.disabled).toBe(false);
    expect(find(online, 'sim-recovery')?.disabled).toBeUndefined();
    expect(find(online, 'sim-crash')?.disabled).toBeUndefined();
    expect(find(online, 'reset')?.label).toBe('重置演示');

    const offline = buildMenuItems('env', { ...ctx, online: false });
    expect(find(offline, 'reconnect')?.label).toBe('重新连接');
    expect(find(offline, 'disconnect')).toBeUndefined();
    expect(find(offline, 'conflict')?.disabled).toBe(true);
    expect(find(offline, 'sim-reconnect')?.disabled).toBe(true);
    expect(find(offline, 'sim-permission')?.disabled).toBe(true);
  });

  it('keeps failure simulations scoped to active file tabs and reflects active scenarios', () => {
    const settings = buildMenuItems('env', { ...ctx, fileTab: false });
    expect(find(settings, 'disconnect')?.disabled).toBe(true);
    expect(find(settings, 'sim-permission')?.disabled).toBe(true);
    expect(find(settings, 'sim-reconnect')?.disabled).toBe(true);
    expect(find(settings, 'sim-recovery')?.disabled).toBeUndefined();
    expect(find(settings, 'sim-crash')?.disabled).toBeUndefined();

    const permission = buildMenuItems('env', {
      ...ctx,
      permissionActive: true,
      reconnectActive: false,
    });
    expect(find(permission, 'sim-permission')?.label).toBe('恢复目录读取');
    expect(find(permission, 'sim-permission')?.disabled).toBe(false);
    expect(find(permission, 'sim-reconnect')?.disabled).toBe(true);

    const reconnect = buildMenuItems('env', { ...ctx, online: false, reconnectActive: true });
    expect(find(reconnect, 'sim-reconnect')?.disabled).toBe(true);
    expect(find(reconnect, 'sim-permission')?.disabled).toBe(true);
  });
});
