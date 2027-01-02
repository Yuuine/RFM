<script setup lang="ts">
import { computed } from 'vue'
import Icon from '../Icon.vue'
import type { ReleaseNoteGroup } from './settingsData'

const props = withDefaults(
  defineProps<{
    groups: readonly ReleaseNoteGroup[]
    version?: string
  }>(),
  { version: '' },
)

const hasNotes = computed(() => props.groups.some((group) => group.items.length > 0))
const emptyText = computed(() =>
  props.version ? `v${props.version} 暂未附带详细更新说明` : '此版本未附带更新说明。',
)
</script>

<template>
  <div v-if="hasNotes" class="release-notes">
    <template v-for="group in groups" :key="group.title">
      <div v-if="group.items.length > 0" class="notes-group">
        <div class="notes-group-title">{{ group.title }}</div>
        <ul class="notes-list">
          <li v-for="item in group.items" :key="item">{{ item }}</li>
        </ul>
      </div>
    </template>
  </div>
  <div v-else class="release-empty" data-empty-notes>
    <span class="release-empty-icon">
      <Icon name="info" :size="20" />
    </span>
    <p class="release-empty-text">{{ emptyText }}</p>
  </div>
</template>

<style scoped>
.release-notes {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.notes-group {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.notes-group-title {
  color: var(--sp-text, var(--ink, #1c2430));
  font-size: 0.929em;
  font-weight: 600;
}

.notes-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding-left: 1.35em;
  color: var(--sp-muted, var(--mut, #647082));
  font-size: 0.929em;
  line-height: 1.5;
}

.release-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  padding: 28px 16px 30px;
  text-align: center;
}

.release-empty-icon {
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--sp-border, var(--line, #dce5ef));
  border-radius: 50%;
  background: var(--sp-bg, var(--hover, #f7fafd));
  color: var(--sp-soft, var(--soft, #a3aebb));
}

.release-empty-text {
  margin: 0;
  color: var(--sp-muted, var(--mut, #647082));
  font-size: 1em;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
</style>
