import type { SortKey } from '../../model/files';

export type TableColumnKey = 'name' | 'location' | 'size' | 'time' | 'mode' | 'type';

export type ResizableColumnKey = 'name' | 'size' | 'time' | 'mode' | 'type';

export interface ColumnWidths {
  name: number;
  size: number;
  time: number;
  mode: number;
  type: number;
}

export const DEFAULT_COLUMN_WIDTHS: ColumnWidths = {
  name: 400,
  size: 92,
  time: 136,
  mode: 108,
  type: 88,
};

export const ACTION_COLUMN_WIDTH = 32;
export const MIN_COLUMN_WIDTH = 56;
export const MAX_COLUMN_WIDTH = 480;
export const MIN_NAME_COLUMN_WIDTH = 120;
export const MAX_NAME_COLUMN_WIDTH = 720;

export interface TableColumn {
  key: TableColumnKey;
  label: string;
  sortKey: SortKey | null;
  align: 'left' | 'right';
  resizable: boolean;
}

export interface TableLayoutInput {
  width: number;
  showPermission: boolean;
  searchingTree: boolean;
  widths: ColumnWidths;
  nameFixed: boolean;
}

export interface TableLayout {
  search: boolean;
  columns: TableColumn[];
  gridTemplateColumns: string;
}

const COLUMN_LABELS: Record<TableColumnKey, string> = {
  name: '名称',
  location: '位置',
  size: '大小',
  time: '修改时间',
  mode: '权限',
  type: '类型',
};

function column(
  key: TableColumnKey,
  sortKey: SortKey | null,
  resizable: boolean,
): TableColumn {
  return {
    key,
    label: COLUMN_LABELS[key],
    sortKey,
    align: key === 'size' ? 'right' : 'left',
    resizable,
  };
}

function px(value: number): string {
  return `${Math.round(value)}px`;
}

export function clampColumnWidth(key: ResizableColumnKey, value: number): number {
  const min = key === 'name' ? MIN_NAME_COLUMN_WIDTH : MIN_COLUMN_WIDTH;
  const max = key === 'name' ? MAX_NAME_COLUMN_WIDTH : MAX_COLUMN_WIDTH;
  if (!Number.isFinite(value)) return min;
  return Math.round(Math.min(max, Math.max(min, value)));
}

export function computeTableLayout(input: TableLayoutInput): TableLayout {
  const { width, showPermission, searchingTree, widths, nameFixed } = input;
  const measured = width > 0;

  if (searchingTree) {
    const showLocation = !measured || width > 420;
    const showTime = !measured || width > 585;
    const columns: TableColumn[] = [column('name', null, false)];
    if (showLocation) columns.push(column('location', null, false));
    if (showTime) columns.push(column('time', null, true));
    columns.push(column('size', null, true));
    const tracks: string[] = ['minmax(0, 1fr)'];
    if (showLocation) tracks.push('minmax(0, 1fr)');
    if (showTime) tracks.push(px(widths.time));
    tracks.push(px(widths.size));
    tracks.push(`${ACTION_COLUMN_WIDTH}px`);
    return { search: true, columns, gridTemplateColumns: tracks.join(' ') };
  }

  const showTime = !measured || width > 460;
  const showMode = showPermission && (!measured || width > 585);
  const showType = !measured || width > 745;
  const columns: TableColumn[] = [column('name', 'name', true), column('size', 'size', true)];
  if (showTime) columns.push(column('time', 'time', true));
  if (showMode) columns.push(column('mode', 'mode', true));
  if (showType) columns.push(column('type', 'type', true));

  const fixedName = nameFixed && (!measured || width > 585);
  const tracks: string[] = [fixedName ? px(widths.name) : 'minmax(0, 1fr)', px(widths.size)];
  if (showTime) tracks.push(px(widths.time));
  if (showMode) tracks.push(px(widths.mode));
  if (showType) tracks.push(px(widths.type));
  tracks.push(`${ACTION_COLUMN_WIDTH}px`);
  return { search: false, columns, gridTemplateColumns: tracks.join(' ') };
}
