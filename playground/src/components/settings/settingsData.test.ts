import { describe, expect, it } from 'vitest'
import { createSettings } from '../../model/settings'
import {
  APP_META,
  CURRENT_RELEASE,
  EXAMPLE_CONFIG_DIR,
  EXAMPLE_LOG_DIR,
  FONT_LEVEL_OPTIONS,
  LATEST_RELEASE,
  MONO_FONT_PRESETS,
  PERMISSION_OPTIONS,
  SETTINGS_SECTIONS,
  UI_FONT_PRESETS,
  buildPreviewContent,
  buildReleasePreview,
  sampleConfigJson,
} from './settingsData'

describe('settings data', () => {
  it('exposes four sections, font presets and option labels aligned with the client', () => {
    expect(SETTINGS_SECTIONS.map((section) => section.label)).toEqual([
      '常规',
      '外观',
      '数据与日志',
      '关于与更新',
    ])
    expect(UI_FONT_PRESETS).toEqual(['Microsoft YaHei UI', 'Noto Sans SC', 'DengXian', 'Segoe UI'])
    expect(MONO_FONT_PRESETS).toEqual([
      'Cascadia Mono',
      'JetBrains Mono',
      'Consolas',
      'Cascadia Code',
      'Lucida Console',
    ])
    expect(FONT_LEVEL_OPTIONS.map((option) => option.value)).toEqual([1, 2, 3, 4, 5])
    expect(FONT_LEVEL_OPTIONS.map((option) => option.label)).toEqual(['小', '中', '大', '超大', '最大'])
    expect(PERMISSION_OPTIONS.map((option) => option.value)).toEqual(['rwx', 'numeric'])
    expect(PERMISSION_OPTIONS.map((option) => option.label)).toEqual(['rwx', '数字'])
  })

  it('uses the real project name, version and license with the Chinese client name', () => {
    expect(APP_META).toMatchObject({
      name: 'RFM',
      chineseName: 'RFM 远程文件管理',
      subtitle: 'Remote File Manager',
      version: '0.1.4',
      license: 'MIT OR Apache-2.0',
      repository: 'Yuuine/RFM',
    })
    expect(CURRENT_RELEASE.version).toBe(APP_META.version)
    expect(LATEST_RELEASE.version).toBe('0.1.5')
    const preview = buildPreviewContent('whatsNewCurrent', createSettings())
    expect(preview.title).toBe('此版本新功能')
    expect(preview.subtitle).toContain(APP_META.chineseName)
    expect(preview.subtitle).toContain('0.1.4')
    expect(JSON.stringify(preview)).toContain('流式递归搜索')
    expect(LATEST_RELEASE.version).toBe('0.1.5')
    expect(LATEST_RELEASE.groups.map((group) => group.title)).toEqual(['新增', '改进', '修复'])
    expect(JSON.stringify(LATEST_RELEASE.groups)).toContain('远程控制台')
    expect(JSON.stringify(LATEST_RELEASE.groups)).toContain('关闭确认')
    expect(JSON.stringify(LATEST_RELEASE.groups)).toContain('设置中心')
    const latest = buildPreviewContent('whatsNewLatest', createSettings())
    expect(latest.title).toBe('新功能')
    expect(latest.subtitle).toBe('RFM 远程文件管理 v0.1.5（模拟更新）')
    expect(latest.version).toBe('0.1.5')
    expect(latest.groups).toEqual(LATEST_RELEASE.groups)
    const empty = buildReleasePreview({ version: '0.2.0', groups: [] })
    expect(empty.groups).toEqual([])
    expect(empty.version).toBe('0.2.0')
    expect(empty.subtitle).toContain('RFM 远程文件管理 v0.2.0')
  })

  it('builds safe preview content without external links or real local paths', () => {
    const settings = createSettings()
    const repo = buildPreviewContent('repo', settings)
    expect(repo.title).toBe('GitHub 仓库')
    expect(repo.paragraphs?.join(' ')).toContain('Yuuine/RFM')
    const license = buildPreviewContent('license', settings)
    expect(license.subtitle).toBe('MIT OR Apache-2.0')
    expect(license.note).toContain('不下载文件')
    for (const id of ['repo', 'license', 'whatsNewCurrent', 'config'] as const) {
      const text = JSON.stringify(buildPreviewContent(id, settings))
      expect(text).not.toMatch(/https?:\/\//)
      expect(text).not.toMatch(/[A-Z]:\\\\/)
      expect(text).not.toMatch(/Users[\\/]/)
    }
    expect(EXAMPLE_CONFIG_DIR).toBe('%APPDATA%\\RemoteFileManager')
    expect(EXAMPLE_LOG_DIR).toBe('%LOCALAPPDATA%\\RemoteFileManager\\logs')
  })

  it('serializes the current settings into a read-only configuration sample', () => {
    const settings = createSettings()
    settings.hidden = true
    settings.permissionFormat = 'rwx'
    settings.fontLevel = 4
    settings.uiFont = 'Noto Sans SC'
    const parsed = JSON.parse(sampleConfigJson(settings)) as Record<string, unknown>
    expect(parsed).toMatchObject({
      version: 1,
      show_hidden: true,
      remember_window_geometry: true,
      remember_tabs: true,
      show_permission_column: true,
      permission_format: 'rwx',
      font_level: 4,
      ui_font_family: 'Noto Sans SC',
      mono_font_family: null,
      show_whats_new: true,
    })
    const preview = buildPreviewContent('config', settings)
    expect(preview.title).toBe('配置示例')
    expect(preview.code).toBe(sampleConfigJson(settings))
    expect(preview.note).toContain('模拟路径')
  })
})
