import { computed, reactive } from 'vue';
import {
  HOME,
  MODE_DIR,
  MODE_FILE,
  buildFileSystem,
  findNode,
  makeDir,
  makeFile,
} from './filesystem';
import type { DirNode, FsNode } from './filesystem';

export { HOME };

export type Entry = {
  name: string;
  dir: boolean;
  size: number;
  time: string;
  mode: string;
  location?: string;
  displayName?: string;
};

export type SortKey = 'name' | 'size' | 'time' | 'mode' | 'type';

export type PermissionFormat = 'numeric' | 'rwx';

export type InlineEditKind = 'mkdir' | 'touch' | 'rename';

export interface Session {
  server: string;
  cwd: string;
  pins: string[];
  query: string;
  hidden: boolean;
  recursive: boolean;
  sort: SortKey;
  desc: boolean;
  selected: string[];
  rows: Entry[];
  readonly searchingTree: boolean;
  canBack: boolean;
  canForward: boolean;
  go(path: string): string;
  back(): string;
  forward(): string;
  up(): string;
  create(name: string, dir: boolean, size?: number, path?: string): string;
  rename(oldName: string, newName: string): string;
  remove(names: string[]): string;
  exists(name: string, path?: string): boolean;
  pick(name: string, ctrl?: boolean, shift?: boolean): void;
  selectAll(): void;
  clear(): void;
  filter(query: string): void;
  setRecursive(value: boolean): void;
  locate(name: string): string;
  toggleHidden(): void;
  order(key: SortKey): void;
  pin(path?: string): void;
}

const SIZE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

export function formatSize(bytes: number): string {
  const n = typeof bytes === 'number' && Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
  const unitIndex = Math.min(4, Math.max(0, Math.floor(Math.log(n || 1) / Math.log(1024))));
  const value = Number((n / Math.pow(1024, unitIndex)).toFixed(1));
  return value + ' ' + (SIZE_UNITS[unitIndex] ?? 'B');
}

const FILE_TYPE_LABELS = new Map<string, string>([
  ['md', 'Markdown'],
  ['txt', '文本文档'],
  ['sh', 'Shell 脚本'],
  ['json', 'JSON 文件'],
  ['zip', '压缩文件'],
  ['gz', '压缩文件'],
  ['rs', 'Rust 源文件'],
  ['log', '日志文件'],
  ['png', 'PNG 图片'],
  ['jpg', 'JPEG 图片'],
  ['svg', 'SVG 图片'],
]);

export function fileType(entry: Entry): string {
  if (entry.dir) return '文件夹';
  const name = entry.displayName ?? entry.name;
  const dot = name.lastIndexOf('.');
  const ext = dot >= 0 ? name.slice(dot + 1).toLowerCase() : '';
  return FILE_TYPE_LABELS.get(ext) ?? '文件';
}

export function formatPermission(entry: Entry, format: PermissionFormat = 'numeric'): string {
  const raw = typeof entry.mode === 'string' ? entry.mode.trim() : '';
  if (!/^[0-7]{1,4}$/.test(raw)) return '—';
  const padded = raw.padStart(4, '0');
  if (format !== 'rwx') return padded;
  const bits = parseInt(padded, 8);
  const chars = [
    entry.dir ? 'd' : '-',
    bits & 0o400 ? 'r' : '-',
    bits & 0o200 ? 'w' : '-',
    bits & 0o100 ? 'x' : '-',
    bits & 0o040 ? 'r' : '-',
    bits & 0o020 ? 'w' : '-',
    bits & 0o010 ? 'x' : '-',
    bits & 0o004 ? 'r' : '-',
    bits & 0o002 ? 'w' : '-',
    bits & 0o001 ? 'x' : '-',
  ];
  if (bits & 0o4000) chars[3] = chars[3] === 'x' ? 's' : 'S';
  if (bits & 0o2000) chars[6] = chars[6] === 'x' ? 's' : 'S';
  if (bits & 0o1000) chars[9] = chars[9] === 'x' ? 't' : 'T';
  return chars.join('');
}

function naturalCharRank(ch: string): number {
  const c = ch.charCodeAt(0);
  if ((c >= 65 && c <= 90) || (c >= 97 && c <= 122)) return 0;
  if (c < 128) return 1;
  return 2;
}

