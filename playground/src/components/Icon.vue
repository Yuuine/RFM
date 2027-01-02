<script setup lang="ts">
import { computed } from 'vue'
import logoUrl from '../../../assets/app-icon.svg'

const props = withDefaults(
  defineProps<{
    name: string
    size?: number
  }>(),
  { size: 17 },
)

const glyphs: Record<string, string> = {
  side: 'M4 3.5H20Q22 3.5 22 5.5V18.5Q22 20.5 20 20.5H4Q2 20.5 2 18.5V5.5Q2 3.5 4 3.5ZM9 4V20',
  detail: 'M4 3.5H20Q22 3.5 22 5.5V18.5Q22 20.5 20 20.5H4Q2 20.5 2 18.5V5.5Q2 3.5 4 3.5ZM15 4V20',
  plus: 'M12 4v16M4 12h16',
  close: 'M6 6l12 12M18 6 6 18',
  minus: 'M5 12h14',
  square: 'M5 5h14v14H5Z',
  server: 'M4 3H20Q22 3 22 5V8Q22 10 20 10H4Q2 10 2 8V5Q2 3 4 3ZM4 14H20Q22 14 22 16V19Q22 21 20 21H4Q2 21 2 19V16Q2 14 4 14ZM6 6.5h.4M6 17.5h.4',
  home: 'M3 10l9-7 9 7v9a2 2 0 0 1-2 2h-5v-8h-4v8H5a2 2 0 0 1-2-2Z',
  disk: 'M2 13.5 5.4 5Q5.8 4 7 4h10q1.2 0 1.6 1l3.4 8.5M4 13h16q2 0 2 2v3q0 2-2 2H4q-2 0-2-2v-3q0-2 2-2ZM6 16.5h.1M9 16.5h.1',
  left: 'M20 12H4m7-7-7 7 7 7',
  right: 'M4 12h16m-7-7 7 7-7 7',
  up: 'M12 20V4m-7 7 7-7 7 7',
  down: 'M12 4v16m-7-7 7 7 7-7',
  refresh: 'M20.5 9a9 9 0 1 0-.6 7M21 3v6h-6',
  star: 'm12 3 2.95 5.9 6.55 1-4.8 4.6 1.2 6.5-5.9-3.1L6.1 21l1.2-6.5-4.8-4.6 6.55-1Z',
  terminal: 'M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM6 9l3 3-3 3m6 0h5',
  search: 'M17.5 10.5a7 7 0 1 1-14 0 7 7 0 0 1 14 0ZM16 16l5 5',
  chev: 'm6 9 6 6 6-6',
  next: 'm9 6 6 6-6 6',
  expand: 'm6 15 6-6 6 6',
  upload: 'M4 15v4q0 2 2 2h12q2 0 2-2v-4M12 15V3M6.5 8.5 12 3l5.5 5.5',
  download: 'M4 16v3q0 2 2 2h12q2 0 2-2v-3M12 3v12M6.5 9.5 12 15l5.5-5.5',
  rename: 'm4 15 12-12q1-1 2 0l3 3q1 1 0 2L9 20l-6 1ZM14 5l5 5M14 21h7',
  trash: 'M3 6h18M9 6V3h6v3M6 6l1 14q0 1 1 1h8q1 0 1-1l1-14M10 10v7m4-7v7',
  copy: 'M10 9h10q1 0 1 1v10q0 1-1 1H10q-1 0-1-1V10q0-1 1-1ZM5 15H4q-1 0-1-1V4q0-1 1-1h10q1 0 1 1v1',
  dots: 'M5 12h.1M12 12h.1M19 12h.1',
  list: 'M9 5h12M9 12h12M9 19h12M3 5h.8M3 12h.8M3 19h.8',
  eye: 'M2 12Q6 4.8 12 4.8T22 12Q18 19.2 12 19.2T2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  swap: 'M7 3v17m-4-4 4 4 4-4M17 21V4m-4 4 4-4 4 4',
  pause: 'M8 5v14M16 5v14',
  play: 'M6 4v16l14-8Z',
  log: 'M5 3h14q1 0 1 1v16q0 1-1 1H5q-1 0-1-1V4q0-1 1-1ZM8 8h8M8 12h8M8 16h5',
  shield: 'M12 2 21 6v5q0 7-9 11-9-4-9-11V6ZM8 12l3 3 5-6',
  check: 'm4 12 5 5L20 6',
  settings:
    'M9.6 2h4.8l.6 2.5 2.1 1.3 2.5-.7 2.4 4.1-2 1.8v2l2 1.8-2.4 4.1-2.5-.7-2.1 1.3-.6 2.5H9.6L9 19.5l-2.1-1.3-2.5.7L2 14.8 4 13v-2L2 9.2l2.4-4.1 2.5.7L9 4.5ZM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0',
  folder: 'M2 6q0-2 2-2h6l3 3h7q2 0 2 2v9q0 2-2 2H4q-2 0-2-2Z',
  file: 'M5 3h9l5 5v13H5ZM13 3v6h6M9 13h6M9 17h4',
  pin: 'm14 3 7 7-3 1-5 5v4l-9-9h4l5-5ZM9 15l-6 6',
  open: 'M14 3h7v7M21 3 10 14M11 5H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6',
  info: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5M12 7v.2',
  history: 'M4 5v5h5M4 10a8.5 8.5 0 1 1 1 7M12 7v5l3 2',
  photo: 'M3 5h18v14H3ZM3 17l6-6 3.5 3.5 3-3 5.5 5.5M16 8h.1',
  cloud: 'M7 18h-1a4.5 4.5 0 1 1 .3-9 6 6 0 0 1 11.5 1 4 4 0 0 1 .2 8h-1m-5 3v-9m-3 3 3-3 3 3',
  code: 'm8 7-5 5 5 5m8-10 5 5-5 5m-3-13-3 16',
  restore: 'M8 8h11v11H8ZM5 16H4q-1 0-1-1V4q0-1 1-1h11q1 0 1 1v1',
  paste: 'M9 4H7q-1 0-1 1v14q0 1 1 1h10q1 0 1-1V5q0-1-1-1h-2M9 3h6v3H9ZM9 12h6M9 16h4',
  power: 'M12 3v9M6.3 6.8a8 8 0 1 0 11.4 0',
}

const glyph = computed(() => glyphs[props.name] ?? '')
const strokeWidth = computed(() => {
  if (props.name === 'dots') return 3.4
  if (props.name === 'pause') return 3
  return 1.75
})
</script>

<template>
  <img
    v-if="name === 'logo'"
    class="rfm-icon rfm-logo"
    :src="logoUrl"
    :width="size"
    :height="size"
    alt=""
    draggable="false"
    aria-hidden="true"
  />
  <svg
    v-else
    class="rfm-icon"
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    :stroke-width="strokeWidth"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path v-if="glyph" :d="glyph" />
  </svg>
</template>

<style scoped>
.rfm-icon {
  display: block;
  flex: none;
}
</style>
