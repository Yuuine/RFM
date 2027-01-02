import { effectScope, nextTick, reactive } from 'vue'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createActivity } from '../../model/activity'
import type { Activity } from '../../model/activity'
import { createSettings } from '../../model/settings'
import type { Settings } from '../../model/settings'
import { buildPreviewContent } from './settingsData'
import { CHECK_ERROR_MESSAGE } from './updateSim'
import { stackForMono, stackForUi, useSettingsPage } from './useSettingsPage'
import type { SettingsPageEmit, SettingsPageProps } from './useSettingsPage'

interface Harness {
  settings: Settings
  activity: Activity
  events: { notify: string[]; logs: number; reset: number }
  page: ReturnType<typeof useSettingsPage>
  dispose: () => void
}

function setup(settings: Settings = createSettings()): Harness {
  const activity = createActivity()
  const events = { notify: [] as string[], logs: 0, reset: 0 }
  const props: SettingsPageProps = { settings, activity }
  const emit = ((event: string, ...args: unknown[]) => {
    if (event === 'notify') events.notify.push(String(args[0] ?? ''))
    else if (event === 'logs') events.logs += 1
    else if (event === 'reset') events.reset += 1
  }) as unknown as SettingsPageEmit
  const scope = effectScope()
  const page = scope.run(() => useSettingsPage(props, emit))
  if (!page) throw new Error('composable setup failed')
  return {
    settings,
    activity,
    events,
    page,
    dispose: () => {
      page.dispose()
      scope.stop()
    },
  }
}

function messages(activity: Activity): string[] {
  return activity.logs.map((entry) => entry.message)
}

async function advance(ms: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms)
  await nextTick()
}

async function runUpdateToDone(h: Harness): Promise<void> {
  h.page.checkUpdate()
  await advance(600)
  h.page.downloadUpdate()
  await advance(120 * 8)
  await advance(500)
  h.page.installUpdate()
  await advance(700)
}

afterEach(() => {
  vi.useRealTimers()
})

