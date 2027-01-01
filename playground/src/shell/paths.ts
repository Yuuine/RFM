import { HOME } from '../model/files';

export interface Crumb {
  path: string;
  label: string;
  icon: 'home' | 'disk' | '';
}

/** 路径末段名称；主目录与根目录使用中文名称。 */
export function baseName(path: string, home: string = HOME): string {
  if (path === home) return '主目录';
  if (path === '/') return '根目录';
  const trimmed = path.replace(/\/+$/, '');
  const slash = trimmed.lastIndexOf('/');
  const name = trimmed.slice(slash + 1);
  return name === '' ? '根目录' : name;
}

/** 将当前目录与子项名称拼成绝对路径。 */
export function joinPath(cwd: string, name: string): string {
  return (cwd === '/' ? '' : cwd) + '/' + name;
}

/** 生成面包屑：主目录下从主目录起，其余从根目录起。 */
export function breadcrumbPaths(cwd: string, home: string = HOME): Crumb[] {
  const underHome = cwd === home || cwd.startsWith(home + '/');
  const first: Crumb = underHome
    ? { path: home, label: baseName(home, home), icon: 'home' }
    : { path: '/', label: baseName('/', home), icon: 'disk' };
  const crumbs: Crumb[] = [first];
  const rest = cwd.slice(first.path.length).split('/').filter(Boolean);
  for (const part of rest) {
    const parent = crumbs[crumbs.length - 1];
    if (!parent) break;
    crumbs.push({ path: joinPath(parent.path, part), label: part, icon: '' });
  }
  return crumbs;
}

/** 控制台预览用：把主目录前缀缩写为 ~。 */
export function tildePath(cwd: string, home: string = HOME): string {
  if (cwd === home) return '~';
  if (cwd.startsWith(home + '/')) return '~' + cwd.slice(home.length);
  return cwd;
}

/** 路径输入是否恰好是控制台命令关键字（cmd / powershell，可带 .exe）。 */
export function isConsoleKeyword(input: string): boolean {
  return /^(cmd|powershell)(\.exe)?$/i.test(input.trim());
}

export const CRUMB_PADDING_X = 8;
export const CRUMB_ICON_AND_GAP = 21;
export const CRUMB_SEPARATOR_WIDTH = 12;
export const CRUMB_BAR_GAP = 2;
export const BREADCRUMB_RIGHT_GAP = 12;

export interface BreadcrumbLayout {
  start: number;
  ellipsis: boolean;
  lastTruncated: boolean;
  lastTextWidth: number | null;
  lastMaxWidth: number | null;
}

export type CrumbTextMeasure = (label: string, isLast: boolean) => number;

const FULL_BREADCRUMB_LAYOUT: BreadcrumbLayout = {
  start: 0,
  ellipsis: false,
  lastTruncated: false,
  lastTextWidth: null,
  lastMaxWidth: null,
};

/** 路径栏面包屑布局：放不下时省略前缀并优先保留完整尾部层级，仅末级允许截断标签。 */
export function layoutBreadcrumbs(
  crumbs: readonly Crumb[],
  contentWidth: number,
  measure: CrumbTextMeasure,
): BreadcrumbLayout {
  if (crumbs.length === 0) return { ...FULL_BREADCRUMB_LAYOUT };
  const budget = Math.max(0, contentWidth - BREADCRUMB_RIGHT_GAP);
  const lastIndex = crumbs.length - 1;
  const fixedWidth = (crumb: Crumb): number =>
    CRUMB_PADDING_X * 2 + (crumb.icon ? CRUMB_ICON_AND_GAP : 0);
  const widths = crumbs.map((crumb, index) => {
    const textWidth = Math.max(0, measure(crumb.label, index === lastIndex));
    return fixedWidth(crumb) + textWidth;
  });
  const total = (start: number, ellipsis: boolean, ellipsisWidth: number): number => {
    const count = crumbs.length - start;
    if (count <= 0) return 0;
    const separators = ellipsis ? count : count - 1;
    const items = count + separators + (ellipsis ? 1 : 0);
    let sum = 0;
    for (let i = start; i < crumbs.length; i++) sum += widths[i] ?? 0;
    const gaps = Math.max(0, items - 1) * CRUMB_BAR_GAP;
    return sum + (ellipsis ? ellipsisWidth : 0) + separators * CRUMB_SEPARATOR_WIDTH + gaps;
  };

  if (total(0, false, 0) <= budget) return { ...FULL_BREADCRUMB_LAYOUT };

  const ellipsisWidth = CRUMB_PADDING_X * 2 + Math.max(0, measure('…', false));
  const last = crumbs[lastIndex]!;
  const lastFixed = fixedWidth(last);
  const truncatedLast = (withEllipsis: boolean): BreadcrumbLayout => {
    const chrome = withEllipsis
      ? ellipsisWidth + CRUMB_SEPARATOR_WIDTH + CRUMB_BAR_GAP * 2 + lastFixed
      : lastFixed;
    const textWidth = Math.max(0, Math.floor(budget - chrome));
    return {
      start: lastIndex,
      ellipsis: withEllipsis,
      lastTruncated: true,
      lastTextWidth: textWidth,
      lastMaxWidth: lastFixed + textWidth,
    };
  };

  if (lastIndex === 0) return truncatedLast(false);

  let start = lastIndex;
  while (start > 0) {
    const candidate = start - 1;
    if (total(candidate, true, ellipsisWidth) <= budget) start = candidate;
    else break;
  }
  if (total(start, true, ellipsisWidth) <= budget) {
    return {
      start,
      ellipsis: true,
      lastTruncated: false,
      lastTextWidth: null,
      lastMaxWidth: null,
    };
  }
  const ellipsisAndLastChrome =
    ellipsisWidth + CRUMB_SEPARATOR_WIDTH + CRUMB_BAR_GAP * 2 + lastFixed;
  return truncatedLast(budget >= ellipsisAndLastChrome);
}