// English names before Chinese names; numeric runs compare by value.
function naturalCompare(a: string, b: string): number {
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const ca = a.charAt(i);
    const cb = b.charAt(j);
    const da = ca >= '0' && ca <= '9';
    const db = cb >= '0' && cb <= '9';
    if (da && db) {
      let i2 = i;
      let j2 = j;
      while (i2 < a.length) {
        const c = a.charAt(i2);
        if (c < '0' || c > '9') break;
        i2++;
      }
      while (j2 < b.length) {
        const c = b.charAt(j2);
        if (c < '0' || c > '9') break;
        j2++;
      }
      const na = a.slice(i, i2).replace(/^0+(?=\d)/, '');
      const nb = b.slice(j, j2).replace(/^0+(?=\d)/, '');
      if (na.length !== nb.length) return na.length < nb.length ? -1 : 1;
      if (na !== nb) return na < nb ? -1 : 1;
      if (i2 - i !== j2 - j) return i2 - i < j2 - j ? -1 : 1;
      i = i2;
      j = j2;
      continue;
    }
    const ra = naturalCharRank(ca);
    const rb = naturalCharRank(cb);
    if (ra !== rb) return ra - rb;
    const la = ca.toLowerCase();
    const lb = cb.toLowerCase();
    if (la !== lb) return la < lb ? -1 : 1;
    i++;
    j++;
  }
  if (i < a.length) return 1;
  if (j < b.length) return -1;
  return 0;
}

function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.');
  if (dot <= 0 || dot === name.length - 1) return '';
  return name.slice(dot + 1).toLowerCase();
}

function compareEntries(a: Entry, b: Entry, key: SortKey, desc: boolean): number {
  if (a.dir !== b.dir) return a.dir ? -1 : 1;
  let c = 0;
  if (key === 'size') c = a.size - b.size;
  else if (key === 'time') c = a.time < b.time ? -1 : a.time > b.time ? 1 : 0;
  else if (key === 'mode') c = a.mode < b.mode ? -1 : a.mode > b.mode ? 1 : 0;
  else if (key === 'type') c = naturalCompare(extensionOf(a.name), extensionOf(b.name));
  else c = naturalCompare(a.name, b.name);
  if (c === 0 && key !== 'name') c = naturalCompare(a.name, b.name);
  if (desc) c = -c;
  return c;
}

function pad2(n: number): string {
  return n < 10 ? '0' + n : '' + n;
}

function nowStamp(): string {
  const d = new Date();
  return (
    d.getFullYear() +
    '-' +
    pad2(d.getMonth() + 1) +
    '-' +
    pad2(d.getDate()) +
    ' ' +
    pad2(d.getHours()) +
    ':' +
    pad2(d.getMinutes())
  );
}

function validateName(name: string): string {
  if (typeof name !== 'string') return '名称必须是字符串';
  if (name.length === 0) return '名称不能为空';
  if (name.trim() === '') return '名称不能全为空白';
  if (name === '.' || name === '..') return '名称不能是 . 或 ..';
  if (/[\/\\\u0000-\u001f\u007f]/.test(name)) return '名称不能包含斜杠、反斜杠或控制字符';
  if (name.length > 255) return '名称过长（最多 255 个字符）';
  return '';
}

type PathResolution = { ok: true; path: string } | { ok: false; error: string };

function normalizeAbsolute(path: string): string {
  const parts = path.split('/');
  const stack: string[] = [];
  for (const part of parts) {
    if (part === '' || part === '.') continue;
    if (part === '..') {
      stack.pop();
      continue;
    }
    stack.push(part);
  }
  return '/' + stack.join('/');
}

function resolvePath(input: string, cwd: string): PathResolution {
  if (typeof input !== 'string') return { ok: false, error: '路径必须是字符串' };
  if (input.trim() === '') return { ok: false, error: '路径不能为空' };
  let expanded: string;
  if (input === '~') {
    expanded = HOME;
  } else if (input.startsWith('~/')) {
    expanded = HOME + input.slice(1);
  } else if (input.startsWith('~')) {
    return { ok: false, error: '无法展开路径：' + input };
  } else if (input.startsWith('/')) {
    expanded = input;
  } else {
    expanded = cwd + '/' + input;
  }
  return { ok: true, path: normalizeAbsolute(expanded) };
}

