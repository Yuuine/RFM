import { describe, expect, it } from 'vitest';
import type { Job } from '../model/activity';
import { affectedJobs, assessClose, buildCloseCopy, isRunningTransfer } from './closeGuard';

function job(id: number, server: string, status: Job['status']): Job {
  return {
    id,
    name: `file-${id}`,
    server,
    path: '/home/demo',
    dir: 'down',
    size: 1024,
    progress: status === 'done' ? 100 : 40,
    status,
  };
}

const jobs: Job[] = [
  job(1, 'serve1', 'running'),
  job(2, 'serve1', 'paused'),
  job(3, 'serve1', 'waiting'),
  job(4, 'serve1', 'done'),
  job(5, 'serve1', 'failed'),
  job(6, 'dev-box', 'running'),
  job(7, 'dev-box', 'failed'),
];

describe('closeGuard', () => {
  it('treats only running, paused and waiting as protected transfers', () => {
    expect(['running', 'paused', 'waiting', 'done', 'failed'].map((s) => isRunningTransfer(job(1, 'serve1', s as Job['status'])))).toEqual([
      true,
      true,
      true,
      false,
      false,
    ]);
  });

  it('scopes tab and disconnect protection to the affected server only', () => {
    expect(affectedJobs(jobs, { intent: 'tab', server: 'serve1' }).map((j) => j.id)).toEqual([1, 2, 3]);
    expect(affectedJobs(jobs, { intent: 'disconnect', server: 'serve1' }).map((j) => j.id)).toEqual([1, 2, 3]);
    expect(affectedJobs(jobs, { intent: 'disconnect', server: 'dev-box' }).map((j) => j.id)).toEqual([6]);
    expect(affectedJobs(jobs, { intent: 'tab', server: 'lab' })).toEqual([]);
  });

  it('covers every server when closing the window and ignores failed or done jobs', () => {
    expect(affectedJobs(jobs, { intent: 'window' }).map((j) => j.id)).toEqual([1, 2, 3, 6]);
  });

  it('does not require confirmation when only failed or done transfers exist', () => {
    const finishedOnly: Job[] = [job(4, 'serve1', 'done'), job(5, 'serve1', 'failed'), job(7, 'dev-box', 'failed')];
    for (const scope of [
      { intent: 'tab' as const, server: 'serve1', tabTitle: 'serve1' },
      { intent: 'disconnect' as const, server: 'serve1' },
      { intent: 'window' as const },
    ]) {
      const result = assessClose(scope, finishedOnly, 0);
      expect(result.needed, scope.intent).toBe(false);
      expect(result.transfers).toBe(0);
      expect(result.terminals).toBe(0);
      expect(result.jobIds).toEqual([]);
    }
  });

  it('requires confirmation for affected transfers or open terminals', () => {
    const disconnect = assessClose({ intent: 'disconnect', server: 'serve1' }, jobs, 0);
    expect(disconnect.needed).toBe(true);
    expect(disconnect.transfers).toBe(3);
    expect(disconnect.jobIds).toEqual([1, 2, 3]);
    expect(disconnect.title).toBe('断开连接');
    expect(disconnect.confirmLabel).toBe('断开');
    expect(disconnect.body).toContain('3 个传输正在进行');

    const tab = assessClose({ intent: 'tab', server: 'serve1', tabTitle: 'serve1' }, jobs, 2);
    expect(tab.needed).toBe(true);
    expect(tab.transfers).toBe(3);
    expect(tab.terminals).toBe(2);
    expect(tab.body).toContain('标签页「serve1」有 3 个传输正在进行、2 个终端正在运行');

    const windowAll = assessClose({ intent: 'window' }, jobs, 1);
    expect(windowAll.needed).toBe(true);
    expect(windowAll.transfers).toBe(4);
    expect(windowAll.body).toContain('4 个传输正在进行、1 个终端正在运行');
    expect(windowAll.confirmLabel).toBe('关闭窗口');
  });

  it('builds console and transfer wording combinations', () => {
    const tabTerminals = buildCloseCopy({ intent: 'tab', server: 'serve1', tabTitle: 'serve1' }, 0, 2);
    expect(tabTerminals.body).toBe('标签页「serve1」有 2 个终端正在运行，关闭标签页将结束这些终端。');
    expect(tabTerminals.note).toContain('中断');

    const tabTransfers = buildCloseCopy({ intent: 'tab', server: 'serve1', tabTitle: 'serve1' }, 2, 0);
    expect(tabTransfers.body).toContain('2 个传输正在进行');
    expect(tabTransfers.note).toContain('等待重连');

    const disconnectTerminals = buildCloseCopy({ intent: 'disconnect', server: 'serve1' }, 0, 1);
    expect(disconnectTerminals.body).toBe('当前标签有 1 个终端正在运行，断开连接将结束这些终端。');

    const disconnectBoth = buildCloseCopy({ intent: 'disconnect', server: 'serve1' }, 2, 3);
    expect(disconnectBoth.body).toContain('2 个传输正在进行、3 个终端正在运行');
    expect(disconnectBoth.note).toContain('等待重连');
    expect(disconnectBoth.note).toContain('中断');

    const windowTerminals = buildCloseCopy({ intent: 'window' }, 0, 4);
    expect(windowTerminals.body).toBe('有 4 个终端正在运行，关闭窗口将结束这些终端。');

    const windowTransfers = buildCloseCopy({ intent: 'window' }, 1, 0);
    expect(windowTransfers.body).toContain('1 个传输正在进行');
    expect(windowTransfers.title).toBe('关闭窗口');
  });
});
