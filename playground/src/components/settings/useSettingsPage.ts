import { computed, ref, watch } from 'vue'
import type { Activity } from '../../model/activity'
import { fontSize } from '../../model/settings'
import type { Settings } from '../../model/settings'
import { LATEST_RELEASE, buildPreviewContent } from './settingsData'
import type { PreviewContent, PreviewId, SettingsSectionId } from './settingsData'
import {
  CHECK_DELAY_MS,
  CHECK_ERROR_MESSAGE,
  DOWNLOAD_STEP,
  DOWNLOAD_TICK_MS,
  INSTALL_DELAY_MS,
  VERIFY_DELAY_MS,
  advanceUpdateDownload,
  beginUpdateCheck,
  beginUpdateDownload,
  beginUpdateInstall,
  cancelUpdateDownload,
  createUpdateState,
  failUpdateCheck,
  finishUpdateCheck,
  finishUpdateInstall,
  finishUpdateVerify,
} from './updateSim'
import type { UpdateState } from './updateSim'

export type BooleanSettingKey =
  | 'hidden'
  | 'rememberWindow'
  | 'rememberTabs'
  | 'showPermission'
  | 'showWhatsNew'
export type FontKind = 'ui' | 'mono'

export interface SettingsPageProps {
  settings: Settings
  activity: Activity
  initialSection?: SettingsSectionId
}

export interface SettingsPageEmit {
  (event: 'notify', text: string): void
  (event: 'logs'): void
  (event: 'reset'): void
}

export function stackForUi(family: string): string {
  return family
    ? `${family}, var(--rfm-font-sans, sans-serif)`
    : 'var(--rfm-font-sans, "Segoe UI", "Microsoft YaHei UI", sans-serif)'
}

export function stackForMono(family: string): string {
  return family
    ? `${family}, var(--rfm-mono, monospace)`
    : 'var(--rfm-mono, "Cascadia Mono", Consolas, monospace)'
}

