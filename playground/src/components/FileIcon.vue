<script setup lang="ts">
import { computed } from 'vue'

const props = withDefaults(
  defineProps<{
    name: string
    dir: boolean
    size?: number
  }>(),
  { size: 20 },
)

const tagGlyphs = {
  down: 'M12 4v16m-7-7 7 7 7-7',
  list: 'M9 5h12M9 12h12M9 19h12M3 5h.8M3 12h.8M3 19h.8',
  photo: 'M3 5h18v14H3ZM3 17l6-6 3.5 3.5 3-3 5.5 5.5M16 8h.1',
} as const

type Tag = keyof typeof tagGlyphs

interface FolderLook {
  ink: string
  base: string
  tag: Tag | null
}

interface FileLook {
  color: string
  glyph: string
}

const folderLooks: Record<string, FolderLook> = {
  下载: { ink: '#169c78', base: '#43c5a3', tag: 'down' },
  文档: { ink: '#347cdf', base: '#60a6f7', tag: 'list' },
  图片: { ink: '#8261df', base: '#a88af5', tag: 'photo' },
}
const defaultFolder: FolderLook = { ink: '#e9a40b', base: '#ffcc4c', tag: null }

const textGlyph = 'M8 11h8m-8 3h8m-8 3h6'
const fileGlyphs = {
  text: textGlyph,
  md: 'M7 17v-6l3 4 3-4v6m3-6v6l-1.5-2m1.5 2 1.5-2',
  json: 'M10 10Q8 10 9 13L7 14 9 15Q8 18 10 18M14 10Q16 10 15 13L17 14 15 15Q16 18 14 18',
  archive: 'M11 4h1M12 6h1m-2 2h1m0 2h1m-3 3h4v4h-4Z',
  shell: 'M7 11l3 3-3 3m5 0h4',
  code: 'm8 7-5 5 5 5m8-10 5 5-5 5m-3-13-3 16',
  image: 'M8 11h8v8H8ZM9 17l2-2 1.5 1.5L14 15l2 2M14 12.2h.1',
  video: 'M9 11v8l7-4Z',
  sheet: 'M8 11h8M8 15h8M12 11v8',
} as const

const fileStyles: Record<string, FileLook> = {}
function register(extensions: string[], color: string, glyph: string): void {
  for (const extension of extensions) {
    fileStyles[extension] = { color, glyph }
  }
}

register(['sh', 'bash', 'zsh', 'ps1', 'bat'], '#278b76', fileGlyphs.shell)
register(['md', 'markdown'], '#477ce0', fileGlyphs.md)
register(['json'], '#d08b1c', fileGlyphs.json)
register(['zip', 'gz', '7z', 'rar', 'tar', 'rfmpart'], '#9067d8', fileGlyphs.archive)
register(['rs'], '#e17b3c', textGlyph)
register(['txt', 'log', 'lock', 'conf', 'cfg', 'ini', 'env', 'part'], '#7091b4', textGlyph)
register(['ts', 'tsx', 'js', 'jsx', 'vue', 'css', 'html', 'py', 'toml', 'xml', 'yml', 'yaml'], '#4f7cd6', fileGlyphs.code)
register(['png', 'jpg', 'jpeg', 'svg', 'gif', 'webp', 'bmp'], '#2f9d80', fileGlyphs.image)
register(['mp4', 'mov', 'webm', 'mkv', 'avi'], '#b0569b', fileGlyphs.video)
register(['pdf'], '#d24a4a', textGlyph)
register(['xlsx', 'xls', 'csv'], '#1f9d6b', fileGlyphs.sheet)
register(['exe', 'msi', 'dll'], '#4b6b8a', fileGlyphs.code)

const defaultFile: FileLook = { color: '#7494ac', glyph: textGlyph }

const extension = computed(() => {
  const lower = props.name.toLowerCase()
  const dot = lower.lastIndexOf('.')
  return dot > 0 ? lower.slice(dot + 1) : ''
})
const folder = computed(() => folderLooks[props.name] ?? defaultFolder)
const tagPath = computed(() => (folder.value.tag ? tagGlyphs[folder.value.tag] : ''))
const file = computed(() => fileStyles[extension.value] ?? defaultFile)
</script>

<template>
  <svg
    v-if="dir"
    class="rfm-file-icon"
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    aria-hidden="true"
  >
    <path
      :fill="folder.ink"
      d="M1 5.2Q1 3.1 3 3.1H9L12 6H21Q23 6 23 8V18.2Q23 20.5 21 20.5H3Q1 20.5 1 18Z"
    />
    <rect x="2.4" y="7" rx="1.4" width="19.2" height="11" fill="#fff6d9" />
    <path
      :fill="folder.base"
      d="M1 10Q1 8.4 2.8 8.4H21.2Q23 8.4 23 10V18.7Q23 20.6 21.1 20.6H2.9Q1 20.6 1 18.7Z"
    />
    <path
      :fill="folder.ink"
      opacity=".3"
      d="M1 13Q16 18 23 9V18.7Q23 20.6 21.1 20.6H2.9Q1 20.6 1 18.7Z"
    />
    <path
      v-if="tagPath"
      :d="tagPath"
      transform="translate(5.7 8.2)scale(.52)"
      fill="none"
      stroke="#fff"
      stroke-width="2.7"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  </svg>
  <svg
    v-else
    class="rfm-file-icon"
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    aria-hidden="true"
  >
    <path
      :fill="file.color"
      d="M6 2h8l6 6v12q0 2-2 2H6q-2 0-2-2V4q0-2 2-2Z"
    />
    <path fill="#fff" opacity=".62" d="M14 2v5q0 1 1 1h5" />
    <path
      :d="file.glyph"
      fill="none"
      stroke="#fff"
      stroke-width="1.4"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  </svg>
</template>

<style scoped>
.rfm-file-icon {
  display: block;
  flex: none;
}
</style>