function isSameOrUnder(path: string, base: string): boolean {
  if (path === base) return true;
  if (base === '/') return path.startsWith('/');
  return path.startsWith(base + '/');
}

const PROTECTED_DIRS: readonly string[] = ['/', '/home', HOME];

function isProtectedDir(absPath: string): boolean {
  return PROTECTED_DIRS.includes(absPath);
}

const SORT_KEYS: readonly SortKey[] = ['name', 'size', 'time', 'mode', 'type'];

const SEARCH_RESULT_LIMIT = 2000;

function searchEntries(base: DirNode, query: string, hidden: boolean): Entry[] {
  const needle = query.trim().toLowerCase();
  if (needle === '') return [];
  const hits: { relativeDir: string; entry: Entry }[] = [];
  const walk = (dir: DirNode, relativeDir: string): void => {
    for (const node of dir.children.values()) {
      if (!hidden && node.name.charAt(0) === '.') continue;
      const relativePath = relativeDir === '' ? node.name : relativeDir + '/' + node.name;
      if (node.name.toLowerCase().includes(needle)) {
        hits.push({
          relativeDir,
          entry: {
            name: relativePath,
            dir: node.dir,
            size: node.dir ? 0 : node.size,
            time: node.time,
            mode: node.mode,
            displayName: node.name,
            location: relativeDir === '' ? '当前目录' : relativeDir,
          },
        });
      }
      if (node.dir) walk(node, relativePath);
    }
  };
  walk(base, '');
  hits.sort((a, b) => {
    const dirA = a.relativeDir.toLowerCase();
    const dirB = b.relativeDir.toLowerCase();
    if (dirA !== dirB) return dirA < dirB ? -1 : 1;
    if (a.relativeDir !== b.relativeDir) return a.relativeDir < b.relativeDir ? -1 : 1;
    if (a.entry.dir !== b.entry.dir) return a.entry.dir ? -1 : 1;
    return naturalCompare(
      a.entry.displayName ?? a.entry.name,
      b.entry.displayName ?? b.entry.name,
    );
  });
  return hits.slice(0, SEARCH_RESULT_LIMIT).map((hit) => hit.entry);
}

