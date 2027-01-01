import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { describe, expect, it } from 'vitest';
import StatusBar from './StatusBar.vue';

type PageKind = 'file' | 'settings' | 'connections';

const baseProps = {
  online: true,
  query: '',
  visibleCount: 3,
  selectedCount: 0,
  selectedSize: 0,
  unfinishedJobs: 0,
  jobSummary: '',
  panel: null as 'jobs' | 'logs' | null,
};

async function render(
  pageKind: PageKind,
  overrides: Partial<typeof baseProps> = {},
): Promise<string> {
  const app = createSSRApp(StatusBar, { ...baseProps, ...overrides, pageKind });
  return renderToString(app);
}

function classTokens(html: string): string[] {
  return [...html.matchAll(/class="([^"]*)"/g)].flatMap((match) => match[1]!.split(/\s+/));
}

describe('StatusBar connection placement', () => {
  it('puts the existing connection group inside the left rail on file pages', async () => {
    const html = await render('file');
    expect(html).toContain('class="statusbar with-rail"');
    const railTag = html.match(/<div[^>]*class="side-rail"[^>]*>/)?.[0] ?? '';
    expect(railTag).toContain('class="side-rail"');
    expect(railTag).not.toContain('aria-hidden');

    const railIndex = html.indexOf('side-rail');
    const whoIndex = html.indexOf('class="who"');
    const envIndex = html.indexOf('env-badge');
    expect(railIndex).toBeGreaterThanOrEqual(0);
    expect(whoIndex).toBeGreaterThan(railIndex);
    expect(envIndex).toBeGreaterThan(whoIndex);
    expect(classTokens(html).filter((token) => token === 'who')).toHaveLength(1);

    expect(html).toContain('已连接');
    expect(html).toContain('SFTP · 18 ms');
    expect(html).toContain('模拟环境');
    expect(html).toContain('3 项');
  });

  it('starts the right-hand content with 模拟环境 followed by counts without extra dividers', async () => {
    const html = await render('file', { selectedCount: 2, selectedSize: 2048 });
    const envIndex = html.indexOf('env-badge');
    const envButtonEnd = html.indexOf('</button>', envIndex);
    const statIndex = html.indexOf('class="stat-text"');
    const countIndex = html.indexOf('class="count"');
    expect(envButtonEnd).toBeGreaterThan(envIndex);
    expect(statIndex).toBeGreaterThan(envButtonEnd);
    expect(countIndex).toBeGreaterThan(statIndex);
    expect(html.slice(envButtonEnd, statIndex)).not.toContain('class="split"');
    expect(html).toContain('3 项');
    expect(html).toContain('已选 2 项');
    expect(html).toContain('2 KB');
    expect(html.slice(statIndex, countIndex)).toContain('countsep');
  });

  it('renders the offline state with a reconnect button inside the rail and no ping', async () => {
    const html = await render('file', { online: false });
    expect(html).toContain('side-rail');
    expect(classTokens(html).filter((token) => token === 'who')).toHaveLength(1);
    expect(classTokens(html)).toContain('off');
    expect(html).toContain('已断开');
    expect(html).toContain('reconnect');
    expect(html).toContain('重连');
    expect(html).not.toContain('SFTP · 18 ms');
  });

  it('omits the rail, connection state, file counts and selection on settings and connections pages', async () => {
    for (const kind of ['settings', 'connections'] as const) {
      const html = await render(kind, {
        online: false,
        query: 'pro',
        visibleCount: 12,
        selectedCount: 2,
        selectedSize: 2048,
        jobSummary: '下载 assets.tar.gz',
      });
      expect(html).not.toContain('with-rail');
      expect(html).not.toContain('side-rail');
      expect(html).not.toContain('class="who');
      expect(html).not.toContain('已连接');
      expect(html).not.toContain('已断开');
      expect(html).not.toContain('SFTP');
      expect(html).not.toContain('重连');
      expect(html).not.toContain('stat-text');
      expect(html).not.toContain('找到');
      expect(html).not.toContain('已选');
      expect(html).toContain('class="statusbar"');
      expect(html).toContain('模拟环境');
      expect(html).toContain('传输');
      expect(html).toContain('日志');
      expect(html).toContain('重置');
      expect(html).toContain('下载 assets.tar.gz');
    }
  });

  it('has no standalone drawer toggle or its labels', async () => {
    for (const kind of ['file', 'settings', 'connections'] as const) {
      const html = await render(kind);
      expect(html).not.toContain('drawer-toggle');
      expect(html).not.toContain('smallhide');
      expect(html).not.toContain('收起面板');
      expect(html).not.toContain('展开面板');
      expect(html.match(/class="[^"]*\bdrawer-btn\b[^"]*"/g)).toHaveLength(2);
      expect(classTokens(html).filter((token) => token === 'split')).toHaveLength(1);
    }
  });

  it('labels the transfer and log buttons and exposes their pressed state', async () => {
    const idle = await render('file');
    expect(idle).toContain('aria-label="传输任务"');
    expect(idle).toContain('aria-label="操作日志"');
    expect(idle.match(/aria-pressed="false"/g)).toHaveLength(2);
    expect(idle).not.toContain('aria-pressed="true"');

    const jobsHtml = await render('file', { panel: 'jobs' });
    const jobsStart = jobsHtml.indexOf('aria-label="传输任务"');
    const jobsButton = jobsHtml.slice(
      jobsHtml.lastIndexOf('<button', jobsStart),
      jobsHtml.indexOf('</button>', jobsStart),
    );
    expect(jobsButton).toContain('aria-pressed="true"');
    expect(jobsButton).toContain('is-on');
    expect((jobsHtml.match(/aria-pressed="true"/g) ?? [])).toHaveLength(1);

    const logsHtml = await render('file', { panel: 'logs' });
    const logsStart = logsHtml.indexOf('aria-label="操作日志"');
    const logsButton = logsHtml.slice(
      logsHtml.lastIndexOf('<button', logsStart),
      logsHtml.indexOf('</button>', logsStart),
    );
    expect(logsButton).toContain('aria-pressed="true"');
    expect(logsButton).toContain('is-on');
    expect((logsHtml.match(/aria-pressed="true"/g) ?? [])).toHaveLength(1);
  });
});
