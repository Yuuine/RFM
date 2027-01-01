import { afterEach, describe, expect, it, vi } from 'vitest'
import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import FailureState, {
  CRASH_ERROR_TEXT,
  RECONNECT_ATTEMPT_MS,
  RECONNECT_WAIT_SECONDS,
  createReconnectTimeline,
} from './FailureState.vue'
import type { FailureKind, ReconnectPhase } from './FailureState.vue'

async function renderFailure(kind: FailureKind, server = 'serve1', canUp = false): Promise<string> {
  return renderToString(createSSRApp(FailureState, { kind, server, canUp }))
}

afterEach(() => {
  vi.useRealTimers()
})

describe('FailureState', () => {
  it('renders permission failure with retry and optional up actions', async () => {
    const withUp = await renderFailure('permission', 'serve1', true)
    expect(withUp).toContain('权限不足，无法读取此目录')
    expect(withUp).toContain('请检查该目录的权限设置，或返回上一级后重试。')
    expect(withUp).toContain('重试')
    expect(withUp).toContain('上一级')
    expect(withUp).toContain('错误码与原始信息已写入日志')
    expect(withUp).toContain('permission-layer')

    const noUp = await renderFailure('permission', 'serve1', false)
    expect(noUp).toContain('重试')
    expect(noUp).not.toContain('>上一级<')
  })

  it('renders reconnect banner with immediate retry and disconnect controls', async () => {
    const html = await renderFailure('reconnect', 'serve1')
    expect(html).toContain('reconnect-banner')
    expect(html).toContain('连接已断开，正在重连（第 1 次）…')
    expect(html).toContain('立即重试')
    expect(html).toContain('断开')
    expect(html).toContain('disabled')
    expect(html).toContain('reconnect-mask')
  })

  it('runs the reconnect attempt, failure countdown, and one automatic retry', () => {
    vi.useFakeTimers()
    const phases: ReconnectPhase[] = []
    const seconds: number[] = []
    let retries = 0
    const timeline = createReconnectTimeline({
      attemptMs: RECONNECT_ATTEMPT_MS,
      waitSeconds: RECONNECT_WAIT_SECONDS,
      isActive: () => true,
      onPhase: (phase) => phases.push(phase),
      onSeconds: (value) => seconds.push(value),
      onRetry: () => {
        retries += 1
      },
    })

    expect(phases).toEqual(['attempting'])
    expect(seconds).toEqual([RECONNECT_WAIT_SECONDS])
    vi.advanceTimersByTime(RECONNECT_ATTEMPT_MS - 1)
    expect(phases).toEqual(['attempting'])
    vi.advanceTimersByTime(1)
    expect(phases).toEqual(['attempting', 'waiting'])
    expect(seconds).toEqual([RECONNECT_WAIT_SECONDS, RECONNECT_WAIT_SECONDS])

    vi.advanceTimersByTime(1000)
    expect(seconds[seconds.length - 1]).toBe(RECONNECT_WAIT_SECONDS - 1)
    vi.advanceTimersByTime((RECONNECT_WAIT_SECONDS - 1) * 1000)
    expect(seconds[seconds.length - 1]).toBe(0)
    expect(retries).toBe(1)
    expect(phases[phases.length - 1]).toBe('retrying')
    vi.advanceTimersByTime(10000)
    expect(retries).toBe(1)
    timeline.stop()
  })

  it('supports manual retry, stopping, and inactive timelines', () => {
    vi.useFakeTimers()
    let retries = 0
    const phases: ReconnectPhase[] = []
    const timeline = createReconnectTimeline({
      attemptMs: RECONNECT_ATTEMPT_MS,
      waitSeconds: RECONNECT_WAIT_SECONDS,
      isActive: () => true,
      onPhase: (phase) => phases.push(phase),
      onSeconds: () => undefined,
      onRetry: () => {
        retries += 1
      },
    })
    expect(timeline.retryNow()).toBe(false)
    vi.advanceTimersByTime(RECONNECT_ATTEMPT_MS)
    expect(timeline.retryNow()).toBe(true)
    expect(timeline.retryNow()).toBe(false)
    expect(retries).toBe(1)
    expect(phases[phases.length - 1]).toBe('retrying')
    vi.advanceTimersByTime(10000)
    expect(retries).toBe(1)
    timeline.stop()

    let stoppedRetries = 0
    const stopped = createReconnectTimeline({
      attemptMs: RECONNECT_ATTEMPT_MS,
      waitSeconds: RECONNECT_WAIT_SECONDS,
      isActive: () => true,
      onPhase: () => undefined,
      onSeconds: () => undefined,
      onRetry: () => {
        stoppedRetries += 1
      },
    })
    vi.advanceTimersByTime(RECONNECT_ATTEMPT_MS + 1000)
    stopped.stop()
    vi.advanceTimersByTime(10000)
    expect(stoppedRetries).toBe(0)

    let inactiveRetries = 0
    const inactivePhases: ReconnectPhase[] = []
    createReconnectTimeline({
      attemptMs: RECONNECT_ATTEMPT_MS,
      waitSeconds: RECONNECT_WAIT_SECONDS,
      isActive: () => false,
      onPhase: (phase) => inactivePhases.push(phase),
      onSeconds: () => undefined,
      onRetry: () => {
        inactiveRetries += 1
      },
    })
    vi.advanceTimersByTime(RECONNECT_ATTEMPT_MS + 10000)
    expect(inactivePhases).toEqual(['attempting'])
    expect(inactiveRetries).toBe(0)
  })

  it('renders recovery dialog with fictional paths and simulated actions', async () => {
    const html = await renderFailure('recovery', 'serve1')
    expect(html).toContain('配置文件无法读取')
    expect(html).toContain('%APPDATA%\\RemoteFileManager\\profiles.json')
    expect(html).toContain('%APPDATA%\\RemoteFileManager\\profiles.json.bak')
    expect(html).toContain('备份文件保存在同一目录')
    expect(html).toContain('查看日志')
    expect(html).toContain('退出程序')
    expect(html).toContain('备份并重建')
    expect(html).toContain('返回演示')
    expect(html).toContain('role="dialog"')
    expect(html).not.toContain('http://')
    expect(html).not.toContain('https://')
  })

  it('renders crash dialog and fictional manual-copy error text', async () => {
    const html = await renderFailure('crash', 'serve1')
    expect(html).toContain('程序遇到意外错误')
    expect(html).toContain('意外错误（UNEXPECTED_ERROR）')
    expect(html).toContain('2026-12-31 21:40:12')
    expect(html).toContain('%LOCALAPPDATA%\\RemoteFileManager\\logs\\app.log')
    expect(html).toContain('这是程序异常的预览效果')
    expect(html).toContain('实际客户端崩溃时，进行中的传输会停止并需要重新发起；预览期间不会取消任何演示任务。')
    expect(html).not.toContain('进行中的传输已停止')
    expect(html).toContain('按 Esc 或选择“返回演示”即可继续，演示任务不会丢失。')
    expect(html).not.toContain('传输任务不会自动恢复')
    expect(html).toContain('打开日志文件夹')
    expect(html).toContain('复制错误信息')
    expect(html).toContain('退出程序')
    expect(html).toContain('重新启动')
    expect(html).toContain('返回演示')
    expect(html).not.toContain('错误信息文本')
    const lines = CRASH_ERROR_TEXT.split('\n')
    expect(lines).toHaveLength(3)
    expect(lines[0]).toBe('错误类型：意外错误（UNEXPECTED_ERROR）')
    expect(lines[1]).toBe('发生时间：2026-12-31 21:40:12')
    expect(lines[2]).toBe('日志文件：%LOCALAPPDATA%\\RemoteFileManager\\logs\\app.log')
  })
})
