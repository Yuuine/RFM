import type { CloseIntent } from './closeGuard';

export type DialogKind =
  | 'mkdir'
  | 'touch'
  | 'rename'
  | 'delete'
  | 'upFile'
  | 'upFolder'
  | 'console'
  | 'copy'
  | 'closeConfirm'
  | 'paste';

export interface DialogOption {
  key: 'keepRunning' | 'endExisting';
  label: string;
  checked: boolean;
}

export interface CloseDialogCopy {
  intent: CloseIntent;
  title: string;
  body: string;
  note: string;
  confirmLabel: string;
}

export interface DialogInput {
  kind: DialogKind;
  server: string;
  cwd: string;
  home: string;
  /** 当前已选项名称（rename / delete / copy 使用）。 */
  names: string[];
  /** 关闭/断开/关标签确认的文案（来自 closeGuard 评估）。 */
  close?: CloseDialogCopy;
  /** 控制台预览：当前会话已保留的模拟终端数量。 */
  existingTerminals?: number;
  /** 粘贴上传确认时的虚拟剪贴板项目。 */
  pasteItems?: { name: string; dir: boolean }[];
  /** 顶部上下文行；省略时使用“server · cwd”。 */
  context?: string;
}

export interface DialogModel {
  kind: DialogKind;
  title: string;
  icon: string;
  server: string;
  cwd: string;
  /** 顶部上下文行（例如“serve1 · /home/demo”或“全部标签页 · 关闭整个应用”）。 */
  context: string;
  /** 说明文字（关闭确认正文、复制路径提示、控制台预览说明等）。 */
  description: string;
  /** 次级提示（关闭确认中的影响说明，如任务会失败、终端会中断）。 */
  warning: string;
  /** 删除确认时的项目摘要。 */
  listText: string;
  input: { initial: string; readonly: boolean } | null;
  /** 控制台预览中的当前目录（~ 缩写）。 */
  consolePath: string;
  /** 可勾选选项（控制台预览的“保持运行”等）。 */
  options: DialogOption[];
  confirmLabel: string;
  danger: boolean;
  showCancel: boolean;
}

export const CONSOLE_NOTE =
  '这是系统终端的启动预览。实际使用时将复用当前 SSH 连接，在此目录打开独立窗口。';

function joinAbs(cwd: string, name: string): string {
  return (cwd === '/' ? '' : cwd) + '/' + name;
}

function tilde(cwd: string, home: string): string {
  if (cwd === home) return '~';
  if (cwd.startsWith(home + '/')) return '~' + cwd.slice(home.length);
  return cwd;
}

function listSummary(names: string[]): string {
  const head = names.slice(0, 3).join('、');
  return names.length > 3 ? head + ' …' : head;
}

function closeIcon(intent: CloseIntent): string {
  if (intent === 'tab') return 'close';
  if (intent === 'disconnect') return 'cloud';
  return 'power';
}

/** 按对话框类型生成展示模型；纯函数，不读写状态。 */
export function buildDialog(input: DialogInput): DialogModel {
  const base = {
    kind: input.kind,
    server: input.server,
    cwd: input.cwd,
    context:
      input.context !== undefined && input.context.trim() !== ''
        ? input.context
        : `${input.server} · ${input.cwd}`,
    description: '',
    warning: '',
    listText: '',
    input: null as DialogModel['input'],
    consolePath: '',
    options: [] as DialogOption[],
    danger: false,
    showCancel: true,
  };

  switch (input.kind) {
    case 'mkdir':
      return {
        ...base,
        title: '新建文件夹',
        icon: 'folder',
        input: { initial: '新建文件夹', readonly: false },
        confirmLabel: '创建',
      };
    case 'touch':
      return {
        ...base,
        title: '新建文件',
        icon: 'file',
        input: { initial: 'untitled.txt', readonly: false },
        confirmLabel: '创建',
      };
    case 'rename':
      return {
        ...base,
        title: '重命名',
        icon: 'rename',
        input: { initial: input.names[0] ?? '', readonly: false },
        confirmLabel: '保存',
      };
    case 'delete': {
      const count = input.names.length;
      return {
        ...base,
        title: count === 1 ? '删除所选项目？' : `删除 ${count} 个项目？`,
        icon: 'trash',
        listText: listSummary(input.names),
        confirmLabel: '删除',
        danger: true,
      };
    }
    case 'upFile':
      return {
        ...base,
        title: '模拟上传文件',
        icon: 'upload',
        input: { initial: 'report.pdf', readonly: false },
        confirmLabel: '加入队列',
      };
    case 'upFolder':
      return {
        ...base,
        title: '模拟上传文件夹',
        icon: 'upload',
        input: { initial: 'assets', readonly: false },
        confirmLabel: '加入队列',
      };
    case 'console': {
      const existing = Math.max(0, Math.floor(input.existingTerminals ?? 0));
      const options: DialogOption[] = [];
      if (existing > 0) {
        options.push({
          key: 'endExisting',
          label: `结束当前会话已打开的 ${existing} 个模拟终端`,
          checked: false,
        });
      }
      options.push({
        key: 'keepRunning',
        label: '保持运行（保留独立模拟终端到会话）',
        checked: false,
      });
      return {
        ...base,
        title: '远程控制台',
        icon: 'terminal',
        description: CONSOLE_NOTE,
        consolePath: tilde(input.cwd, input.home),
        options,
        confirmLabel: '关闭',
        showCancel: false,
      };
    }
    case 'copy':
      return {
        ...base,
        title: '复制路径',
        icon: 'copy',
        description: '演示中的路径已选中，按 Ctrl+C 复制。',
        input: {
          initial: input.names.map((name) => joinAbs(input.cwd, name)).join('  '),
          readonly: true,
        },
        confirmLabel: '完成',
        showCancel: false,
      };
    case 'closeConfirm': {
      const copy = input.close ?? {
        intent: 'window' as const,
        title: '关闭窗口',
        body: '',
        note: '',
        confirmLabel: '关闭窗口',
      };
      return {
        ...base,
        title: copy.title,
        icon: closeIcon(copy.intent),
        description: copy.body,
        warning: copy.note,
        confirmLabel: copy.confirmLabel,
        showCancel: true,
      };
    }
    case 'paste': {
      const items = input.pasteItems ?? [];
      const summary = items
        .map((entry) => (entry.dir ? `${entry.name}/` : entry.name))
        .join('、');
      return {
        ...base,
        title: '粘贴上传（模拟）',
        icon: 'paste',
        description: '不会读取系统剪贴板；以下模拟项目将上传到当前目录：',
        listText: summary,
        confirmLabel: '粘贴上传',
      };
    }
  }
}
