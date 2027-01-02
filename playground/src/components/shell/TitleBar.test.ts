import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { describe, expect, it } from 'vitest';
import TitleBar from './TitleBar.vue';

interface TabView {
  key: number;
  kind: 'file' | 'settings' | 'connections';
  server: string;
  cwd: string;
  online: boolean;
}

const tabs: TabView[] = [
  { key: 1, kind: 'file', server: 'serve1', cwd: '/home/demo', online: true },
  { key: 2, kind: 'file', server: 'dev-box', cwd: '/srv/demo', online: true },
  { key: 3, kind: 'file', server: 'old-box', cwd: '/', online: false },
  { key: 4, kind: 'settings', server: '', cwd: '', online: false },
];

async function render(activeKey: number, items: TabView[] = tabs): Promise<string> {
  const app = createSSRApp(TitleBar, { tabs: items, activeKey, maximized: false });
  return renderToString(app);
}

function count(html: string, pattern: RegExp): number {
  return html.match(pattern)?.length ?? 0;
}

function brandOf(html: string): string {
  const start = html.indexOf('class="brand"');
  const end = html.indexOf('class="head"');
  return start >= 0 && end > start ? html.slice(start, end) : '';
}

function headOf(html: string): string {
  const start = html.indexOf('class="head"');
  return start >= 0 ? html.slice(start) : '';
}

describe('TitleBar two-column layout', () => {
  it('keeps logo, brand name and settings gear in the left brand cell', async () => {
    const html = await render(1);
    const brand = brandOf(html);
    expect(brand).toContain('logo-wrap');
    expect(brand).toContain('brand-name');
    expect(brand).toContain('RFM');
    expect(brand).toContain('aria-label="设置"');
    expect(brand).toContain('data-side-toggle');
  });

  it('renders only minimize, maximize and close in the right window controls', async () => {
    const html = await render(1);
    const head = headOf(html);
    const controls = head.slice(head.indexOf('class="window-controls"'));
    expect(controls).not.toContain('aria-label="设置"');
    expect(count(controls, /class="sbtn is-icon wbtn/g)).toBe(3);
    expect(controls).toContain('aria-label="最小化"');
    expect(controls).toContain('aria-label="最大化"');
    expect(controls).toContain('aria-label="关闭"');
  });

  it('keeps tabs, the add button and controls inside the right header in order', async () => {
    const html = await render(1);
    const head = headOf(html);
    const tabsAt = head.indexOf('class="tabs-scroll"');
    const addAt = head.indexOf('class="sbtn is-icon addtab"');
    const controlsAt = head.indexOf('class="window-controls"');
    expect(tabsAt).toBeGreaterThanOrEqual(0);
    expect(addAt).toBeGreaterThan(tabsAt);
    expect(controlsAt).toBeGreaterThan(addAt);
    expect(count(head, /class="(?:active )?tab"/g)).toBe(tabs.length);
    expect(head).toContain('serve1');
    expect(head).toContain('dev-box');
    expect(head).toContain('old-box');
    expect(head).toContain('设置');
  });

  it('shows a connection dot on every file tab, including inactive online tabs', async () => {
    const html = await render(1);
    const head = headOf(html);
    expect(count(head, /class="(?:offline )?dot"/g)).toBe(3);
    expect(count(head, /class="offline dot"/g)).toBe(1);
    const settingsOnly = await render(4, [tabs[3]!]);
    expect(count(settingsOnly, /class="(?:offline )?dot"/g)).toBe(0);
  });

  it('hides the sidebar toggle on the settings tab but keeps the gear', async () => {
    const html = await render(4);
    const brand = brandOf(html);
    expect(brand).not.toContain('data-side-toggle');
    expect(brand).toContain('aria-label="设置"');
    expect(headOf(html)).toContain('class="active tab"');
  });
});
