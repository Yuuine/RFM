<script setup lang="ts">
import { computed } from 'vue';

const props = withDefaults(
  defineProps<{
    name: 'lock' | 'alert' | 'circle-x' | 'circle-alert' | 'plug' | 'key' | 'user' | 'info';
    size?: number;
  }>(),
  { size: 18 },
);

const glyphs: Record<string, string> = {
  lock: 'M7 10V7a5 5 0 0 1 10 0v3M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2ZM12 14v3',
  alert: 'M12 3 2.7 19.5q-.6 1.1.7 1.5h17.2q1.3-.4.7-1.5ZM12 9v5M12 17.4h.1',
  'circle-x': 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M9 9l6 6M15 9l-6 6',
  'circle-alert': 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 7v6M12 16.5h.1',
  plug: 'M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0ZM12 17v4',
  key: 'M20.5 7.5a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM13 11 3 21m3-3 2 2m1-5 2 2',
  user: 'M20 21a8 8 0 0 0-16 0M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0',
  info: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5M12 7.5h.1',
};

const glyph = computed(() => glyphs[props.name] ?? '');
</script>

<template>
  <svg
    class="conn-glyph"
    :width="props.size"
    :height="props.size"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.75"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path v-if="glyph" :d="glyph" />
  </svg>
</template>

<style scoped>
.conn-glyph {
  display: block;
  flex: none;
}
</style>
