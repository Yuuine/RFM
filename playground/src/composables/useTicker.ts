import { onBeforeUnmount, onMounted } from 'vue';
import type { Activity } from '../model/activity';

/**
 * 以固定间隔推进传输模拟。回调通过 getActivity 读取当前活动对象，
 * 重置替换活动对象后无需重新绑定；组件卸载时清理定时器。
 */
export function useTicker(
  getActivity: () => Activity,
  shouldPause: () => boolean,
  intervalMs = 500,
): void {
  let timer: ReturnType<typeof setInterval> | undefined;

  const tick = (): void => {
    if (typeof document !== 'undefined' && document.hidden) return;
    if (shouldPause()) return;
    getActivity().tick();
  };

  onMounted(() => {
    timer = setInterval(tick, intervalMs);
  });

  onBeforeUnmount(() => {
    if (timer !== undefined) {
      clearInterval(timer);
      timer = undefined;
    }
  });
}
