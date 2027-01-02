export type ShellShortcut =
  | 'search'
  | 'address'
  | 'back'
  | 'forward'
  | 'up'
  | 'all'
  | 'mkdir'
  | 'copy'
  | 'download'
  | 'jobs'
  | 'upload'
  | 'uploadFolder'
  | 'paste'
  | 'refresh'
  | 'rename'
  | 'delete'
  | 'prev'
  | 'next'
  | 'open';

export interface ShortcutInput {
  key: string;
  ctrlKey?: boolean;
  altKey?: boolean;
  shiftKey?: boolean;
  metaKey?: boolean;
}

/**
 * 非输入框快捷键映射（修饰键精确匹配）。
 * Escape 与表格输入框内的按键由 App 单独处理，不在此映射。
 */
export function mapShellShortcut(event: ShortcutInput): ShellShortcut | null {
  const ctrl = event.ctrlKey === true;
  const alt = event.altKey === true;
  const shift = event.shiftKey === true;
  const meta = event.metaKey === true;
  const key = event.key;
  const lower = key.length === 1 ? key.toLowerCase() : key;

  const plain = !ctrl && !alt && !shift && !meta;
  const ctrlOnly = ctrl && !alt && !shift && !meta;
  const ctrlShift = ctrl && shift && !alt && !meta;
  const altOnly = alt && !ctrl && !shift && !meta;

  if (plain) {
    if (key === 'F5') return 'refresh';
    if (key === 'F2') return 'rename';
    if (key === 'Delete') return 'delete';
    if (key === 'ArrowUp') return 'prev';
    if (key === 'ArrowDown') return 'next';
    if (key === 'Enter') return 'open';
    if (key === 'Backspace') return 'back';
    return null;
  }
  if (ctrlOnly) {
    if (lower === 'f') return 'search';
    if (lower === 'l') return 'address';
    if (lower === 'a') return 'all';
    if (lower === 'd') return 'download';
    if (lower === 'j') return 'jobs';
    if (lower === 'u') return 'upload';
    if (lower === 'v') return 'paste';
    return null;
  }
  if (ctrlShift) {
    if (lower === 'n') return 'mkdir';
    if (lower === 'c') return 'copy';
    if (lower === 'u') return 'uploadFolder';
    return null;
  }
  if (altOnly) {
    if (lower === 'd') return 'address';
    if (key === 'ArrowLeft') return 'back';
    if (key === 'ArrowRight') return 'forward';
    if (key === 'ArrowUp') return 'up';
    return null;
  }
  return null;
}