export function useSettingsPage(props: SettingsPageProps, emit: SettingsPageEmit) {
  const activeSection = ref<SettingsSectionId>(props.initialSection ?? 'general')
  const fontPicker = ref<FontKind | null>(null)
  const previewId = ref<PreviewId | null>(null)
  const updateState = ref<UpdateState>(createUpdateState())

  let updateTimer: ReturnType<typeof setTimeout> | undefined
  let downloadTimer: ReturnType<typeof setInterval> | undefined

  function clearUpdateTimers(): void {
    if (updateTimer !== undefined) {
      clearTimeout(updateTimer)
      updateTimer = undefined
    }
    if (downloadTimer !== undefined) {
      clearInterval(downloadTimer)
      downloadTimer = undefined
    }
  }

  const stopWatch = watch(
    [() => props.activity, () => props.settings],
    () => {
      clearUpdateTimers()
      updateState.value = createUpdateState()
      previewId.value = null
      fontPicker.value = null
    },
  )

  function dispose(): void {
    clearUpdateTimers()
    stopWatch()
  }

  const fontPickerCurrent = computed(() =>
    fontPicker.value === 'mono' ? props.settings.monoFont : props.settings.uiFont,
  )

  const previewContent = computed<PreviewContent | null>(() =>
    previewId.value ? buildPreviewContent(previewId.value, props.settings) : null,
  )

  const uiFontLabel = computed(() => props.settings.uiFont || '默认')
  const monoFontLabel = computed(() => props.settings.monoFont || '默认')
  const uiPreviewStyle = computed(() => ({
    fontSize: `${fontSize(props.settings.fontLevel)}px`,
    fontFamily: stackForUi(props.settings.uiFont),
  }))
  const monoPreviewStyle = computed(() => ({
    fontSize: `${fontSize(props.settings.fontLevel)}px`,
    fontFamily: stackForMono(props.settings.monoFont),
  }))

  const phase = computed(() => updateState.value.phase)
  const updateVersion = computed(() => updateState.value.version ?? LATEST_RELEASE.version)
  const progressPercent = computed(() => {
    const value = Number.isFinite(updateState.value.progress) ? updateState.value.progress : 0
    return Math.min(100, Math.max(0, Math.floor(value)))
  })

  const updateHeadline = computed(() => {
    switch (phase.value) {
      case 'idle':
        return '更新'
      case 'checking':
        return '正在检查更新'
      case 'available':
        return `发现新版本 v${updateVersion.value}`
      case 'downloading':
        return `正在下载 v${updateVersion.value}`
      case 'verifying':
        return `正在校验 v${updateVersion.value}`
      case 'ready':
        return `v${updateVersion.value} 已准备就绪`
      case 'installing':
        return `正在安装 v${updateVersion.value}`
      case 'done':
        return `已更新至 v${updateVersion.value}（模拟）`
      case 'upToDate':
        return '已是最新版本'
      case 'error':
        return '更新失败'
    }
  })

  const updateDetail = computed(() => {
    switch (phase.value) {
      case 'idle':
        return '检查并安装新版本'
      case 'checking':
        return '正在模拟查询新版本…'
      case 'available':
        return '安装包大小 12.4 MB'
      case 'downloading':
        return `${progressPercent.value}% · 正在模拟下载更新包`
      case 'verifying':
        return '正在校验安装包完整性…'
      case 'ready':
        return '安装程序已下载并校验通过'
      case 'installing':
        return '正在模拟安装更新…'
      case 'done':
        return '模拟安装完成，当前页面不会退出'
      case 'upToDate':
        return `当前版本 v${updateState.value.currentVersion}`
      case 'error':
        return updateState.value.error ?? CHECK_ERROR_MESSAGE
    }
  })

  const updateStatusLabel = computed(() => {
    if (phase.value === 'checking') return '检查中…'
    if (phase.value === 'verifying') return '校验中…'
    return '安装中…'
  })

  function selectSection(section: SettingsSectionId): void {
    activeSection.value = section
  }

  function toggleSetting(key: BooleanSettingKey): void {
    props.settings[key] = !props.settings[key]
  }

  function setPermissionFormat(value: string | number): void {
    if (!props.settings.showPermission) return
    if (value === 'numeric' || value === 'rwx') {
      props.settings.permissionFormat = value
    }
  }

  function setFontLevel(value: string | number): void {
    if (typeof value === 'number' && Number.isInteger(value) && value >= 1 && value <= 5) {
      props.settings.fontLevel = value as Settings['fontLevel']
    }
  }

  function openFontPicker(kind: FontKind): void {
    fontPicker.value = kind
  }

  function closeFontPicker(): void {
    fontPicker.value = null
  }

  function selectFont(value: string): void {
    const kind = fontPicker.value
    if (!kind) return
    if (kind === 'ui') {
      props.settings.uiFont = value
    } else {
      props.settings.monoFont = value
    }
    fontPicker.value = null
  }

  function openPreview(id: PreviewId): void {
    previewId.value = id
  }

  function closePreview(): void {
    previewId.value = null
  }

  function closeOverlays(): void {
    fontPicker.value = null
    previewId.value = null
  }

  function disableWhatsNewAuto(): void {
    if (!props.settings.showWhatsNew) return
    props.settings.showWhatsNew = false
    emit('notify', '已关闭更新后自动显示新功能')
  }

  function openLogs(): void {
    emit('logs')
  }

  function resetDemo(): void {
    clearUpdateTimers()
    updateState.value = createUpdateState()
    closeOverlays()
    emit('reset')
  }

  function checkUpdate(): void {
    const allowed = ['idle', 'done', 'upToDate', 'error']
    if (!allowed.includes(phase.value)) return
    clearUpdateTimers()
    updateState.value = beginUpdateCheck(updateState.value)
    props.activity.log('开始检查更新')
    updateTimer = setTimeout(() => {
      updateTimer = undefined
      updateState.value = finishUpdateCheck(updateState.value)
      if (updateState.value.phase === 'available') {
        const version = updateState.value.version ?? LATEST_RELEASE.version
        props.activity.log(`发现新版本 v${version}`)
        emit('notify', `发现新版本 v${version}`)
      } else if (updateState.value.phase === 'upToDate') {
        props.activity.log(`当前已是最新版本 v${updateState.value.currentVersion}`)
      }
    }, CHECK_DELAY_MS)
  }

  function simulateCheckFailure(): void {
    if (phase.value !== 'idle' && phase.value !== 'upToDate') return
    clearUpdateTimers()
    updateState.value = beginUpdateCheck(updateState.value)
    props.activity.log('开始检查更新')
    updateTimer = setTimeout(() => {
      updateTimer = undefined
      updateState.value = failUpdateCheck(updateState.value, CHECK_ERROR_MESSAGE)
      if (updateState.value.phase === 'error') {
        props.activity.log('检查更新失败', undefined, 'warn')
      }
    }, CHECK_DELAY_MS)
  }

  function downloadUpdate(): void {
    if (phase.value !== 'available') return
    clearUpdateTimers()
    updateState.value = beginUpdateDownload(updateState.value)
    const version = updateState.value.version ?? LATEST_RELEASE.version
    props.activity.log(`开始下载更新 v${version}`)
    downloadTimer = setInterval(() => {
      updateState.value = advanceUpdateDownload(updateState.value, DOWNLOAD_STEP)
      if (updateState.value.phase === 'verifying') {
        if (downloadTimer !== undefined) {
          clearInterval(downloadTimer)
          downloadTimer = undefined
        }
        const verifyVersion = updateState.value.version ?? LATEST_RELEASE.version
        props.activity.log(`正在校验 v${verifyVersion}`)
        updateTimer = setTimeout(() => {
          updateTimer = undefined
          updateState.value = finishUpdateVerify(updateState.value)
          if (updateState.value.phase === 'ready') {
            const readyVersion = updateState.value.version ?? LATEST_RELEASE.version
            props.activity.log(`v${readyVersion} 更新包已下载并校验通过`)
            emit('notify', `v${readyVersion} 更新包已下载并校验通过`)
          }
        }, VERIFY_DELAY_MS)
      }
    }, DOWNLOAD_TICK_MS)
  }

  function cancelDownload(): void {
    if (phase.value !== 'downloading') return
    clearUpdateTimers()
    updateState.value = cancelUpdateDownload(updateState.value)
    props.activity.log('已取消下载更新')
    emit('notify', '已取消下载更新')
  }

  function installUpdate(): void {
    if (phase.value !== 'ready') return
    clearUpdateTimers()
    updateState.value = beginUpdateInstall(updateState.value)
    const version = updateState.value.version ?? LATEST_RELEASE.version
    props.activity.log(`开始安装更新 v${version}`)
    updateTimer = setTimeout(() => {
      updateTimer = undefined
      updateState.value = finishUpdateInstall(updateState.value)
      if (updateState.value.phase === 'done') {
        const doneVersion = updateState.value.version ?? LATEST_RELEASE.version
        props.activity.log(`已模拟更新至 v${doneVersion}`)
        emit('notify', `已模拟更新至 v${doneVersion}`)
        previewId.value = props.settings.showWhatsNew ? 'whatsNewLatest' : null
      }
    }, INSTALL_DELAY_MS)
  }

  return {
    activeSection,
    fontPicker,
    previewId,
    updateState,
    fontPickerCurrent,
    previewContent,
    uiFontLabel,
    monoFontLabel,
    uiPreviewStyle,
    monoPreviewStyle,
    phase,
    updateVersion,
    progressPercent,
    updateHeadline,
    updateDetail,
    updateStatusLabel,
    selectSection,
    toggleSetting,
    setPermissionFormat,
    setFontLevel,
    openFontPicker,
    closeFontPicker,
    selectFont,
    openPreview,
    closePreview,
    closeOverlays,
    disableWhatsNewAuto,
    openLogs,
    resetDemo,
    checkUpdate,
    simulateCheckFailure,
    downloadUpdate,
    cancelDownload,
    installUpdate,
    clearUpdateTimers,
    dispose,
  }
}
