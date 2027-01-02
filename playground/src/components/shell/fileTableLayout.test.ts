import { describe, expect, it } from 'vitest';
import {
  DEFAULT_COLUMN_WIDTHS,
  clampColumnWidth,
  computeTableLayout,
} from './fileTableLayout';
import type { ColumnWidths } from './fileTableLayout';

const widths: ColumnWidths = { ...DEFAULT_COLUMN_WIDTHS };

function keys(input: Parameters<typeof computeTableLayout>[0]): string[] {
  return computeTableLayout(input).columns.map((column) => column.key);
}

describe('computeTableLayout', () => {
  it('lays out the native five columns on desktop', () => {
    const layout = computeTableLayout({
      width: 900,
      showPermission: true,
      searchingTree: false,
      widths,
      nameFixed: false,
    });
    expect(layout.search).toBe(false);
    expect(keys({ width: 900, showPermission: true, searchingTree: false, widths, nameFixed: false })).toEqual([
      'name',
      'size',
      'time',
      'mode',
      'type',
    ]);
    expect(layout.columns.map((column) => column.label)).toEqual([
      '名称',
      '大小',
      '修改时间',
      '权限',
      '类型',
    ]);
    expect(layout.columns.map((column) => column.sortKey)).toEqual([
      'name',
      'size',
      'time',
      'mode',
      'type',
    ]);
    expect(layout.columns.find((column) => column.key === 'size')?.align).toBe('right');
    expect(layout.gridTemplateColumns).toBe('minmax(0, 1fr) 92px 136px 108px 88px 32px');
  });

  it('removes the permission column when showPermission is false', () => {
    const layout = computeTableLayout({
      width: 900,
      showPermission: false,
      searchingTree: false,
      widths,
      nameFixed: false,
    });
    expect(layout.columns.map((column) => column.key)).toEqual(['name', 'size', 'time', 'type']);
    expect(layout.gridTemplateColumns).toBe('minmax(0, 1fr) 92px 136px 88px 32px');
  });

  it('hides secondary columns progressively on narrower containers', () => {
    const base = { showPermission: true, searchingTree: false, widths, nameFixed: false };
    expect(keys({ ...base, width: 800 })).toEqual(['name', 'size', 'time', 'mode', 'type']);
    expect(keys({ ...base, width: 745 })).toEqual(['name', 'size', 'time', 'mode']);
    expect(keys({ ...base, width: 700 })).toEqual(['name', 'size', 'time', 'mode']);
    expect(keys({ ...base, width: 585 })).toEqual(['name', 'size', 'time']);
    expect(keys({ ...base, width: 500 })).toEqual(['name', 'size', 'time']);
    expect(keys({ ...base, width: 460 })).toEqual(['name', 'size']);
    expect(keys({ ...base, width: 320 })).toEqual(['name', 'size']);
    expect(computeTableLayout({ ...base, width: 320 }).gridTemplateColumns).toBe(
      'minmax(0, 1fr) 92px 32px',
    );
  });

  it('keeps the type column on wide containers when permission is disabled', () => {
    expect(
      keys({
        width: 700,
        showPermission: false,
        searchingTree: false,
        widths,
        nameFixed: false,
      }),
    ).toEqual(['name', 'size', 'time']);
    expect(
      keys({
        width: 800,
        showPermission: false,
        searchingTree: false,
        widths,
        nameFixed: false,
      }),
    ).toEqual(['name', 'size', 'time', 'type']);
  });

  it('uses the four search result columns with non-sortable headers', () => {
    const base = { showPermission: true, searchingTree: true, widths, nameFixed: false };
    const layout = computeTableLayout({ ...base, width: 900 });
    expect(layout.search).toBe(true);
    expect(layout.columns.map((column) => column.key)).toEqual([
      'name',
      'location',
      'time',
      'size',
    ]);
    expect(layout.columns.map((column) => column.label)).toEqual([
      '名称',
      '位置',
      '修改时间',
      '大小',
    ]);
    expect(layout.columns.every((column) => column.sortKey === null)).toBe(true);
    expect(layout.columns.map((column) => column.resizable)).toEqual([false, false, true, true]);
    expect(layout.gridTemplateColumns).toBe(
      'minmax(0, 1fr) minmax(0, 1fr) 136px 92px 32px',
    );
  });

  it('collapses search columns on narrow containers and ignores permission settings', () => {
    expect(keys({ width: 500, showPermission: true, searchingTree: true, widths, nameFixed: false })).toEqual(
      ['name', 'location', 'size'],
    );
    expect(keys({ width: 420, showPermission: true, searchingTree: true, widths, nameFixed: false })).toEqual(
      ['name', 'size'],
    );
    expect(keys({ width: 320, showPermission: false, searchingTree: true, widths, nameFixed: false })).toEqual(
      ['name', 'size'],
    );
    expect(
      computeTableLayout({
        width: 320,
        showPermission: false,
        searchingTree: true,
        widths,
        nameFixed: false,
      }).gridTemplateColumns,
    ).toBe('minmax(0, 1fr) 92px 32px');
  });

  it('uses custom pixel widths when resized and falls back to flexible name at narrow widths', () => {
    const custom: ColumnWidths = { name: 310, size: 110, time: 150, mode: 96, type: 104 };
    expect(
      computeTableLayout({
        width: 1000,
        showPermission: true,
        searchingTree: false,
        widths: custom,
        nameFixed: true,
      }).gridTemplateColumns,
    ).toBe('310px 110px 150px 96px 104px 32px');
    expect(
      computeTableLayout({
        width: 520,
        showPermission: true,
        searchingTree: false,
        widths: custom,
        nameFixed: true,
      }),
    ).toMatchObject({
      columns: [{ key: 'name' }, { key: 'size' }, { key: 'time' }],
      gridTemplateColumns: 'minmax(0, 1fr) 110px 150px 32px',
    });
    expect(
      computeTableLayout({
        width: 0,
        showPermission: true,
        searchingTree: false,
        widths: custom,
        nameFixed: true,
      }).gridTemplateColumns,
    ).toBe('310px 110px 150px 96px 104px 32px');
  });
});

describe('clampColumnWidth', () => {
  it('clamps and rounds column widths', () => {
    expect(clampColumnWidth('name', 40)).toBe(120);
    expect(clampColumnWidth('name', 800)).toBe(720);
    expect(clampColumnWidth('name', 300.6)).toBe(301);
    expect(clampColumnWidth('size', 10)).toBe(56);
    expect(clampColumnWidth('size', 600)).toBe(480);
    expect(clampColumnWidth('time', 140.4)).toBe(140);
    expect(clampColumnWidth('mode', Number.NaN)).toBe(56);
    expect(clampColumnWidth('type', Number.POSITIVE_INFINITY)).toBe(56);
  });
});
