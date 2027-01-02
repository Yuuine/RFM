import type { Job } from '../model/activity';

export type CloseIntent = 'tab' | 'disconnect' | 'window';

export interface CloseScope {
  intent: CloseIntent;
  /** tab / disconnect 作用域对应的服务器名。 */
  server?: string;
  /** 关闭标签页时显示的标签名。 */
  tabTitle?: string;
}

export interface CloseCopy {
  intent: CloseIntent;
  title: string;
  body: string;
  note: string;
  confirmLabel: string;
}

export interface CloseAssessment extends CloseCopy {
  needed: boolean;
  transfers: number;
  terminals: number;
  jobIds: number[];
}

const TRANSFER_NOTE = '等待重连的任务也会停止并标记为失败。';
const TERMINAL_NOTE = '终端中正在运行的程序可能被中断。';

/** 仅 running / paused / waiting 视为进行中；done 与 failed 不参与关闭保护。 */
export function isRunningTransfer(job: Job): boolean {
  return job.status === 'running' || job.status === 'paused' || job.status === 'waiting';
}

/** 某个关闭动作会影响的进行中传输：标签/断开按服务器过滤，关闭窗口覆盖全部。 */
export function affectedJobs(jobs: readonly Job[], scope: CloseScope): Job[] {
  return jobs.filter((job) => {
    if (!isRunningTransfer(job)) return false;
    if (scope.intent === 'window') return true;
    return job.server === scope.server;
  });
}

function notes(...parts: string[]): string {
  return parts.filter((part) => part !== '').join('');
}

/** 按原生 overlays.rs 的关闭确认口径生成文案（并补齐传输与终端组合）。 */
export function buildCloseCopy(scope: CloseScope, transfers: number, terminals: number): CloseCopy {
  if (scope.intent === 'tab') {
    const label = scope.tabTitle ?? scope.server ?? '该标签页';
    let body = '';
    let note = '';
    if (transfers > 0 && terminals > 0) {
      body = `标签页「${label}」有 ${transfers} 个传输正在进行、${terminals} 个终端正在运行，关闭标签页将停止传输并结束终端。`;
      note = notes(TRANSFER_NOTE, TERMINAL_NOTE);
    } else if (transfers > 0) {
      body = `标签页「${label}」有 ${transfers} 个传输正在进行，关闭标签页将停止它们（临时文件会保留）。`;
      note = TRANSFER_NOTE;
    } else if (terminals > 0) {
      body = `标签页「${label}」有 ${terminals} 个终端正在运行，关闭标签页将结束这些终端。`;
      note = TERMINAL_NOTE;
    }
    return { intent: scope.intent, title: '关闭标签页', body, note, confirmLabel: '关闭标签页' };
  }

  if (scope.intent === 'disconnect') {
    let body = '';
    let note = '';
    if (transfers > 0 && terminals > 0) {
      body = `有 ${transfers} 个传输正在进行、${terminals} 个终端正在运行，断开将停止传输并结束终端，之后可手动重试（临时文件会保留）。`;
      note = notes(TRANSFER_NOTE, TERMINAL_NOTE);
    } else if (transfers > 0) {
      body = `有 ${transfers} 个传输正在进行，断开将停止它们，之后可手动重试（临时文件会保留）。`;
      note = TRANSFER_NOTE;
    } else if (terminals > 0) {
      body = `当前标签有 ${terminals} 个终端正在运行，断开连接将结束这些终端。`;
      note = TERMINAL_NOTE;
    }
    return { intent: scope.intent, title: '断开连接', body, note, confirmLabel: '断开' };
  }

  let body = '';
  let note = '';
  if (transfers > 0 && terminals > 0) {
    body = `有 ${transfers} 个传输正在进行、${terminals} 个终端正在运行，关闭窗口将停止传输并结束终端。`;
    note = notes(TRANSFER_NOTE, TERMINAL_NOTE);
  } else if (transfers > 0) {
    body = `有 ${transfers} 个传输正在进行，关闭窗口将停止它们（临时文件会保留）。`;
    note = TRANSFER_NOTE;
  } else if (terminals > 0) {
    body = `有 ${terminals} 个终端正在运行，关闭窗口将结束这些终端。`;
    note = TERMINAL_NOTE;
  }
  return { intent: scope.intent, title: '关闭窗口', body, note, confirmLabel: '关闭窗口' };
}

/** 评估一次关闭动作是否需要确认，并返回受影响传输、终端数量与文案。 */
export function assessClose(
  scope: CloseScope,
  jobs: readonly Job[],
  terminals: number,
): CloseAssessment {
  const affected = affectedJobs(jobs, scope);
  const safeTerminals = Number.isFinite(terminals) && terminals > 0 ? Math.floor(terminals) : 0;
  const copy = buildCloseCopy(scope, affected.length, safeTerminals);
  return {
    ...copy,
    needed: affected.length > 0 || safeTerminals > 0,
    transfers: affected.length,
    terminals: safeTerminals,
    jobIds: affected.map((job) => job.id),
  };
}
