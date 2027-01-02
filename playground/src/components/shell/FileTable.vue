<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import FileIcon from '../FileIcon.vue';
import Icon from '../Icon.vue';
import { fileType, formatPermission, formatSize } from '../../model/files';
import type { Entry, InlineEditKind, PermissionFormat, SortKey } from '../../model/files';
import visual from '../../../../themes/rfm-visual.json';
import {
  DEFAULT_COLUMN_WIDTHS,
  clampColumnWidth,
  computeTableLayout,
} from './fileTableLayout';
import type {
  ColumnWidths,
  ResizableColumnKey,
  TableColumn,
  TableColumnKey,
} from './fileTableLayout';

const props = withDefaults(
  defineProps<{
    entries: Entry[];
    selected: string[];
    sort: SortKey;
    desc: boolean;
    query: string;
    showPermission?: boolean;
    permissionFormat?: PermissionFormat;
    searchingTree?: boolean;
  }>(),
  {
    showPermission: true,
    permissionFormat: 'numeric',
    searchingTree: false,
  },
);

const emit = defineEmits<{
  (e: 'sort', key: SortKey): void;
  (e: 'row', name: string, event: MouseEvent): void;
  (e: 'open', name: string): void;
  (e: 'context', name: string, event: MouseEvent): void;
  (e: 'blank', event: MouseEvent): void;
  (e: 'clearQuery'): void;
  (e: 'mkdir'): void;
  (e: 'commitEdit', kind: InlineEditKind, name: string): void;
}>();

const tableEl = ref<HTMLElement | null>(null);
const rowsEl = ref<HTMLElement | null>(null);
const selectedSet = computed(() => new Set(props.selected));
const fileIconSize = visual.file_icon_size;
const fileTableStyle = {
  '--rfm-file-gap': `${visual.file_gap}px`,
  '--rfm-row-fallback': `${visual.row_heights[1]}px`,
};

const widths = reactive<ColumnWidths>({ ...DEFAULT_COLUMN_WIDTHS });
const nameFixed = ref(false);
const containerWidth = ref(0);
let resizeObserver: ResizeObserver | null = null;

const layout = computed(() =>
  computeTableLayout({
    width: containerWidth.value,
    showPermission: props.showPermission,
    searchingTree: props.searchingTree,
    widths,
    nameFixed: nameFixed.value,
  }),
);
const gridStyle = computed(() => ({ gridTemplateColumns: layout.value.gridTemplateColumns }));

const resizing = ref(false);
let resizeState: { key: ResizableColumnKey; startX: number; startWidth: number } | null = null;

function measure(): void {
  const el = tableEl.value;
  if (el) containerWidth.value = el.clientWidth;
}

function onResizeMove(event: PointerEvent): void {
  if (!resizeState) return;
  const delta = event.clientX - resizeState.startX;
  widths[resizeState.key] = clampColumnWidth(resizeState.key, resizeState.startWidth + delta);
}

function stopResize(): void {
  if (resizeState) {
    window.removeEventListener('pointermove', onResizeMove);
    window.removeEventListener('pointerup', stopResize);
    window.removeEventListener('pointercancel', stopResize);
  }
  resizeState = null;
  resizing.value = false;
}

function startResize(key: ResizableColumnKey, event: PointerEvent): void {
  if (event.button !== 0) return;
  event.preventDefault();
  event.stopPropagation();
  const cell = (event.currentTarget as HTMLElement | null)?.parentElement ?? null;
  const measuredWidth = cell ? cell.getBoundingClientRect().width : widths[key];
  let startWidth = widths[key];
  if (key === 'name' && !nameFixed.value) {
    startWidth = clampColumnWidth('name', measuredWidth || widths.name);
    widths.name = startWidth;
    nameFixed.value = true;
  }
  resizeState = { key, startX: event.clientX, startWidth };
  resizing.value = true;
  window.addEventListener('pointermove', onResizeMove);
  window.addEventListener('pointerup', stopResize);
  window.addEventListener('pointercancel', stopResize);
}

function onResizeDown(key: TableColumnKey, event: PointerEvent): void {
  if (key === 'location') return;
  startResize(key, event);
}

function onSortClick(col: TableColumn): void {
  if (col.sortKey) emit('sort', col.sortKey);
}

const editingKind = ref<InlineEditKind | null>(null);
const editTarget = ref<string | null>(null);
const editDraft = ref('');
const editInput = ref<HTMLInputElement | null>(null);
const composing = ref(false);
const isCreating = computed(
  () => editingKind.value === 'mkdir' || editingKind.value === 'touch',
);

function setEditInput(el: unknown): void {
  editInput.value = el instanceof HTMLInputElement ? el : null;
}

