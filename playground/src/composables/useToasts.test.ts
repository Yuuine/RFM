import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TOAST_DURATIONS, createToasts } from './useToasts';

describe('useToasts', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('auto-dismisses info and success toasts after 3.5s and does not mark them closable', () => {
    const toasts = createToasts();
    toasts.push('已刷新', 'info');
    toasts.push('已新建文件夹', 'success');
    expect(toasts.items.value.map((t) => [t.level, t.closable])).toEqual([
      ['info', false],
      ['success', false],
    ]);
    vi.advanceTimersByTime(TOAST_DURATIONS.info - 1);
    expect(toasts.items.value).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(toasts.items.value).toHaveLength(0);
  });

  it('keeps warnings and errors for 6s and only errors are closable', () => {
    const toasts = createToasts();
    toasts.push('请先选择项目', 'warning');
    toasts.push('目录不存在：/tmp', 'error');
    expect(toasts.items.value.map((t) => [t.level, t.closable])).toEqual([
      ['warning', false],
      ['error', true],
    ]);
    vi.advanceTimersByTime(TOAST_DURATIONS.warning - 1);
    expect(toasts.items.value).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(toasts.items.value).toHaveLength(0);
  });

  it('dismisses an error manually without disturbing others', () => {
    const toasts = createToasts();
    const first = toasts.push('错误一', 'error');
    toasts.push('提示二', 'info');
    toasts.dismiss(first);
    expect(toasts.items.value.map((t) => t.text)).toEqual(['提示二']);
    vi.advanceTimersByTime(TOAST_DURATIONS.error);
    expect(toasts.items.value).toHaveLength(0);
  });

  it('caps the visible stack and clear cancels pending timers', () => {
    const toasts = createToasts(2);
    toasts.push('一', 'info');
    toasts.push('二', 'info');
    toasts.push('三', 'error');
    expect(toasts.items.value.map((t) => t.text)).toEqual(['二', '三']);
    toasts.clear();
    expect(toasts.items.value).toHaveLength(0);
    vi.advanceTimersByTime(10000);
    expect(toasts.items.value).toHaveLength(0);
  });
});
