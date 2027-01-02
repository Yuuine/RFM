<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import Icon from '../Icon.vue'
import type { Session } from '../../model/files'
import { formatSize } from '../../model/files'
import { uploadSize } from '../../model/activity'

const props = defineProps<{
  session: Session
  name: string
  dir: boolean
}>()

const emit = defineEmits<{
  (event: 'cancel'): void
  (event: 'resolve', choice: 'skip' | 'rename' | 'overwrite', applyAll: boolean): void
}>()

const applyAll = ref(false)
const dialogRef = ref<HTMLElement | null>(null)

const target = computed(() => {
  const rows = Array.isArray(props.session.rows) ? props.session.rows : []
  return rows.find((entry) => entry.name === props.name)
})
const sourceType = computed(() => (props.dir ? '文件夹' : '文件'))
const targetType = computed(() => (target.value ? (target.value.dir ? '文件夹' : '文件') : '—'))
const targetTime = computed(() => target.value?.time ?? '—')
const targetSize = computed(() => (target.value ? formatSize(target.value.size) : '—'))
const targetIsDir = computed(() => Boolean(target.value?.dir))
const typeMismatch = computed(() =>
  Boolean(target.value && target.value.dir !== props.dir)
)
const warning = computed(() => {
  if (targetIsDir.value) return '类型不同：不能覆盖已存在的文件夹'
  if (typeMismatch.value) return '类型不同：请确认后再覆盖'
  return ''
})

function cancel(): void {
  emit('cancel')
}

function choose(choice: 'skip' | 'rename' | 'overwrite'): void {
  emit('resolve', choice, applyAll.value)
}

onMounted(() => {
  dialogRef.value?.focus()
})
</script>

<template>
  <div class="overlay" @click.self="cancel">
    <section
      ref="dialogRef"
      class="dialog"
      role="dialog"
      aria-modal="true"
      aria-labelledby="conflict-title"
      tabindex="-1"
      @keydown.esc.stop.prevent="cancel"
    >
      <header class="dialog-head">
        <h2 id="conflict-title">文件已存在</h2>
        <button type="button" class="close-btn" title="关闭" aria-label="关闭" @click="cancel">
          <Icon name="close" :size="16" />
        </button>
      </header>

      <p class="lead">目标位置已存在同名项目：{{ props.name }}</p>

      <div class="compare">
        <div class="compare-head">
          <span>此文件</span>
          <span>目标已有</span>
        </div>
        <div class="compare-grid">
          <div class="col">
            <div class="field">
              <span class="label">名称</span>
              <span class="value">{{ props.name }}</span>
            </div>
            <div class="field">
              <span class="label">类型</span>
              <span class="value">{{ sourceType }}</span>
            </div>
            <div class="field">
              <span class="label">大小</span>
              <span class="value">{{ formatSize(uploadSize(props.dir)) }}</span>
            </div>
            <div class="field">
              <span class="label">修改时间</span>
              <span class="value muted">—</span>
            </div>
          </div>
          <div class="col">
            <div class="field">
              <span class="label">名称</span>
              <span class="value" :class="{ muted: !target }">{{ target ? target.name : '—' }}</span>
            </div>
            <div class="field">
              <span class="label">类型</span>
              <span class="value" :class="{ muted: !target }">{{ targetType }}</span>
            </div>
            <div class="field">
              <span class="label">大小</span>
              <span class="value" :class="{ muted: !target }">{{ targetSize }}</span>
            </div>
            <div class="field">
              <span class="label">修改时间</span>
              <span class="value" :class="{ muted: !target }">{{ targetTime }}</span>
            </div>
          </div>
        </div>
      </div>

      <div v-if="warning" class="warning" role="alert">
        <Icon name="info" :size="15" />
        <span>{{ warning }}</span>
      </div>

      <label class="apply-all">
        <input v-model="applyAll" type="checkbox" />
        <span>对之后所有冲突应用此选择</span>
      </label>

      <div class="actions">
        <button type="button" class="btn" @click="cancel">取消</button>
        <button type="button" class="btn" @click="choose('skip')">跳过</button>
        <button type="button" class="btn" @click="choose('rename')">重命名</button>
        <button type="button" class="btn danger" @click="choose('overwrite')">覆盖</button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.overlay {
  position: fixed;
  inset: 0;
  z-index: 40;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
  overflow: auto;
  background: rgba(18, 39, 69, 0.26);
}

.dialog {
  width: min(480px, 100%);
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 20px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 12px;
  background: #fff;
  color: var(--ink, #1c2430);
  box-shadow: 0 14px 55px #1729432e;
  outline: none;
}

.dialog-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.dialog-head h2 {
  margin: 0;
  font-size: 17px;
  font-weight: 600;
}

.close-btn {
  flex: none;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--mut, #647082);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
}

.close-btn:hover {
  background: var(--hover, #f7fafd);
  color: var(--ink, #1c2430);
}

.lead {
  margin: 0;
  color: var(--mut, #647082);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.compare {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid #e9eef5;
  border-radius: 10px;
  background: var(--hover, #f7fafd);
}

.compare-head,
.compare-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 12px;
}

.compare-head {
  color: var(--mut, #647082);
  font-size: 11px;
}

.col {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.label {
  color: var(--mut, #647082);
  font-size: 11px;
}

.value {
  color: var(--ink, #1c2430);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.value.muted {
  color: var(--soft, #a3aebb);
}

.warning {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 6px;
  background: #fff7e6;
  color: #b87512;
  font-size: 12px;
  line-height: 1.45;
}

.apply-all {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--ink, #1c2430);
  font-size: 13px;
  cursor: pointer;
}

.apply-all input {
  width: 15px;
  height: 15px;
  margin: 0;
  accent-color: var(--blue, #1676d2);
}

.actions {
  display: flex;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 8px;
}

.btn {
  height: 32px;
  min-width: 62px;
  padding: 0 12px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 6px;
  background: #fff;
  color: var(--ink, #1c2430);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.btn:hover {
  background: var(--hover, #f7fafd);
}

.btn.danger {
  border-color: #d23b4a;
  background: #d23b4a;
  color: #fff;
}

.btn.danger:hover {
  background: #c02f3e;
}

.close-btn:focus-visible,
.btn:focus-visible,
.apply-all input:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

@media (max-width: 390px) {
  .overlay {
    padding: 8px;
  }

  .dialog {
    gap: 12px;
    padding: 16px;
  }

  .btn {
    flex: 1 1 auto;
    min-width: 56px;
  }
}
</style>