export function createSession(server: string, initialPath?: string): Session {
  const root = buildFileSystem();

  const meta = reactive({
    history: [HOME] as string[],
    index: 0,
    revision: 0,
  });

  const state = reactive({
    server,
    cwd: HOME,
    pins: [
      HOME + '/projects',
      HOME + '/markdown',
      HOME + '/transfer',
      HOME + '/图片',
      HOME + '/下载',
    ] as string[],
    query: '',
    hidden: false,
    recursive: false,
    sort: 'name' as SortKey,
    desc: false,
    selected: [] as string[],
  });

  let anchor: string | null = null;

  function currentDir(): DirNode {
    const node = findNode(root, state.cwd);
    if (node && node.dir) return node;
    const home = findNode(root, HOME);
    if (home && home.dir) return home;
    return root;
  }

  function entryPath(name: string): string {
    return (state.cwd === '/' ? '' : state.cwd) + '/' + name;
  }

  function touchTree(): void {
    meta.revision += 1;
  }

  const rowsRef = computed<Entry[]>(() => {
    void meta.revision;
    const q = state.query.trim();
    if (state.recursive && q !== '') {
      return searchEntries(currentDir(), q, state.hidden);
    }
    const dir = currentDir();
    const needle = q.toLowerCase();
    const key = SORT_KEYS.includes(state.sort) ? state.sort : 'name';
    const entries: Entry[] = [];
    for (const node of dir.children.values()) {
      if (!state.hidden && node.name.charAt(0) === '.') continue;
      if (needle !== '' && node.name.toLowerCase().indexOf(needle) < 0) continue;
      entries.push({
        name: node.name,
        dir: node.dir,
        size: node.dir ? 0 : node.size,
        time: node.time,
        mode: node.mode,
      });
    }
    entries.sort((a, b) => compareEntries(a, b, key, state.desc));
    return entries;
  });

  function pruneSelectionTo(rows: Entry[]): void {
    const visible = new Set<string>();
    for (const row of rows) visible.add(row.name);
    for (let i = state.selected.length - 1; i >= 0; i--) {
      const name = state.selected[i];
      if (name === undefined || !visible.has(name)) state.selected.splice(i, 1);
    }
    if (anchor !== null && !visible.has(anchor)) anchor = null;
  }

  function resetForNavigation(): void {
    state.query = '';
    state.selected.splice(0, state.selected.length);
    anchor = null;
  }

  function rewriteHistory(oldAbs: string, newAbs: string): void {
    for (let i = 0; i < meta.history.length; i++) {
      const entry = meta.history[i];
      if (entry === undefined) continue;
      if (entry === oldAbs) meta.history[i] = newAbs;
      else if (entry.startsWith(oldAbs + '/')) {
        meta.history[i] = newAbs + entry.slice(oldAbs.length);
      }
    }
  }

  function pruneHistory(targetAbs: string): void {
    const kept: string[] = [];
    let keptIndex = 0;
    for (let i = 0; i < meta.history.length; i++) {
      const entry = meta.history[i];
      if (entry === undefined || isSameOrUnder(entry, targetAbs)) continue;
      const isCurrent = i === meta.index;
      if (kept.length > 0 && kept[kept.length - 1] === entry) {
        if (isCurrent) keptIndex = kept.length - 1;
        continue;
      }
      if (isCurrent) keptIndex = kept.length;
      kept.push(entry);
    }
    meta.history.splice(0, meta.history.length, ...kept);
    meta.index = keptIndex;
  }

  function rewritePins(oldAbs: string, newAbs: string): void {
    for (let i = 0; i < state.pins.length; i++) {
      const p = state.pins[i];
      if (p === undefined) continue;
      if (p === oldAbs) state.pins[i] = newAbs;
      else if (p.startsWith(oldAbs + '/')) state.pins[i] = newAbs + p.slice(oldAbs.length);
    }
    const seen = new Set<string>();
    for (let i = state.pins.length - 1; i >= 0; i--) {
      const p = state.pins[i];
      if (p === undefined || seen.has(p)) state.pins.splice(i, 1);
      else seen.add(p);
    }
  }

  function dropPins(targetAbs: string): void {
    for (let i = state.pins.length - 1; i >= 0; i--) {
      const p = state.pins[i];
      if (p === undefined || isSameOrUnder(p, targetAbs)) state.pins.splice(i, 1);
    }
  }

  function go(path: string): string {
    const resolved = resolvePath(path, state.cwd);
    if (!resolved.ok) return resolved.error;
    const target = resolved.path;
    const node = findNode(root, target);
    if (!node) return '目录不存在：' + target;
    if (!node.dir) return '不是目录：' + target;
    if (target !== state.cwd) {
      meta.history.splice(meta.index + 1, meta.history.length, target);
      meta.index = meta.history.length - 1;
      state.cwd = target;
    }
    resetForNavigation();
    return '';
  }

  function back(): string {
    if (meta.index <= 0) return '没有可后退的历史记录';
    meta.index -= 1;
    const target = meta.history[meta.index] ?? HOME;
    state.cwd = target;
    resetForNavigation();
    return '';
  }

  function forward(): string {
    if (meta.index >= meta.history.length - 1) return '没有可前进的历史记录';
    meta.index += 1;
    const target = meta.history[meta.index] ?? HOME;
    state.cwd = target;
    resetForNavigation();
    return '';
  }

  function up(): string {
    if (state.cwd === '/') return '已经是根目录';
    const cut = state.cwd.lastIndexOf('/');
    const parent = cut <= 0 ? '/' : state.cwd.slice(0, cut);
    return go(parent);
  }

  function create(name: string, dir: boolean, size?: number, path?: string): string {
    const nameError = validateName(name);
    if (nameError) return nameError;
    const isDir = Boolean(dir);
    let bytes = 0;
    if (!isDir) {
      if (size === undefined) {
        bytes = 0;
      } else if (typeof size !== 'number' || !Number.isFinite(size) || size < 0) {
        return '文件大小无效：' + String(size);
      } else {
        bytes = Math.floor(size);
      }
    }

    let parent: DirNode;
    if (path === undefined) {
      parent = currentDir();
    } else {
      const resolved = resolvePath(path, state.cwd);
      if (!resolved.ok) return resolved.error;
      const targetNode = findNode(root, resolved.path);
      if (!targetNode) return '目标目录不存在：' + resolved.path;
      if (!targetNode.dir) return '不是目录：' + resolved.path;
      parent = targetNode;
    }

    if (parent.children.has(name)) return '同名项已存在：' + name;
    const stamp = nowStamp();
    const node: FsNode = isDir
      ? makeDir(name, stamp, MODE_DIR)
      : makeFile(name, bytes, stamp, MODE_FILE);
    parent.children.set(name, node);
    parent.time = stamp;
    touchTree();

    if (parent === currentDir()) {
      const visibleRows = rowsRef.value;
      pruneSelectionTo(visibleRows);
      if (visibleRows.some((row) => row.name === name)) pick(name, false, false);
    }
    return '';
  }

  function rename(oldName: string, newName: string): string {
    if (typeof oldName !== 'string' || oldName === '') return '找不到要重命名的项';
    const parent = currentDir();
    const node = parent.children.get(oldName);
    if (!node) return '找不到要重命名的项：' + oldName;
    const oldAbs = entryPath(oldName);
    if (isProtectedDir(oldAbs)) return '不能重命名受保护的目录：' + oldAbs;
    const nameError = validateName(newName);
    if (nameError) return nameError;
    if (oldName === newName) return '';
    if (parent.children.has(newName)) return '同名项已存在：' + newName;

    parent.children.delete(oldName);
    node.name = newName;
    parent.children.set(newName, node);
    parent.time = nowStamp();
    const newAbs = entryPath(newName);
    if (node.dir) rewriteHistory(oldAbs, newAbs);
    rewritePins(oldAbs, newAbs);
    touchTree();

    const visibleRows = rowsRef.value;
    pruneSelectionTo(visibleRows);
    if (visibleRows.some((row) => row.name === newName)) {
      if (state.selected.length === 0) pick(newName, false, false);
      else if (!state.selected.includes(newName)) state.selected.push(newName);
    }
    return '';
  }

  function remove(names: string[]): string {
    if (!Array.isArray(names)) return '参数必须是名称数组';
    if (names.length === 0) return '';
    const parent = currentDir();
    const seen = new Set<string>();
    const unique: { name: string; node: FsNode; abs: string }[] = [];
    for (const rawName of names) {
      if (typeof rawName !== 'string' || rawName === '') return '名称必须是字符串';
      if (seen.has(rawName)) continue;
      const node = parent.children.get(rawName);
      if (!node) return '找不到项目：' + rawName;
      const abs = entryPath(rawName);
      if (isProtectedDir(abs)) return '不能删除受保护的目录：' + abs;
      seen.add(rawName);
      unique.push({ name: rawName, node, abs });
    }
    for (const item of unique) {
      parent.children.delete(item.name);
      if (item.node.dir) pruneHistory(item.abs);
      dropPins(item.abs);
    }
    parent.time = nowStamp();
    touchTree();
    pruneSelectionTo(rowsRef.value);
    return '';
  }

  function exists(name: string, path?: string): boolean {
    let dir: DirNode | null;
    if (path === undefined) {
      dir = currentDir();
    } else {
      const resolved = resolvePath(path, state.cwd);
      if (!resolved.ok) return false;
      const node = findNode(root, resolved.path);
      dir = node && node.dir ? node : null;
    }
    return dir !== null && dir.children.has(name);
  }

  function pick(name: string, ctrl = false, shift = false): void {
    const rows = rowsRef.value;
    let target = -1;
    let anchorIndex = -1;
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      if (!row) continue;
      if (row.name === name) target = i;
      if (anchor !== null && row.name === anchor) anchorIndex = i;
    }
    if (target < 0) return;

    if (shift) {
      if (anchorIndex < 0) {
        if (!ctrl) state.selected.splice(0, state.selected.length);
        if (!state.selected.includes(name)) state.selected.push(name);
        anchor = name;
        return;
      }
      const lo = Math.min(anchorIndex, target);
      const hi = Math.max(anchorIndex, target);
      if (!ctrl) state.selected.splice(0, state.selected.length);
      for (let i = lo; i <= hi; i++) {
        const row = rows[i];
        if (row && !state.selected.includes(row.name)) state.selected.push(row.name);
      }
      return;
    }

    if (ctrl) {
      const at = state.selected.indexOf(name);
      if (at >= 0) state.selected.splice(at, 1);
      else state.selected.push(name);
      anchor = name;
      return;
    }

    state.selected.splice(0, state.selected.length, name);
    anchor = name;
  }

  function selectAll(): void {
    anchor = null;
    const names = rowsRef.value.map((row) => row.name);
    state.selected.splice(0, state.selected.length, ...names);
  }

  function clear(): void {
    state.selected.splice(0, state.selected.length);
    anchor = null;
  }

  function filter(query: string): void {
    state.query = query;
    pruneSelectionTo(rowsRef.value);
  }

  function setRecursive(value: boolean): void {
    state.recursive = Boolean(value);
    pruneSelectionTo(rowsRef.value);
  }

  function locate(name: string): string {
    if (typeof name !== 'string' || name === '') return '找不到项目：' + String(name);
    if (name.startsWith('/') || name.startsWith('~')) return '找不到项目：' + name;
    const segments = name.split('/');
    for (const segment of segments) {
      if (segment === '' || segment === '.' || segment === '..') {
        return '找不到项目：' + name;
      }
    }
    const targetAbs = normalizeAbsolute(state.cwd + '/' + name);
    const cut = targetAbs.lastIndexOf('/');
    const parentAbs = cut <= 0 ? '/' : targetAbs.slice(0, cut);
    const baseName = cut <= 0 ? targetAbs.slice(1) : targetAbs.slice(cut + 1);
    const node = findNode(root, targetAbs);
    if (!node || baseName === '') return '找不到项目：' + name;
    const parentNode = findNode(root, parentAbs);
    if (!parentNode || !parentNode.dir) return '找不到项目：' + name;
    const navigationError = go(parentAbs);
    if (navigationError) return navigationError;
    if (baseName.charAt(0) === '.' && !state.hidden) state.hidden = true;
    const visibleRows = rowsRef.value;
    if (!visibleRows.some((row) => row.name === baseName)) return '找不到项目：' + name;
    pick(baseName, false, false);
    return '';
  }

  function toggleHidden(): void {
    state.hidden = !state.hidden;
    pruneSelectionTo(rowsRef.value);
  }

  function order(key: SortKey): void {
    if (!SORT_KEYS.includes(key)) return;
    if (state.sort === key) {
      state.desc = !state.desc;
    } else {
      state.sort = key;
      state.desc = false;
    }
  }

  function pin(path?: string): void {
    let target: string;
    if (typeof path !== 'string' || path.trim() === '') {
      target = state.cwd;
    } else {
      const resolved = resolvePath(path, state.cwd);
      if (!resolved.ok) return;
      target = resolved.path;
    }
    const index = state.pins.indexOf(target);
    if (index >= 0) state.pins.splice(index, 1);
    else state.pins.push(target);
  }

  const session: Session = reactive({
    get server(): string {
      return state.server;
    },
    set server(value: string) {
      state.server = value;
    },
    get cwd(): string {
      return state.cwd;
    },
    set cwd(value: string) {
      state.cwd = value;
    },
    get pins(): string[] {
      return state.pins;
    },
    set pins(value: string[]) {
      state.pins = value;
    },
    get query(): string {
      return state.query;
    },
    set query(value: string) {
      state.query = value;
    },
    get hidden(): boolean {
      return state.hidden;
    },
    set hidden(value: boolean) {
      state.hidden = value;
    },
    get recursive(): boolean {
      return state.recursive;
    },
    set recursive(value: boolean) {
      setRecursive(value);
    },
    get sort(): SortKey {
      return state.sort;
    },
    set sort(value: SortKey) {
      state.sort = value;
    },
    get desc(): boolean {
      return state.desc;
    },
    set desc(value: boolean) {
      state.desc = value;
    },
    get selected(): string[] {
      return state.selected;
    },
    set selected(value: string[]) {
      state.selected = value;
    },
    get rows(): Entry[] {
      return rowsRef.value;
    },
    get searchingTree(): boolean {
      return state.recursive && state.query.trim() !== '';
    },
    get canBack(): boolean {
      return meta.index > 0;
    },
    get canForward(): boolean {
      return meta.index < meta.history.length - 1;
    },
    go,
    back,
    forward,
    up,
    create,
    rename,
    remove,
    exists,
    pick,
    selectAll,
    clear,
    filter,
    setRecursive,
    locate,
    toggleHidden,
    order,
    pin,
  });

  if (initialPath !== undefined) go(initialPath);
  return session;
}