function startEdit(kind: InlineEditKind, initial: string): void {
  if (kind !== 'mkdir' && kind !== 'touch' && kind !== 'rename') return;
  editingKind.value = kind;
  editTarget.value = kind === 'rename' ? initial : null;
  editDraft.value = initial;
  composing.value = false;
  nextTick(() => {
    const el = editInput.value;
    if (!el) return;
    el.focus();
    el.select();
  });
}

function cancelEdit(): void {
  editingKind.value = null;
  editTarget.value = null;
  editDraft.value = '';
  composing.value = false;
  editInput.value = null;
}

function isEditingRow(entry: Entry): boolean {
  return editingKind.value === 'rename' && editTarget.value === entry.name;
}

function onEditInput(event: Event): void {
  editDraft.value = (event.target as HTMLInputElement).value;
}

function onCompositionStart(): void {
  composing.value = true;
}

function onCompositionEnd(event: CompositionEvent): void {
  composing.value = false;
  editDraft.value = (event.target as HTMLInputElement).value;
}

function submitEdit(): void {
  const kind = editingKind.value;
  if (!kind) return;
  emit('commitEdit', kind, editDraft.value);
}

function onEditKeydown(event: KeyboardEvent): void {
  event.stopPropagation();
  if (event.isComposing || composing.value || event.keyCode === 229) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    cancelEdit();
    nextTick(focus);
    return;
  }
  if (event.key === 'Enter') {
    event.preventDefault();
    submitEdit();
  }
}

function onEditBlur(): void {
  if (editingKind.value !== null) cancelEdit();
}

function displayName(entry: Entry): string {
  return entry.displayName ?? entry.name;
}

function parts(text: string): { text: string; mark: boolean }[] {
  const query = props.query.trim().toLowerCase();
  if (!query) return [{ text, mark: false }];
  const lower = text.toLowerCase();
  const out: { text: string; mark: boolean }[] = [];
  let at = 0;
  while (at < text.length) {
    const index = lower.indexOf(query, at);
    if (index < 0) break;
    if (index > at) out.push({ text: text.slice(at, index), mark: false });
    out.push({ text: text.slice(index, index + query.length), mark: true });
    at = index + query.length;
  }
  if (at < text.length) out.push({ text: text.slice(at), mark: false });
  return out.length ? out : [{ text, mark: false }];
}

function focus(): void {
  rowsEl.value?.focus({ preventScroll: true });
}

function scrollToTop(): void {
  if (rowsEl.value) rowsEl.value.scrollTop = 0;
}

function scrollToName(name: string): void {
  const container = rowsEl.value;
  if (!container) return;
  const row = Array.from(container.querySelectorAll<HTMLElement>('[data-name]')).find(
    (el) => el.dataset.name === name,
  );
  row?.scrollIntoView({ block: 'nearest' });
}

defineExpose({
  focus,
  scrollToName,
  scrollToTop,
  startEdit,
  cancelEdit,
  get editing(): boolean {
    return editingKind.value !== null;
  },
});

onMounted(() => {
  measure();
  if (typeof ResizeObserver !== 'undefined' && tableEl.value) {
    resizeObserver = new ResizeObserver(measure);
    resizeObserver.observe(tableEl.value);
  }
  window.addEventListener('resize', measure);
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
  window.removeEventListener('resize', measure);
  stopResize();
});
</script>

