import type { Settings } from '../../model/settings'

export type SettingsSectionId = 'general' | 'appearance' | 'data' | 'about'

export interface SettingsSectionItem {
  id: SettingsSectionId
  label: string
  icon: string
}

export const SETTINGS_SECTIONS: readonly SettingsSectionItem[] = [
  { id: 'general', label: '常规', icon: 'settings' },
  { id: 'appearance', label: '外观', icon: 'photo' },
  { id: 'data', label: '数据与日志', icon: 'folder' },
  { id: 'about', label: '关于与更新', icon: 'info' },
]

export const UI_FONT_PRESETS = [
  'Microsoft YaHei UI',
  'Noto Sans SC',
  'DengXian',
  'Segoe UI',
] as const

export const MONO_FONT_PRESETS = [
  'Cascadia Mono',
  'JetBrains Mono',
  'Consolas',
  'Cascadia Code',
  'Lucida Console',
] as const

export const FONT_PREVIEW_TEXT = 'RFM 文件管理器 Aa 123'

export const FONT_LEVEL_OPTIONS = [
  { value: 1, label: '小' },
  { value: 2, label: '中' },
  { value: 3, label: '大' },
  { value: 4, label: '超大' },
  { value: 5, label: '最大' },
] as const

export const PERMISSION_OPTIONS = [
  { value: 'rwx', label: 'rwx' },
  { value: 'numeric', label: '数字' },
] as const

export const APP_META = {
  name: 'RFM',
  chineseName: 'RFM 远程文件管理',
  subtitle: 'Remote File Manager',
  version: '0.1.4',
  license: 'MIT OR Apache-2.0',
  repository: 'Yuuine/RFM',
} as const

export const EXAMPLE_CONFIG_DIR = '%APPDATA%\\RemoteFileManager'
export const EXAMPLE_LOG_DIR = '%LOCALAPPDATA%\\RemoteFileManager\\logs'

export interface ReleaseNoteGroup {
  title: string
  items: readonly string[]
}

export interface ReleaseInfo {
  version: string
  groups: readonly ReleaseNoteGroup[]
}

export const CURRENT_RELEASE: ReleaseInfo = {
  version: APP_META.version,
  groups: [
    {
      title: '新增',
      items: ['流式递归搜索与命令日志', '支持粘贴本机文件与文件夹上传'],
    },
    {
      title: '改进',
      items: ['深层路径下自动省略面包屑前缀，路径栏保持整洁'],
    },
  ],
}

export const LATEST_RELEASE: ReleaseInfo = {
  version: '0.1.5',
  groups: [
    {
      title: '新增',
      items: [
        '远程控制台：在路径栏输入 cmd 或 powershell，复用当前连接打开外部系统终端',
        '关闭确认：有运行中的远程终端或传输时，关闭标签、断开连接或退出前先确认',
      ],
    },
    {
      title: '改进',
      items: [
        '设置中心：常规、外观、数据与日志、关于与更新集中管理',
        '外观支持五档字号与界面/等宽字体选择，并即时预览',
      ],
    },
    {
      title: '修复',
      items: ['显示隐藏文件、权限列与字体调整在设置页和主界面之间保持同步'],
    },
  ],
}

export type PreviewId = 'repo' | 'license' | 'whatsNewCurrent' | 'whatsNewLatest' | 'config'

export interface PreviewContent {
  title: string
  subtitle: string
  paragraphs?: readonly string[]
  bullets?: readonly string[]
  groups?: readonly ReleaseNoteGroup[]
  version?: string
  code?: string
  note?: string
}

export function buildReleasePreview(release: ReleaseInfo, latest = false): PreviewContent {
  return {
    title: latest ? '新功能' : '此版本新功能',
    subtitle: latest
      ? `${APP_META.chineseName} v${release.version}（模拟更新）`
      : `${APP_META.chineseName} v${release.version}`,
    groups: release.groups,
    version: release.version,
    note: '页面内预览，不跳转外部更新日志。',
  }
}

export function sampleConfigJson(settings: Settings): string {
  return JSON.stringify(
    {
      version: 1,
      show_hidden: settings.hidden,
      remember_window_geometry: settings.rememberWindow,
      remember_tabs: settings.rememberTabs,
      show_permission_column: settings.showPermission,
      permission_format: settings.permissionFormat,
      font_level: settings.fontLevel,
      ui_font_family: settings.uiFont || null,
      mono_font_family: settings.monoFont || null,
      show_whats_new: settings.showWhatsNew,
    },
    null,
    2,
  )
}

export function buildPreviewContent(id: PreviewId, settings: Settings): PreviewContent {
  switch (id) {
    case 'repo':
      return {
        title: 'GitHub 仓库',
        subtitle: '页面内安全预览 · 不打开外部页面',
        paragraphs: [
          'RFM 远程文件管理是一款精简的 Windows 远程文件管理客户端，仓库地址为 Yuuine/RFM。',
          '这里仅展示仓库概览，原型不会访问网络或打开浏览器。',
        ],
        bullets: [
          `项目名：${APP_META.chineseName}（${APP_META.name}）`,
          `仓库：${APP_META.repository}`,
          `许可证：${APP_META.license}`,
        ],
      }
    case 'license':
      return {
        title: '许可证',
        subtitle: APP_META.license,
        paragraphs: [
          `${APP_META.chineseName}以 MIT 或 Apache-2.0 双许可证发布，可任选其一使用。`,
          '分发或修改时请保留版权与许可声明，并随附对应许可证文本。',
        ],
        bullets: [
          'MIT：宽松许可，允许使用、修改与再分发',
          'Apache-2.0：宽松许可，包含专利授权与标识要求',
        ],
        note: '页面内安全预览，不下载文件、不打开外部链接。',
      }
    case 'whatsNewCurrent':
      return buildReleasePreview(CURRENT_RELEASE)
    case 'whatsNewLatest':
      return buildReleasePreview(LATEST_RELEASE, true)
    case 'config':
      return {
        title: '配置示例',
        subtitle: '只读预览 · 不读取或写入本机文件',
        code: sampleConfigJson(settings),
        note: `示例位置：${EXAMPLE_CONFIG_DIR}\\settings.json（模拟路径）`,
      }
  }
}
