import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { describe, expect, it } from 'vitest'
import SettingsPage from './SettingsPage.vue'
import FontPickerDialog from './FontPickerDialog.vue'
import ReleaseNotes from './ReleaseNotes.vue'
import { createActivity } from '../../model/activity'
import { createSettings } from '../../model/settings'
import type { Settings } from '../../model/settings'
import type { SettingsSectionId } from './settingsData'

async function render(
  settings: Settings = createSettings(),
  initialSection?: SettingsSectionId,
): Promise<string> {
  const app = createSSRApp(SettingsPage, {
    settings,
    activity: createActivity(),
    ...(initialSection ? { initialSection } : {}),
  })
  return renderToString(app)
}

function buttonTag(html: string, attr: string, value: string): string {
  const match = html.match(new RegExp(`<button[^>]*${attr}="${value}"[^>]*>`))
  if (!match) throw new Error(`button not found: ${attr}=${value}`)
  return match[0]
}

describe('SettingsPage template', () => {
  it('renders the four-section navigation and the five general settings by default', async () => {
    const html = await render()
    for (const [id, label] of [
      ['general', '常规'],
      ['appearance', '外观'],
      ['data', '数据与日志'],
      ['about', '关于与更新'],
    ] as const) {
      expect(html).toContain(`id="settings-nav-${id}"`)
      expect(html).toContain(`data-section="${id}"`)
      expect(html).toContain(label)
    }
    expect(html).toContain('data-active-section="general"')
    expect(html).toMatch(/<h2[^>]*class="settings-title"[^>]*>常规<\/h2>/)

    for (const label of [
      '显示隐藏文件',
      '记住窗口位置与大小',
      '记住打开的标签页',
      '显示权限列',
      '权限格式',
    ]) {
      expect(html).toContain(label)
    }
    expect(buttonTag(html, 'data-setting', 'hidden')).toContain('aria-checked="false"')
    expect(buttonTag(html, 'data-setting', 'rememberWindow')).toContain('aria-checked="true"')
    expect(buttonTag(html, 'data-setting', 'rememberTabs')).toContain('aria-checked="true"')
    expect(buttonTag(html, 'data-setting', 'showPermission')).toContain('aria-checked="true"')
    expect(buttonTag(html, 'data-value', 'numeric')).toContain('aria-pressed="true"')
    expect(buttonTag(html, 'data-value', 'rwx')).not.toContain(' aria-pressed="true"')
    expect(buttonTag(html, 'data-value', 'rwx')).not.toContain(' disabled')
    expect(buttonTag(html, 'data-value', 'numeric')).not.toContain(' disabled')
    expect(html).not.toContain('<a ')
  })

  it('marks permission format disabled when the permission column is off', async () => {
    const settings = createSettings()
    settings.showPermission = false
    const html = await render(settings)
    expect(buttonTag(html, 'data-value', 'rwx')).toContain(' disabled')
    expect(buttonTag(html, 'data-value', 'numeric')).toContain(' disabled')
    expect(html).toMatch(/class="[^"]*\bdim\b[^"]*"[^>]*>权限格式/)
    expect(buttonTag(html, 'data-setting', 'showPermission')).toContain('aria-checked="false"')
  })

  it('renders appearance with light theme, five font levels, font triggers and live preview', async () => {
    const settings = createSettings()
    settings.fontLevel = 5
    settings.uiFont = 'Noto Sans SC'
    settings.monoFont = 'Consolas'
    const html = await render(settings, 'appearance')
    expect(html).toMatch(/<h2[^>]*class="settings-title"[^>]*>外观<\/h2>/)
    expect(html).toContain('浅色')
    for (const label of ['小', '中', '大', '超大', '最大']) {
      expect(html).toContain(`>${label}</button>`)
    }
    expect(buttonTag(html, 'data-value', '5')).toContain('aria-pressed="true"')
    expect(html).toContain('界面字体')
    expect(html).toContain('等宽字体')
    expect(html).toContain('用于菜单、按钮和文件列表')
    expect(html).toContain('用于日志、路径和代码块')
    expect(buttonTag(html, 'data-font-trigger', 'ui')).toContain('Noto Sans SC')
    expect(buttonTag(html, 'data-font-trigger', 'mono')).toContain('Consolas')
    expect(html).toContain('data-preview="fonts"')
    expect(html).toContain('RFM 文件管理器 Aa 123')
    expect(html).toContain('10:26:15 app.log /home/demo/report.txt')
    expect(html).toMatch(/font-size:17px/)
    expect(html).toMatch(/font-family:Noto Sans SC/)
    expect(html).toMatch(/font-family:Consolas/)
    expect(html).not.toContain('<a ')
  })

  it('renders data and logs paths with in-page preview, logs and reset actions', async () => {
    const html = await render(createSettings(), 'data')
    expect(html).toMatch(/<h2[^>]*class="settings-title"[^>]*>数据与日志<\/h2>/)
    expect(html).toContain('配置文件夹')
    expect(html).toContain('日志文件夹')
    expect(html).toContain('%APPDATA%\\RemoteFileManager')
    expect(html).toContain('%LOCALAPPDATA%\\RemoteFileManager\\logs')
    expect(html).toContain('data-action="preview-config"')
    expect(html).toContain('data-action="view-logs"')
    expect(html).toContain('data-action="reset-demo"')
    expect(html).toContain('预览示例')
    expect(html).toContain('查看日志')
    expect(html).toContain('重置演示')
    expect(html).not.toContain('<a ')
    expect(html).not.toMatch(/https?:\/\//)
  })

  it('renders about/update metadata and safe in-page actions without external links', async () => {
    const html = await render(createSettings(), 'about')
    expect(html).toMatch(/<h2[^>]*class="settings-title"[^>]*>关于与更新<\/h2>/)
    expect(html).toContain('RFM 远程文件管理')
    expect(html).toContain('Remote File Manager')
    expect(html).toContain('版本 0.1.4')
    expect(html).toContain('协议许可证：MIT OR Apache-2.0')
    expect(html).toContain('data-action="preview-repo"')
    expect(html).toContain('data-action="preview-license"')
    expect(html).toContain('data-action="preview-whats-new"')
    expect(html).toContain('GitHub 仓库')
    expect(html).toContain('此版本新功能')
    expect(html).toContain('data-card="update"')
    expect(html).toContain('检查更新')
    expect(html).toContain('检查并安装新版本')
    expect(html).toContain('模拟')
    expect(html).toContain('data-action="simulate-check-failure"')
    expect(html).toContain('模拟失败')
    expect(buttonTag(html, 'data-setting', 'showWhatsNew')).toContain('aria-checked="true"')
    expect(html).toContain('更新后显示新功能')
    expect(html).not.toContain('<a ')
    expect(html).not.toContain('<iframe')
    expect(html).not.toMatch(/(?:href|src)="https?:\/\//)
    expect(html).not.toContain('window.open')
  })

  it('reflects a disabled show-whats-new preference', async () => {
    const settings = createSettings()
    settings.showWhatsNew = false
    const html = await render(settings, 'about')
    expect(buttonTag(html, 'data-setting', 'showWhatsNew')).toContain('aria-checked="false"')
  })

  it('renders the font picker dialog with default and preset preview rows', async () => {
    const uiHtml = await renderToString(
      createSSRApp(FontPickerDialog, { kind: 'ui', current: 'Noto Sans SC' }),
    )
    expect(uiHtml).toContain('选择界面字体')
    expect(uiHtml).toContain('用于菜单、按钮和文件列表')
    expect(uiHtml).toContain('aria-selected="true"')
    for (const family of ['默认', 'Microsoft YaHei UI', 'Noto Sans SC', 'DengXian', 'Segoe UI']) {
      expect(uiHtml).toContain(family)
    }
    expect(uiHtml.match(/RFM 文件管理器 Aa 123/g)?.length).toBe(5)
    expect(uiHtml).toContain('data-action="modal-close"')

    const monoHtml = await renderToString(
      createSSRApp(FontPickerDialog, { kind: 'mono', current: '' }),
    )
    expect(monoHtml).toContain('选择等宽字体')
    expect(monoHtml).toContain('用于日志、路径和代码块')
    for (const family of ['Cascadia Mono', 'JetBrains Mono', 'Consolas', 'Cascadia Code', 'Lucida Console']) {
      expect(monoHtml).toContain(family)
    }
    expect(monoHtml.match(/RFM 文件管理器 Aa 123/g)?.length).toBe(6)
    expect(monoHtml.match(/aria-selected="true"/g)?.length).toBe(1)
  })

  it('renders readable release notes and an empty state when notes are missing', async () => {
    const notesHtml = await renderToString(
      createSSRApp(ReleaseNotes, {
        groups: [
          { title: '新增', items: ['远程控制台', '关闭确认'] },
          { title: '修复', items: [] },
        ],
        version: '0.1.5',
      }),
    )
    expect(notesHtml).toContain('新增')
    expect(notesHtml).toContain('远程控制台')
    expect(notesHtml).toContain('关闭确认')
    expect(notesHtml).not.toContain('data-empty-notes')
    expect(notesHtml).not.toContain('修复')

    const emptyHtml = await renderToString(
      createSSRApp(ReleaseNotes, { groups: [], version: '0.2.0' }),
    )
    expect(emptyHtml).toContain('data-empty-notes')
    expect(emptyHtml).toContain('v0.2.0 暂未附带详细更新说明')

    const blankHtml = await renderToString(
      createSSRApp(ReleaseNotes, { groups: [{ title: '修复', items: [] }], version: '' }),
    )
    expect(blankHtml).toContain('data-empty-notes')
    expect(blankHtml).toContain('此版本未附带更新说明。')
  })
})