<template>
  <div ref="tableEl" class="file-table" :class="{ resizing }" :style="fileTableStyle">
    <div class="head" role="row" :style="gridStyle">
      <div
        v-for="col in layout.columns"
        :key="col.key"
        class="head-cell"
        :class="['col-' + col.key, { right: col.align === 'right' }]"
        role="columnheader"
      >
        <button
          v-if="col.sortKey"
          class="sbtn head-btn"
          :class="{ active: sort === col.sortKey }"
          :title="'按' + col.label + '排序'"
          :aria-label="'按' + col.label + '排序'"
          @click="onSortClick(col)"
        >
          <span class="head-label">{{ col.label }}</span>
          <Icon v-if="sort === col.sortKey" :name="desc ? 'down' : 'up'" :size="14" />
        </button>
        <span v-else class="head-label static-label">{{ col.label }}</span>
        <span
          v-if="col.resizable"
          class="resize-handle"
          role="separator"
          aria-orientation="vertical"
          :aria-label="'调整' + col.label + '列宽'"
          title="拖动调整列宽"
          @pointerdown="onResizeDown(col.key, $event)"
          @click.stop
        />
      </div>
      <span class="head-actions" aria-hidden="true" />
    </div>

    <div
      ref="rowsEl"
      class="rows"
      role="listbox"
      aria-multiselectable="true"
      aria-label="文件列表"
      tabindex="0"
      @contextmenu.prevent="emit('blank', $event)"
    >
      <template v-if="entries.length || isCreating">
        <div
          v-if="isCreating"
          class="data draft-row"
          :style="gridStyle"
          role="presentation"
          @click.stop
          @dblclick.stop
          @contextmenu.prevent.stop
        >
          <template v-for="col in layout.columns" :key="col.key">
            <div v-if="col.key === 'name'" class="name editing">
              <FileIcon
                :name="editingKind === 'mkdir' ? 'folder' : 'file'"
                :dir="editingKind === 'mkdir'"
                :size="fileIconSize"
              />
              <input
                :ref="setEditInput"
                class="inline-input"
                type="text"
                :value="editDraft"
                aria-label="输入名称"
                autocomplete="off"
                spellcheck="false"
                @input="onEditInput"
                @keydown="onEditKeydown"
                @compositionstart="onCompositionStart"
                @compositionend="onCompositionEnd"
                @blur="onEditBlur"
                @click.stop
                @dblclick.stop
                @mousedown.stop
                @contextmenu.prevent.stop
              />
            </div>
            <div v-else-if="col.key === 'size'" class="size">–</div>
            <div v-else class="cell" :class="'col-' + col.key" />
          </template>
        </div>

        <div
          v-for="d in entries"
          :key="d.name"
          class="data"
          :class="{ sel: selectedSet.has(d.name), editing: isEditingRow(d) }"
          :style="gridStyle"
          role="option"
          :aria-selected="selectedSet.has(d.name)"
          :data-name="d.name"
          @click="emit('row', d.name, $event)"
          @dblclick="emit('open', d.name)"
          @contextmenu.prevent.stop="emit('context', d.name, $event)"
        >
          <template v-for="col in layout.columns" :key="col.key">
            <div v-if="col.key === 'name'" class="name" :class="{ editing: isEditingRow(d) }">
              <template v-if="isEditingRow(d)">
                <input
                  :ref="setEditInput"
                  class="inline-input"
                  type="text"
                  :value="editDraft"
                  aria-label="重命名"
                  autocomplete="off"
                  spellcheck="false"
                  @input="onEditInput"
                  @keydown="onEditKeydown"
                  @compositionstart="onCompositionStart"
                  @compositionend="onCompositionEnd"
                  @blur="onEditBlur"
                  @click.stop
                  @dblclick.stop
                  @mousedown.stop
                  @contextmenu.prevent.stop
                />
              </template>
              <template v-else>
                <FileIcon :name="displayName(d)" :dir="d.dir" :size="fileIconSize" />
                <span class="cut" :title="d.name">
                  <template v-for="(part, pi) in parts(displayName(d))" :key="pi">
                    <mark v-if="part.mark">{{ part.text }}</mark>
                    <template v-else>{{ part.text }}</template>
                  </template>
                </span>
              </template>
            </div>
            <div v-else-if="col.key === 'location'" class="location" :title="d.location">
              {{ d.location ?? '' }}
            </div>
            <div v-else-if="col.key === 'size'" class="size">
              {{ d.dir ? '–' : formatSize(d.size) }}
            </div>
            <div v-else-if="col.key === 'time'" class="time">{{ d.time }}</div>
            <div v-else-if="col.key === 'mode'" class="mode">
              {{ formatPermission(d, permissionFormat) }}
            </div>
            <div v-else class="type">{{ fileType(d) }}</div>
          </template>
          <button
            class="sbtn is-icon row-action"
            title="文件操作"
            aria-label="文件操作"
            @click.stop="emit('context', d.name, $event)"
          >
            <Icon name="dots" :size="17" />
          </button>
        </div>
      </template>
      <div v-else class="empty">
        <Icon :name="query ? 'search' : 'folder'" :size="40" />
        <span>{{ query ? '未找到匹配的项目' : '此目录为空' }}</span>
        <button v-if="query" class="sbtn is-outline" @click="emit('clearQuery')">清空搜索</button>
        <button v-else class="sbtn is-outline" @click="emit('mkdir')">
          <Icon name="plus" :size="16" />
          新建文件夹
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.file-table {
  position: relative;
  min-width: 0;
  flex: 1;
  display: flex;
  flex-direction: column;
  container-type: inline-size;
}

.file-table.resizing {
  cursor: col-resize;
  user-select: none;
}

.head,
.data {
  display: grid;
  align-items: center;
  min-width: 0;
  padding: 0 10px;
  white-space: nowrap;
}

.head {
  border-block: 1px solid #e8ecf2;
  background: #f8fafd;
  flex: none;
  height: 34px;
}

.head-cell {
  position: relative;
  display: flex;
  align-items: center;
  min-width: 0;
  height: 100%;
}

