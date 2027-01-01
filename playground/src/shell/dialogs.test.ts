import { describe, expect, it } from 'vitest';
import { CONSOLE_NOTE, buildDialog } from './dialogs';

const base = { server: 'serve1', cwd: '/home/demo/projects', home: '/home/demo' };

describe('shell dialogs', () => {
  it('builds create and rename form dialogs with initial values', () => {
    const mkdir = buildDialog({ ...base, kind: 'mkdir', names: [] });
    expect(mkdir.title).toBe('新建文件夹');
    expect(mkdir.icon).toBe('folder');
    expect(mkdir.input).toEqual({ initial: '新建文件夹', readonly: false });
    expect(mkdir.confirmLabel).toBe('创建');
    expect(mkdir.danger).toBe(false);
    expect(mkdir.showCancel).toBe(true);

    const touch = buildDialog({ ...base, kind: 'touch', names: [] });
    expect(touch.title).toBe('新建文件');
    expect(touch.input?.initial).toBe('untitled.txt');

    const rename = buildDialog({ ...base, kind: 'rename', names: ['rfm'] });
    expect(rename.title).toBe('重命名');
    expect(rename.input).toEqual({ initial: 'rfm', readonly: false });
    expect(rename.confirmLabel).toBe('保存');
  });

  it('summarises delete confirmations', () => {
    const one = buildDialog({ ...base, kind: 'delete', names: ['README.md'] });
    expect(one.title).toBe('删除所选项目？');
    expect(one.confirmLabel).toBe('删除');
    expect(one.danger).toBe(true);
    expect(one.input).toBeNull();
    expect(one.listText).toBe('README.md');

    const many = buildDialog({ ...base, kind: 'delete', names: ['a', 'b', 'c', 'd'] });
    expect(many.title).toBe('删除 4 个项目？');
    expect(many.listText).toBe('a、b、c …');
  });

  it('builds simulated upload dialogs', () => {
    const file = buildDialog({ ...base, kind: 'upFile', names: [] });
    expect(file.title).toBe('模拟上传文件');
    expect(file.input).toEqual({ initial: 'report.pdf', readonly: false });
    expect(file.confirmLabel).toBe('加入队列');

    const folder = buildDialog({ ...base, kind: 'upFolder', names: [] });
    expect(folder.title).toBe('模拟上传文件夹');
    expect(folder.input?.initial).toBe('assets');
  });

  it('builds the console preview for the target session directory', () => {
    const consoleDialog = buildDialog({ ...base, kind: 'console', names: [] });
    expect(consoleDialog.title).toBe('远程控制台');
    expect(consoleDialog.icon).toBe('terminal');
    expect(consoleDialog.consolePath).toBe('~/projects');
    expect(consoleDialog.description).toBe(CONSOLE_NOTE);
    expect(consoleDialog.confirmLabel).toBe('关闭');
    expect(consoleDialog.showCancel).toBe(false);
    expect(consoleDialog.input).toBeNull();

    const rootConsole = buildDialog({ ...base, kind: 'console', cwd: '/', names: [] });
    expect(rootConsole.consolePath).toBe('/');
  });

  it('builds the copy-path dialog with read-only absolute paths', () => {
    const copy = buildDialog({ ...base, kind: 'copy', names: ['rfm', 'docs'] });
    expect(copy.title).toBe('复制路径');
    expect(copy.input?.readonly).toBe(true);
    expect(copy.input?.initial).toBe('/home/demo/projects/rfm  /home/demo/projects/docs');
    expect(copy.description).toContain('Ctrl+C');
    expect(copy.confirmLabel).toBe('完成');
    expect(copy.showCancel).toBe(false);

    const rootCopy = buildDialog({ ...base, kind: 'copy', cwd: '/', names: ['etc', 'home'] });
    expect(rootCopy.input?.initial).toBe('/etc  /home');
  });

  it('offers keep-running and end-existing options in the console preview', () => {
    const fresh = buildDialog({ ...base, kind: 'console', names: [] });
    expect(fresh.options).toEqual([
      { key: 'keepRunning', label: '保持运行（保留独立模拟终端到会话）', checked: false },
    ]);

    const existing = buildDialog({ ...base, kind: 'console', names: [], existingTerminals: 2 });
    expect(existing.options.map((o) => o.key)).toEqual(['endExisting', 'keepRunning']);
    expect(existing.options[0]?.label).toContain('2 个模拟终端');
    expect(existing.options[0]?.checked).toBe(false);
  });

  it('builds close confirmation dialogs from closeGuard copy with default cancel', () => {
    const windowClose = buildDialog({
      ...base,
      kind: 'closeConfirm',
      names: [],
      close: {
        intent: 'window',
        title: '关闭窗口',
        body: '有 1 个传输正在进行，关闭窗口将停止它们（临时文件会保留）。',
        note: '等待重连的任务也会停止并标记为失败。',
        confirmLabel: '关闭窗口',
      },
    });
    expect(windowClose.title).toBe('关闭窗口');
    expect(windowClose.icon).toBe('power');
    expect(windowClose.description).toContain('1 个传输正在进行');
    expect(windowClose.warning).toContain('等待重连');
    expect(windowClose.confirmLabel).toBe('关闭窗口');
    expect(windowClose.showCancel).toBe(true);
    expect(windowClose.danger).toBe(false);
    expect(windowClose.input).toBeNull();
    expect(windowClose.context).toBe('serve1 · /home/demo/projects');

    const tabClose = buildDialog({
      ...base,
      kind: 'closeConfirm',
      names: [],
      context: 'serve1 · /home/demo',
      close: {
        intent: 'tab',
        title: '关闭标签页',
        body: '标签页「serve1」有 1 个终端正在运行，关闭标签页将结束这些终端。',
        note: '',
        confirmLabel: '关闭标签页',
      },
    });
    expect(tabClose.icon).toBe('close');
    expect(tabClose.title).toBe('关闭标签页');
    expect(tabClose.context).toBe('serve1 · /home/demo');

    const appClose = buildDialog({
      ...base,
      kind: 'closeConfirm',
      names: [],
      context: '全部标签页 · 关闭整个应用',
      close: {
        intent: 'window',
        title: '关闭窗口',
        body: '',
        note: '',
        confirmLabel: '关闭窗口',
      },
    });
    expect(appClose.context).toBe('全部标签页 · 关闭整个应用');

    const disconnect = buildDialog({
      ...base,
      kind: 'closeConfirm',
      names: [],
      close: {
        intent: 'disconnect',
        title: '断开连接',
        body: '',
        note: '',
        confirmLabel: '断开',
      },
    });
    expect(disconnect.icon).toBe('cloud');
    expect(disconnect.confirmLabel).toBe('断开');
  });

  it('builds paste upload confirmation without reading the clipboard', () => {
    const paste = buildDialog({
      ...base,
      kind: 'paste',
      names: [],
      pasteItems: [
        { name: '说明文档.txt', dir: false },
        { name: 'assets', dir: true },
      ],
    });
    expect(paste.title).toBe('粘贴上传（模拟）');
    expect(paste.icon).toBe('paste');
    expect(paste.description).toContain('不会读取系统剪贴板');
    expect(paste.listText).toBe('说明文档.txt、assets/');
    expect(paste.confirmLabel).toBe('粘贴上传');
    expect(paste.showCancel).toBe(true);
    expect(paste.input).toBeNull();
  });

  it('uses the default server and cwd context when no override is provided', () => {
    const mkdir = buildDialog({ ...base, kind: 'mkdir', names: [] });
    expect(mkdir.context).toBe('serve1 · /home/demo/projects');
    const overridden = buildDialog({
      ...base,
      kind: 'delete',
      names: ['README.md'],
      context: '全部标签页 · 关闭整个应用',
    });
    expect(overridden.context).toBe('全部标签页 · 关闭整个应用');
  });
});