describe('useSettingsPage', () => {
  it('navigates the four sections and binds general settings with permission format disabled', () => {
    const h = setup()
    expect(h.page.activeSection.value).toBe('general')

    h.page.selectSection('appearance')
    expect(h.page.activeSection.value).toBe('appearance')
    h.page.selectSection('data')
    h.page.selectSection('about')
    h.page.selectSection('general')

    expect(h.settings.hidden).toBe(false)
    h.page.toggleSetting('hidden')
    expect(h.settings.hidden).toBe(true)
    h.page.toggleSetting('rememberWindow')
    h.page.toggleSetting('rememberTabs')
    expect(h.settings.rememberWindow).toBe(false)
    expect(h.settings.rememberTabs).toBe(false)

    h.page.toggleSetting('showPermission')
    expect(h.settings.showPermission).toBe(false)
    h.page.setPermissionFormat('rwx')
    expect(h.settings.permissionFormat).toBe('numeric')
    h.page.setPermissionFormat('bogus')
    expect(h.settings.permissionFormat).toBe('numeric')

    h.page.toggleSetting('showPermission')
    expect(h.settings.showPermission).toBe(true)
    h.page.setPermissionFormat('rwx')
    expect(h.settings.permissionFormat).toBe('rwx')
    h.page.setPermissionFormat('numeric')
    expect(h.settings.permissionFormat).toBe('numeric')
    h.page.toggleSetting('showWhatsNew')
    expect(h.settings.showWhatsNew).toBe(false)
    h.dispose()
  })

  it('updates font levels, previews sizes and selects UI/mono fonts including default', () => {
    const h = setup()
    expect(h.page.uiPreviewStyle.value).toEqual({
      fontSize: '14px',
      fontFamily: stackForUi(''),
    })
    expect(h.page.monoPreviewStyle.value.fontSize).toBe('14px')

    h.page.setFontLevel(5)
    expect(h.settings.fontLevel).toBe(5)
    expect(h.page.uiPreviewStyle.value.fontSize).toBe('17px')
    expect(h.page.monoPreviewStyle.value.fontSize).toBe('17px')
    h.page.setFontLevel(1)
    expect(h.page.uiPreviewStyle.value.fontSize).toBe('13px')
    h.page.setFontLevel(0)
    h.page.setFontLevel(6)
    h.page.setFontLevel('3')
    h.page.setFontLevel(2.5)
    expect(h.settings.fontLevel).toBe(1)

    h.page.openFontPicker('ui')
    expect(h.page.fontPicker.value).toBe('ui')
    expect(h.page.fontPickerCurrent.value).toBe('')
    h.page.selectFont('Noto Sans SC')
    expect(h.settings.uiFont).toBe('Noto Sans SC')
    expect(h.page.fontPicker.value).toBeNull()
    expect(h.page.uiFontLabel.value).toBe('Noto Sans SC')
    expect(h.page.uiPreviewStyle.value.fontFamily).toContain('Noto Sans SC')

    h.page.openFontPicker('mono')
    expect(h.page.fontPickerCurrent.value).toBe('')
    h.page.selectFont('Consolas')
    expect(h.settings.monoFont).toBe('Consolas')
    expect(h.page.monoFontLabel.value).toBe('Consolas')
    expect(h.page.monoPreviewStyle.value.fontFamily).toContain('Consolas')
    expect(stackForMono('Consolas')).toContain('var(--rfm-mono, monospace)')

    h.page.openFontPicker('mono')
    expect(h.page.fontPickerCurrent.value).toBe('Consolas')
    h.page.selectFont('')
    expect(h.settings.monoFont).toBe('')
    expect(h.page.monoFontLabel.value).toBe('默认')
    h.page.openFontPicker('ui')
    h.page.closeFontPicker()
    expect(h.page.fontPicker.value).toBeNull()
    h.page.selectFont('Segoe UI')
    expect(h.settings.uiFont).toBe('Noto Sans SC')
    h.dispose()
  })

  it('opens safe previews, closes overlays and emits logs/reset without external state', () => {
    const settings = createSettings()
    settings.hidden = true
    const h = setup(settings)

    h.page.openPreview('config')
    expect(h.page.previewContent.value).toEqual(buildPreviewContent('config', settings))
    const code = h.page.previewContent.value?.code ?? ''
    expect(code).toContain('"show_hidden": true')
    expect(code).toContain('"permission_format": "numeric"')
    expect(JSON.stringify(h.page.previewContent.value)).not.toMatch(/https?:\/\//)
    h.page.closePreview()
    expect(h.page.previewContent.value).toBeNull()

    h.page.openPreview('repo')
    expect(h.page.previewContent.value?.title).toBe('GitHub 仓库')
    expect(JSON.stringify(h.page.previewContent.value)).toContain('Yuuine/RFM')
    h.page.openPreview('license')
    expect(h.page.previewContent.value?.subtitle).toBe('MIT OR Apache-2.0')
    h.page.openPreview('whatsNewCurrent')
    expect(h.page.previewContent.value?.title).toBe('此版本新功能')
    expect(JSON.stringify(h.page.previewContent.value)).toContain('流式递归搜索')
    h.page.openPreview('whatsNewLatest')
    expect(h.page.previewContent.value?.title).toBe('新功能')
    expect(h.page.previewContent.value?.subtitle).toContain('v0.1.5')
    expect(JSON.stringify(h.page.previewContent.value)).toContain('远程控制台')

    h.page.openFontPicker('ui')
    h.page.closeOverlays()
    expect(h.page.fontPicker.value).toBeNull()
    expect(h.page.previewId.value).toBeNull()

    h.page.openLogs()
    expect(h.events.logs).toBe(1)
    h.page.openFontPicker('mono')
    h.page.openPreview('repo')
    h.page.resetDemo()
    expect(h.events.reset).toBe(1)
    expect(h.page.previewId.value).toBeNull()
    expect(h.page.fontPicker.value).toBeNull()
    h.dispose()
  })

  it('opens post-update new features after install when showWhatsNew is on and supports re-check latest', async () => {
    vi.useFakeTimers()
    const h = setup()

    h.page.downloadUpdate()
    h.page.cancelDownload()
    h.page.installUpdate()
    expect(h.page.phase.value).toBe('idle')

    h.page.checkUpdate()
    expect(h.page.phase.value).toBe('checking')
    expect(h.page.updateHeadline.value).toBe('正在检查更新')
    expect(h.page.updateStatusLabel.value).toBe('检查中…')
    h.page.checkUpdate()
    expect(h.page.phase.value).toBe('checking')
    expect(messages(h.activity)).toContain('开始检查更新')
    expect(h.activity.logs.find((entry) => entry.message === '开始检查更新')?.module).toBe('app')

    await advance(600)
    expect(h.page.phase.value).toBe('available')
    expect(h.page.updateVersion.value).toBe('0.1.5')
    expect(h.page.updateHeadline.value).toBe('发现新版本 v0.1.5')
    expect(h.page.updateDetail.value).toBe('安装包大小 12.4 MB')
    expect(h.events.notify).toContain('发现新版本 v0.1.5')
    expect(messages(h.activity)).toContain('发现新版本 v0.1.5')

    h.page.downloadUpdate()
    expect(h.page.phase.value).toBe('downloading')
    expect(h.page.updateHeadline.value).toBe('正在下载 v0.1.5')
    expect(messages(h.activity)).toContain('开始下载更新 v0.1.5')
    await advance(120 * 4)
    expect(h.page.progressPercent.value).toBe(50)
    expect(h.page.updateDetail.value).toContain('50%')
    h.page.downloadUpdate()
    expect(h.page.phase.value).toBe('downloading')

    h.page.cancelDownload()
    expect(h.page.phase.value).toBe('available')
    expect(h.page.progressPercent.value).toBe(0)
    expect(h.events.notify).toContain('已取消下载更新')
    expect(messages(h.activity)).toContain('已取消下载更新')

    h.page.downloadUpdate()
    await advance(120 * 8)
    expect(h.page.phase.value).toBe('verifying')
    expect(h.page.updateHeadline.value).toBe('正在校验 v0.1.5')
    expect(h.page.updateDetail.value).toBe('正在校验安装包完整性…')
    expect(messages(h.activity)).toContain('正在校验 v0.1.5')
    await advance(500)
    expect(h.page.phase.value).toBe('ready')
    expect(h.page.updateHeadline.value).toBe('v0.1.5 已准备就绪')
    expect(h.page.updateDetail.value).toBe('安装程序已下载并校验通过')
    expect(h.events.notify).toContain('v0.1.5 更新包已下载并校验通过')

    h.page.installUpdate()
    expect(h.page.phase.value).toBe('installing')
    expect(h.page.updateHeadline.value).toBe('正在安装 v0.1.5')
    expect(h.page.updateStatusLabel.value).toBe('安装中…')
    await advance(700)
    expect(h.page.phase.value).toBe('done')
    expect(h.page.updateHeadline.value).toBe('已更新至 v0.1.5（模拟）')
    expect(h.page.updateDetail.value).toBe('模拟安装完成，当前页面不会退出')
    expect(h.events.notify).toContain('已模拟更新至 v0.1.5')
    expect(messages(h.activity)).toContain('已模拟更新至 v0.1.5')
    expect(h.page.updateState.value.currentVersion).toBe('0.1.5')
    expect(h.settings.showWhatsNew).toBe(true)
    expect(h.page.previewId.value).toBe('whatsNewLatest')
    expect(h.page.previewContent.value?.title).toBe('新功能')
    expect(h.page.previewContent.value?.subtitle).toContain('v0.1.5')
    expect(JSON.stringify(h.page.previewContent.value)).toContain('远程控制台')
    expect(JSON.stringify(h.page.previewContent.value)).toContain('关闭确认')

    // Closing the auto-opened notes leaves completion feedback; it can be reopened or disabled.
    h.page.closePreview()
    expect(h.page.previewId.value).toBeNull()
    h.page.openPreview('whatsNewLatest')
    h.page.disableWhatsNewAuto()
    expect(h.settings.showWhatsNew).toBe(false)
    expect(h.events.notify).toContain('已关闭更新后自动显示新功能')
    h.page.disableWhatsNewAuto()
    expect(h.events.notify.filter((text) => text === '已关闭更新后自动显示新功能')).toHaveLength(1)
    h.page.closePreview()

    // Re-checking after the simulated update reports up to date instead of offering the same update.
    h.page.checkUpdate()
    expect(h.page.phase.value).toBe('checking')
    await advance(600)
    expect(h.page.phase.value).toBe('upToDate')
    expect(h.page.updateHeadline.value).toBe('已是最新版本')
    expect(h.page.updateDetail.value).toBe('当前版本 v0.1.5')
    expect(messages(h.activity)).toContain('当前已是最新版本 v0.1.5')
    expect(h.page.previewId.value).toBeNull()
    h.page.checkUpdate()
    expect(h.page.phase.value).toBe('checking')
    await advance(600)
    expect(h.page.phase.value).toBe('upToDate')

    h.dispose()
    await vi.advanceTimersByTimeAsync(2000)
  })

  it('shows only completion feedback after install when showWhatsNew is off', async () => {
    vi.useFakeTimers()
    const settings = createSettings()
    settings.showWhatsNew = false
    const h = setup(settings)
    await runUpdateToDone(h)
    expect(h.page.phase.value).toBe('done')
    expect(h.page.updateHeadline.value).toBe('已更新至 v0.1.5（模拟）')
    expect(h.page.updateDetail.value).toBe('模拟安装完成，当前页面不会退出')
    expect(h.page.previewId.value).toBeNull()
    expect(h.page.previewContent.value).toBeNull()
    expect(h.events.notify).toContain('已模拟更新至 v0.1.5')
    expect(messages(h.activity)).toContain('已模拟更新至 v0.1.5')
    h.page.disableWhatsNewAuto()
    expect(h.events.notify.filter((text) => text === '已关闭更新后自动显示新功能')).toHaveLength(0)
    h.dispose()
  })

  it('simulates a check failure, logs a warning, and retries successfully', async () => {
    vi.useFakeTimers()
    const h = setup()
    h.page.simulateCheckFailure()
    expect(h.page.phase.value).toBe('checking')
    await advance(600)
    expect(h.page.phase.value).toBe('error')
    expect(h.page.updateHeadline.value).toBe('更新失败')
    expect(h.page.updateDetail.value).toBe(CHECK_ERROR_MESSAGE)
    const failedLog = h.activity.logs.find((entry) => entry.message === '检查更新失败')
    expect(failedLog).toMatchObject({ module: 'app', level: 'warn' })
    h.page.simulateCheckFailure()
    expect(h.page.phase.value).toBe('error')
    h.page.downloadUpdate()
    expect(h.page.phase.value).toBe('error')

    h.page.checkUpdate()
    expect(h.page.phase.value).toBe('checking')
    expect(h.page.updateState.value.error).toBeNull()
    await advance(600)
    expect(h.page.phase.value).toBe('available')
    expect(h.events.notify).toContain('发现新版本 v0.1.5')
    h.page.simulateCheckFailure()
    expect(h.page.phase.value).toBe('available')
    h.dispose()
  })

  it('clears local UI state and timers when activity/settings are replaced or disposed', async () => {
    vi.useFakeTimers()
    const props = reactive<SettingsPageProps>({
      settings: createSettings(),
      activity: createActivity(),
    })
    const scope = effectScope()
    const notify: string[] = []
    const page = scope.run(() =>
      useSettingsPage(
        props,
        ((event: string, ...args: unknown[]) => {
          if (event === 'notify') notify.push(String(args[0] ?? ''))
        }) as unknown as SettingsPageEmit,
      ),
    )
    if (!page) throw new Error('composable setup failed')
    page.checkUpdate()
    page.openFontPicker('ui')
    page.openPreview('repo')
    expect(page.phase.value).toBe('checking')
    expect(page.fontPicker.value).toBe('ui')
    expect(page.previewId.value).toBe('repo')

    props.activity = createActivity()
    props.settings = createSettings()
    await nextTick()
    expect(page.phase.value).toBe('idle')
    expect(page.fontPicker.value).toBeNull()
    expect(page.previewId.value).toBeNull()
    await vi.advanceTimersByTimeAsync(2000)
    expect(page.phase.value).toBe('idle')
    expect(notify).toEqual([])

    page.checkUpdate()
    expect(page.phase.value).toBe('checking')
    page.dispose()
    await vi.advanceTimersByTimeAsync(2000)
    expect(page.phase.value).toBe('checking')
    scope.stop()
  })
})