.head-cell + .head-cell::before {
  content: '';
  position: absolute;
  left: 0;
  width: 1px;
  height: 13px;
  background: #e3e8ef;
}

.head-cell.right {
  justify-content: flex-end;
}

.head-btn {
  flex: 1;
  min-width: 0;
  width: 100%;
  justify-content: flex-start;
  border-radius: 0;
  color: #637086;
  font-size: calc(var(--rfm-s) - 1.5px);
  padding: 0 12px;
  height: 32px;
  gap: 5px;
}

.head-cell.right .head-btn {
  justify-content: flex-end;
  padding-right: 19px;
}

.head-btn.active {
  color: #35455e;
  font-weight: 600;
}

.head-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.static-label {
  color: #637086;
  font-size: calc(var(--rfm-s) - 1.5px);
  padding: 0 12px;
}

.head-cell.right .static-label {
  padding-right: 19px;
}

.resize-handle {
  position: absolute;
  top: 0;
  right: -3px;
  z-index: 3;
  width: 6px;
  height: 100%;
  cursor: col-resize;
  touch-action: none;
}

.resize-handle::after {
  content: '';
  position: absolute;
  left: 2px;
  top: 8px;
  bottom: 8px;
  width: 1px;
  background: transparent;
  transition: background 0.12s;
}

.head-cell:hover .resize-handle::after,
.resize-handle:hover::after {
  background: #c7d2e2;
}

.rows {
  overflow: auto;
  min-height: 0;
  flex: 1;
  scrollbar-width: thin;
  scrollbar-color: #cad4e2 transparent;
  padding: 3px 0;
  overscroll-behavior: contain;
  outline: none;
}

.data {
  height: var(--rfm-row, var(--rfm-row-fallback, 35px));
  position: relative;
  z-index: 0;
  cursor: default;
  color: var(--mut, #5d6c80);
  font-size: calc(var(--rfm-s) - 1px);
  font-variant-numeric: tabular-nums;
}

.data::before {
  content: '';
  z-index: -1;
  position: absolute;
  inset: 1px 9px;
  border-radius: 5px;
}

.data:hover::before {
  background: #f4f6fa;
}

.data.sel::before {
  background: #dceaff;
  box-shadow: inset 0 0 0 1px #8bb8f4;
}

.data.sel:hover::before {
  background: #d5e6ff;
}

.data > div {
  padding: 0 12px;
  min-width: 0;
  text-overflow: ellipsis;
  overflow: hidden;
}

.data .name {
  font-size: var(--rfm-s);
  display: flex;
  align-items: center;
  gap: var(--rfm-file-gap, 10px);
  color: var(--ink, #1b2639);
}

.data .name.editing {
  padding: 0 8px;
}

.data.sel .name {
  color: #144fbb;
  font-weight: 600;
}

.data.sel {
  color: #39587f;
}

.inline-input {
  flex: 1;
  min-width: 0;
  width: 100%;
  height: 24px;
  padding: 0 6px;
  border: 1px solid var(--blue, #2164eb);
  border-radius: 6px;
  background: #fff;
  color: var(--ink, #1b2639);
  font-size: calc(var(--rfm-s) - 0.5px);
  line-height: 22px;
  box-shadow: 0 0 0 2px #dceaff;
  cursor: text;
  user-select: text;
}

.row-action {
  display: none;
  justify-self: center;
  height: 25px;
  width: 26px;
  color: #607087;
}

.row-action:hover {
  background: #ffffffbf;
  color: var(--blue, #2164eb);
}

.data.sel .row-action {
  color: var(--blue, #2164eb);
}

.data .size {
  text-align: right;
  padding-right: 19px;
  color: #607087;
}

.data.sel .size {
  color: #35567e;
}

.data .location {
  color: #607087;
}

.data .mode {
  font-family: Consolas, "Cascadia Mono", monospace;
  font-size: calc(var(--rfm-s) - 1px);
  letter-spacing: 0.35px;
}

.empty {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-direction: column;
  height: 80%;
  gap: 12px;
  color: #7a899e;
  font-size: calc(var(--rfm-s) - 1px);
}

.empty :deep(svg) {
  color: #8494aa;
}

@media (hover: none), (pointer: coarse), (max-width: 585px) {
  .data.sel .row-action {
    display: flex;
  }
}

@container (max-width: 585px) {
  .head-cell .head-btn,
  .head-cell .static-label,
  .data > div {
    padding-left: 6px;
    padding-right: 6px;
  }

  .head-cell.right .head-btn,
  .head-cell.right .static-label,
  .data .size {
    padding-right: 10px;
  }

  .data .name {
    gap: 7px;
    font-size: calc(var(--rfm-s) - 0.5px);
  }

  .data .name.editing {
    padding: 0 4px;
  }
}
</style>
