<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import FileIcon from '../FileIcon.vue';
import Icon from '../Icon.vue';
import { breadcrumbPaths, layoutBreadcrumbs } from '../../shell/paths';
import type { BreadcrumbLayout, Crumb } from '../../shell/paths';

const props = withDefaults(
  defineProps<{
    cwd: string;
    canBack: boolean;
    canForward: boolean;
    pinned: boolean;
    query: string;
    editing: boolean;
    draft: string;
    suggestion: string;
    searching: boolean;
    disabled: boolean;
    recursive?: boolean;
  }>(),
  { recursive: false },
);

const emit = defineEmits<{
  (e: 'back'): void;
  (e: 'forward'): void;
  (e: 'up'): void;
  (e: 'refresh'): void;
  (e: 'go', path: string): void;
  (e: 'address'): void;
  (e: 'pin'): void;
  (e: 'console'): void;
  (e: 'filter', value: string): void;
  (e: 'recursive', value: boolean): void;
  (e: 'cancelEdit'): void;
  (e: 'searchActivate'): void;
  (e: 'searchEnter'): void;
  (e: 'clearSearch'): void;
  (e: 'editInput', value: string): void;
  (e: 'editEnter', value: string): void;
  (e: 'complete', value: string): void;
}>();

const crumbs = computed(() => breadcrumbPaths(props.cwd));
const layout = ref<BreadcrumbLayout>({
  start: 0,
  ellipsis: false,
  lastTruncated: false,
  lastTextWidth: null,
  lastMaxWidth: null,
});
const layoutReady = ref(false);
const visibleCrumbs = computed(() => crumbs.value.slice(layout.value.start));
const omittedCrumbs = computed(() => crumbs.value.slice(0, layout.value.start));

const navEl = ref<HTMLElement | null>(null);
const pathEl = ref<HTMLElement | null>(null);
const crumbsEl = ref<HTMLElement | null>(null);
const ellipsisEl = ref<HTMLButtonElement | null>(null);
const menuEl = ref<HTMLElement | null>(null);
const overflowOpen = ref(false);
const menuPos = ref({ left: 8, top: 0, width: 240, maxHeight: 240 });

let crumbsObserver: ResizeObserver | null = null;
let shellObserver: MutationObserver | null = null;
let navObserver: MutationObserver | null = null;
let measureCanvas: HTMLCanvasElement | null = null;

function measureText(label: string, isLast: boolean): number {
  const styleEl = crumbsEl.value ?? pathEl.value;
  if (typeof document === 'undefined' || !styleEl) return label.length * 13;
  const style = getComputedStyle(styleEl);
  let weight = style.fontWeight;
  if (isLast) {
    const lastEl = crumbsEl.value?.querySelector<HTMLElement>('.crumb.is-last');
    weight = lastEl ? getComputedStyle(lastEl).fontWeight : '500';
  }
  if (!measureCanvas) measureCanvas = document.createElement('canvas');
  const ctx = measureCanvas.getContext('2d');
  if (!ctx) return label.length * 13;
  ctx.font = `${style.fontStyle} ${weight} ${style.fontSize} ${style.fontFamily}`;
  return ctx.measureText(label).width;
}

function measureLayout(): void {
  const viewport = crumbsEl.value;
  if (!viewport) return;
  const width = viewport.clientWidth;
  if (width <= 0) {
    if (overflowOpen.value) closeOverflowMenu(false);
    return;
  }
  const next = layoutBreadcrumbs(crumbs.value, width, measureText);
  const previous = layout.value;
  layout.value = next;
  layoutReady.value = true;
  if (overflowOpen.value) {
    if (!next.ellipsis || next.start !== previous.start) closeOverflowMenu(false);
    else nextTick(positionOverflowMenu);
  }
}

function observeCrumbs(): void {
  crumbsObserver?.disconnect();
  crumbsObserver = null;
  const viewport = crumbsEl.value;
  if (!viewport || typeof ResizeObserver === 'undefined') return;
  crumbsObserver = new ResizeObserver(() => {
    measureLayout();
  });
  crumbsObserver.observe(viewport);
}

function observeShell(): void {
  shellObserver?.disconnect();
  shellObserver = null;
  if (typeof MutationObserver === 'undefined') return;
  const root = navEl.value?.closest('.rfm-shell') ?? document.documentElement;
  shellObserver = new MutationObserver(() => {
    measureLayout();
  });
  shellObserver.observe(root, { attributes: true, attributeFilter: ['style', 'class'] });
}

function observeNavVisibility(): void {
  navObserver?.disconnect();
  navObserver = null;
  if (typeof MutationObserver === 'undefined') return;
  const el = navEl.value;
  if (!el) return;
  navObserver = new MutationObserver(() => {
    if (getComputedStyle(el).display === 'none' || el.getClientRects().length === 0) {
      closeOverflowMenu(false);
    } else {
      measureLayout();
    }
  });
  navObserver.observe(el, { attributes: true, attributeFilter: ['style', 'class'] });
}

function overflowItems(): HTMLButtonElement[] {
  return Array.from(menuEl.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
}

function focusOverflowItem(which: 'first' | 'last' = 'first'): void {
  nextTick(() => {
    const items = overflowItems();
    if (items.length === 0) return;
    const target = which === 'last' ? items[items.length - 1] : items[0];
    target?.focus({ preventScroll: true });
  });
}

function positionOverflowMenu(): void {
  if (typeof window === 'undefined') return;
  const path = pathEl.value;
  const anchor = ellipsisEl.value ?? path;
  if (!path || !anchor) return;
  const viewportWidth = window.innerWidth || 1024;
  const viewportHeight = window.innerHeight || 768;
  const margin = 8;
  const width = Math.min(240, Math.max(120, viewportWidth - margin * 2));
  const pathRect = path.getBoundingClientRect();
  const anchorRect = anchor.getBoundingClientRect();
  let left = anchorRect.left;
  if (left + width > viewportWidth - margin) left = viewportWidth - width - margin;
  left = Math.min(Math.max(margin, left), Math.max(margin, viewportWidth - width - margin));
  const top = Math.min(
    Math.max(margin, pathRect.bottom + 4),
    Math.max(margin, viewportHeight - margin - 80),
  );
  const maxHeight = Math.max(80, viewportHeight - top - margin);
  menuPos.value = {
    left: Math.round(left),
    top: Math.round(top),
    width: Math.round(width),
    maxHeight: Math.round(maxHeight),
  };
}

function onOverflowPointerDown(event: PointerEvent): void {
  if (!overflowOpen.value) return;
  const target = event.target;
  if (
    target instanceof Node &&
    (menuEl.value?.contains(target) || ellipsisEl.value?.contains(target))
  ) {
    return;
  }
  closeOverflowMenu(false);
}

function onOverflowWindowKeydown(event: KeyboardEvent): void {
  if (!overflowOpen.value || event.key !== 'Escape') return;
  event.preventDefault();
  event.stopPropagation();
  closeOverflowMenu(true);
}

function onOverflowWindowResize(): void {
  if (!overflowOpen.value) return;
  if (!layout.value.ellipsis) closeOverflowMenu(false);
  else positionOverflowMenu();
}

function addOverflowListeners(): void {
  if (typeof document === 'undefined' || typeof window === 'undefined') return;
  document.addEventListener('pointerdown', onOverflowPointerDown, true);
  window.addEventListener('keydown', onOverflowWindowKeydown, true);
  window.addEventListener('resize', onOverflowWindowResize);
}

function removeOverflowListeners(): void {
  if (typeof document === 'undefined' || typeof window === 'undefined') return;
  document.removeEventListener('pointerdown', onOverflowPointerDown, true);
  window.removeEventListener('keydown', onOverflowWindowKeydown, true);
  window.removeEventListener('resize', onOverflowWindowResize);
}

function openOverflowMenu(which: 'first' | 'last' = 'first'): void {
  if (
    props.disabled ||
    props.editing ||
    !layout.value.ellipsis ||
    omittedCrumbs.value.length === 0
  ) {
    return;
  }
  positionOverflowMenu();
  overflowOpen.value = true;
  addOverflowListeners();
  focusOverflowItem(which);
  nextTick(() => {
    if (overflowOpen.value) positionOverflowMenu();
  });
}

function closeOverflowMenu(restoreFocus = false): void {
  if (!overflowOpen.value) return;
  overflowOpen.value = false;
  removeOverflowListeners();
  if (restoreFocus) {
    nextTick(() => ellipsisEl.value?.focus({ preventScroll: true }));
  }
}

function toggleOverflowMenu(): void {
  if (overflowOpen.value) closeOverflowMenu(true);
  else openOverflowMenu();
}

function chooseOmitted(crumb: Crumb): void {
  closeOverflowMenu(false);
  emit('go', crumb.path);
}

function onEllipsisKeydown(event: KeyboardEvent): void {
  if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
  event.preventDefault();
  event.stopPropagation();
  if (!overflowOpen.value) {
    openOverflowMenu(event.key === 'ArrowUp' ? 'last' : 'first');
    return;
  }
  const items = overflowItems();
  if (items.length === 0) return;
  const target = event.key === 'ArrowUp' ? items[items.length - 1] : items[0];
  target?.focus({ preventScroll: true });
}

function onOverflowMenuKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    closeOverflowMenu(true);
    return;
  }
  if (event.key === 'Tab') {
    event.preventDefault();
    event.stopPropagation();
    closeOverflowMenu(true);
    return;
  }
  if (
    event.key !== 'ArrowDown' &&
    event.key !== 'ArrowUp' &&
    event.key !== 'Home' &&
    event.key !== 'End'
  ) {
    return;
  }
  const items = overflowItems();
  if (items.length === 0) return;
  event.preventDefault();
  event.stopPropagation();
  const active = document.activeElement;
  let index = active instanceof HTMLButtonElement ? items.indexOf(active) : -1;
  if (event.key === 'Home') index = 0;
  else if (event.key === 'End') index = items.length - 1;
  else if (event.key === 'ArrowDown') index = index < 0 ? 0 : (index + 1) % items.length;
  else index = index < 0 ? items.length - 1 : (index - 1 + items.length) % items.length;
  items[index]?.focus({ preventScroll: true });
}

function onEditBlur(): void {
  if (props.editing) emit('cancelEdit');
}

watch(
  () => props.cwd,
  () => {
    closeOverflowMenu(false);
    layoutReady.value = false;
    if (crumbsEl.value) measureLayout();
    nextTick(() => {
      if (!props.editing) {
        observeCrumbs();
        measureLayout();
      }
    });
  },
  { flush: 'sync' },
);

watch(
  () => props.editing,
  (editing) => {
    closeOverflowMenu(false);
    if (editing) {
      crumbsObserver?.disconnect();
      crumbsObserver = null;
    } else {
      layoutReady.value = false;
      nextTick(() => {
        observeCrumbs();
        measureLayout();
      });
    }
  },
  { flush: 'sync' },
);

watch(
  () => props.disabled,
  (disabled) => {
    if (disabled) closeOverflowMenu(false);
  },
);

const editInput = ref<HTMLInputElement | null>(null);
const searchInput = ref<HTMLInputElement | null>(null);

function focusEdit(select = true): void {
  const el = editInput.value;
  if (!el) return;
  el.focus();
  if (select) el.select();
  else el.setSelectionRange(el.value.length, el.value.length);
}

function focusSearch(): void {
  const el = searchInput.value;
  if (!el) return;
  el.focus();
  el.select();
}

defineExpose({ focusEdit, focusSearch });

watch(
  () => props.editing,
  (editing) => {
    if (editing) {
      nextTick(() => focusEdit(true));
    }
  },
);

function onPathClick(): void {
  if (props.disabled || props.editing) return;
  emit('address');
}

function onEditKeydown(event: KeyboardEvent): void {
  if (event.key === 'Enter') {
    event.preventDefault();
    emit('editEnter', props.draft);
  } else if (event.key === 'Tab' && !event.shiftKey && props.suggestion) {
    event.preventDefault();
    emit('complete', props.suggestion);
  }
}

function onEditInput(event: Event): void {
  emit('editInput', (event.target as HTMLInputElement).value);
}

function onSearchInput(event: Event): void {
  emit('filter', (event.target as HTMLInputElement).value);
}

function onSearchClick(): void {
  if (props.searching) {
    searchInput.value?.focus();
    return;
  }
  if (window.matchMedia('(max-width: 548px)').matches) {
    emit('searchActivate');
    return;
  }
  searchInput.value?.focus();
}

function toggleRecursive(): void {
  emit('recursive', !props.recursive);
}

onMounted(() => {
  observeCrumbs();
  observeShell();
  observeNavVisibility();
  measureLayout();
  window.addEventListener('resize', measureLayout);
  if (typeof document !== 'undefined' && document.fonts) {
    void document.fonts.ready.then(() => {
      observeCrumbs();
      measureLayout();
    });
  }
});

onBeforeUnmount(() => {
  closeOverflowMenu(false);
  crumbsObserver?.disconnect();
  crumbsObserver = null;
  shellObserver?.disconnect();
  shellObserver = null;
  navObserver?.disconnect();
  navObserver = null;
  window.removeEventListener('resize', measureLayout);
  removeOverflowListeners();
});
</script>

<template>
  <nav ref="navEl" class="navbar" :class="{ searching }" aria-label="路径与搜索">
    <div class="nav">
      <button
        class="sbtn is-icon"
        data-nav="back"
        title="后退  Alt+←"
        aria-label="后退"
        :disabled="disabled || !canBack"
        @click="emit('back')"
      >
        <Icon name="left" :size="18" />
      </button>
      <button
        class="sbtn is-icon"
        data-nav="forward"
        title="前进  Alt+→"
        aria-label="前进"
        :disabled="disabled || !canForward"
        @click="emit('forward')"
      >
        <Icon name="right" :size="18" />
      </button>
      <button
        class="sbtn is-icon"
        title="上一级  Alt+↑"
        aria-label="上一级"
        :disabled="disabled || cwd === '/'"
        @click="emit('up')"
      >
        <Icon name="up" :size="18" />
      </button>
      <button
        class="sbtn is-icon"
        data-nav="refresh"
        title="刷新  F5"
        aria-label="刷新"
        :disabled="disabled"
        @click="emit('refresh')"
      >
        <Icon name="refresh" :size="18" />
      </button>
    </div>

    <div
      ref="pathEl"
      class="path"
      :class="{ editing, disabled }"
      :title="editing ? '' : cwd"
      @click="onPathClick"
    >
      <template v-if="!editing">
        <div ref="crumbsEl" class="crumbs">
          <div class="crumbs-track" :style="{ visibility: layoutReady ? 'visible' : 'hidden' }">
            <template v-if="layout.ellipsis">
              <button
                ref="ellipsisEl"
                type="button"
                class="sbtn crumb-ellipsis"
                title="显示被省略的路径"
                aria-label="显示被省略的路径"
                aria-haspopup="menu"
                :aria-expanded="overflowOpen"
                :disabled="disabled"
                @click.stop="toggleOverflowMenu"
                @keydown="onEllipsisKeydown"
              >
                <span aria-hidden="true">…</span>
              </button>
              <Icon name="next" :size="12" class="crumb-sep" />
            </template>
            <template v-for="(c, i) in visibleCrumbs" :key="c.path">
              <Icon v-if="i > 0" name="next" :size="12" class="crumb-sep" />
              <button
                type="button"
                class="sbtn crumb"
                :class="{
                  'is-last': i === visibleCrumbs.length - 1,
                  'is-truncated':
                    i === visibleCrumbs.length - 1 && layout.lastTruncated,
                }"
                :style="
                  i === visibleCrumbs.length - 1 &&
                  layout.lastTruncated &&
                  layout.lastMaxWidth !== null
                    ? { maxWidth: layout.lastMaxWidth + 'px' }
                    : undefined
                "
                :title="
                  i === visibleCrumbs.length - 1
                    ? c.path + '（编辑路径 Ctrl+L）'
                    : c.path
                "
                @click.stop="
                  i === visibleCrumbs.length - 1 ? emit('address') : emit('go', c.path)
                "
              >
                <Icon v-if="c.icon" :name="c.icon" :size="16" />
                <span
                  class="cut crumb-label"
                  :style="
                    i === visibleCrumbs.length - 1 &&
                    layout.lastTruncated &&
                    layout.lastTextWidth !== null
                      ? { maxWidth: layout.lastTextWidth + 'px' }
                      : undefined
                  "
                >{{ c.label }}</span>
              </button>
            </template>
          </div>
        </div>
        <button
          class="sbtn is-icon star"
          :class="{ 'is-on': pinned }"
          :title="pinned ? '取消固定' : '固定当前目录'"
          aria-label="固定当前目录"
          @click.stop="emit('pin')"
        >
          <Icon name="star" :size="16" />
        </button>
        <div
          v-if="overflowOpen"
          ref="menuEl"
          class="crumb-menu"
          role="menu"
          aria-label="被省略的路径"
          :style="{
            left: menuPos.left + 'px',
            top: menuPos.top + 'px',
            width: menuPos.width + 'px',
            maxHeight: menuPos.maxHeight + 'px',
          }"
          @click.stop
          @keydown="onOverflowMenuKeydown"
        >
          <button
            v-for="c in omittedCrumbs"
            :key="c.path"
            type="button"
            class="sbtn crumb-menu-item"
            role="menuitem"
            :title="c.path"
            @click.stop="chooseOmitted(c)"
          >
            <Icon v-if="c.icon" :name="c.icon" :size="16" />
            <FileIcon v-else :name="c.label" :dir="true" :size="16" />
            <span class="cut crumb-menu-label">{{ c.label }}</span>
          </button>
        </div>
      </template>
      <input
        v-else
        ref="editInput"
        class="path-edit"
        :value="draft"
        aria-label="输入路径或命令"
        spellcheck="false"
        autocomplete="off"
        @input="onEditInput"
        @keydown="onEditKeydown"
        @blur="onEditBlur"
      />
      <div v-if="editing && suggestion" class="suggest" role="listbox" aria-label="命令补全">
        <button
          class="sbtn suggest-item"
          role="option"
          aria-selected="true"
          @mousedown.prevent="emit('complete', suggestion)"
        >
          <Icon name="terminal" :size="16" />
          <span>{{ suggestion }}</span>
          <small>↵ 打开远程控制台</small>
        </button>
      </div>
    </div>

    <button
      class="sbtn terminal"
      title="在当前目录打开远程控制台"
      :disabled="disabled"
      @click="emit('console')"
    >
      <Icon name="terminal" :size="18" />
      <span>控制台</span>
    </button>

    <div
      class="search"
      :title="recursive ? '搜索当前目录及子文件夹  Ctrl+F' : '搜索当前目录  Ctrl+F'"
      @click="onSearchClick"
    >
      <Icon name="search" :size="16" />
      <input
        ref="searchInput"
        :value="query"
        data-field="filter"
        aria-label="搜索当前目录"
        :placeholder="recursive ? '搜索当前目录及子文件夹' : '搜索当前目录'"
        autocomplete="off"
        spellcheck="false"
        @input="onSearchInput"
        @keydown.enter.prevent="emit('searchEnter')"
      />
      <button
        v-if="query || searching"
        class="sbtn is-icon clear-btn"
        title="清空搜索"
        aria-label="清空搜索"
        @click.stop="emit('clearSearch')"
      >
        <Icon name="close" :size="14" />
      </button>
      <kbd v-else>Ctrl F</kbd>
      <button
        class="sbtn is-icon scope-btn"
        :class="{ 'is-on': recursive }"
        title="包含子文件夹"
        aria-label="包含子文件夹"
        :aria-pressed="recursive"
        @click.stop="toggleRecursive"
      >
        <svg
          class="scope-glyph"
          width="15"
          height="15"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.75"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <path d="M3 6q0-1.5 1.5-1.5h4.2l1.8 2h5.8Q18 6.5 18 8v1H3Z" />
          <path d="M3 9h15v8.5Q18 19 16.5 19h-12Q3 19 3 17.5Z" />
          <path d="M7.5 12.5h5M10 12.5V16" />
        </svg>
      </button>
    </div>
  </nav>
</template>

<style scoped>
.navbar {
  grid-column: 2;
  grid-row: 2;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 2px 18px 0 14px;
  min-width: 0;
  position: relative;
}

.nav {
  display: flex;
  align-items: center;
  gap: 0;
}

.path,
.search,
.terminal {
  height: 34px;
  background: #fff;
  border: 1px solid #dce2eb;
  border-radius: 7px;
  color: #334158;
  font-size: calc(var(--rfm-s) - 1px);
}

.path {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  cursor: text;
  padding: 0 4px;
  position: relative;
}

.path.disabled {
  cursor: default;
  opacity: 0.72;
}

.path.editing {
  border-color: #4082ee;
  box-shadow: 0 0 0 2px #dceaff;
  padding: 0 6px;
}

.crumbs {
  display: flex;
  align-items: center;
  flex: 1 1 0;
  min-width: 0;
  overflow: hidden;
  color: #8d98aa;
}

.crumbs-track {
  display: flex;
  align-items: center;
  gap: 2px;
  flex: none;
  width: max-content;
}

.crumb {
  height: 26px;
  padding: 0 8px;
  gap: 5px;
  border-radius: 8px;
  color: #485970;
  flex: none;
  font-size: inherit;
}

.crumb:hover {
  background: #eaf2fb;
  color: #35455e;
}

.crumb.is-last {
  color: var(--ink, #1b2639);
  font-weight: 500;
}

.crumb.is-last:hover {
  color: var(--ink, #1b2639);
}

.crumb.is-truncated {
  min-width: 0;
  overflow: hidden;
}

.crumb-label {
  min-width: 0;
}

.crumb.is-truncated .crumb-label {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.crumb :deep(svg) {
  color: #77849a;
}

.crumb.is-last :deep(svg) {
  color: var(--ink, #1b2639);
}

.crumb-ellipsis {
  flex: none;
  height: 26px;
  padding: 0 8px;
  gap: 0;
  border-radius: 8px;
  color: #5d6c80;
  font-size: inherit;
  line-height: 1;
  justify-content: center;
}

.crumb-ellipsis:hover {
  background: #eaf2fb;
  color: #35455e;
}

.crumb-ellipsis:disabled {
  color: #a3aebb;
  background: transparent;
}

.crumb-sep {
  flex: none;
  color: #8d98aa;
}

.crumb-menu {
  position: fixed;
  z-index: 80;
  box-sizing: border-box;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 6px 0;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 14px;
  background: #fff;
  color: var(--ink, #1c2430);
  box-shadow: 0 10px 30px rgba(23, 41, 67, 0.16);
  font-family: var(--rfm-font-sans, "Segoe UI", "Microsoft YaHei UI", sans-serif);
  font-size: var(--rfm-s, 14px);
}

.crumb-menu-item {
  display: flex;
  align-items: center;
  justify-content: flex-start;
  gap: 8px;
  width: calc(100% - 12px);
  height: 32px;
  margin: 0 6px;
  padding: 0 8px;
  border-radius: 8px;
  color: var(--ink, #1c2430);
  font-size: inherit;
  font-weight: 400;
  text-align: left;
  white-space: nowrap;
}

.crumb-menu-item:hover,
.crumb-menu-item:focus-visible {
  background: var(--pale, #e3f0fd);
  color: var(--ink, #1c2430);
}

.crumb-menu-item:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.crumb-menu-item :deep(svg) {
  flex: none;
  color: #4b5b72;
}

.crumb-menu-label {
  flex: 1;
  min-width: 0;
  text-align: left;
}

.star {
  flex: none;
  height: 25px;
  width: 25px;
  margin-left: 2px;
  color: #77849a;
}

.star.is-on {
  color: #eb9b13;
}

.star.is-on :deep(svg) {
  fill: currentColor;
}

.path-edit {
  flex: 1;
  min-width: 0;
  width: 100%;
  height: 100%;
  padding: 0 6px;
  user-select: text;
}

.suggest {
  position: absolute;
  left: 0;
  top: 38px;
  z-index: 11;
  background: #fff;
  border: 1px solid #dfe5ed;
  border-radius: 10px;
  box-shadow: 0 6px 23px #273d6224, 0 2px 6px #243c5c0a;
  min-width: 188px;
  padding: 5px;
  font-size: calc(var(--rfm-s) - 1px);
}

.suggest-item {
  width: 100%;
  justify-content: flex-start;
  height: 34px;
  gap: 14px;
  padding: 0 11px;
}

.suggest-item small {
  margin-left: auto;
  padding-left: 8px;
  color: var(--soft, #8490a3);
  font-size: calc(var(--rfm-s) - 2px);
}

.terminal {
  gap: 7px;
  padding: 0 12px;
}

.terminal:hover {
  color: var(--blue, #2164eb);
  border-color: #aac9fd;
  background: #f1f6ff;
}

.terminal:disabled {
  color: #acb6c4;
  border-color: #e2e7ef;
  background: #f7f9fc;
}

.search {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: none;
  width: clamp(210px, 24%, 250px);
  padding: 0 6px 0 10px;
  color: #67778e;
  background: #f8fafd;
}

.search:focus-within {
  border-color: #4082ee;
  box-shadow: 0 0 0 2px #dceaff;
}

.search input {
  flex: 1;
  min-width: 0;
  width: 100%;
  height: 100%;
  color: var(--ink, #1b2639);
  user-select: text;
}

.search input::placeholder {
  color: #7b899d;
}

.search > :deep(svg) {
  color: #67778e;
}

.clear-btn {
  width: 21px;
  height: 22px;
  color: #67778e;
  flex: none;
}

.scope-btn {
  flex: none;
  width: 24px;
  height: 24px;
  border-radius: 12px;
  color: #67778e;
}

.scope-btn:hover {
  background: #eaf2fb;
  color: #35455e;
}

.scope-btn.is-on {
  color: var(--blue, #2164eb);
  background: var(--pale, #e8f1ff);
}

.scope-btn.is-on:hover {
  background: #dceaff;
}

.scope-glyph {
  display: block;
}

@media (max-width: 1080px) {
  .navbar {
    gap: 7px;
    padding: 2px 12px 0 10px;
  }

  .search {
    width: 210px;
  }
}

@media (max-width: 942px) {
  .terminal span {
    display: none;
  }

  .terminal {
    padding: 0;
    width: 35px;
  }

  .search {
    width: 176px;
  }

  .nav :deep(.sbtn) {
    width: 28px;
  }

  .search :deep(kbd) {
    display: none;
  }
}

@media (max-width: 818px) {
  .navbar {
    gap: 6px;
  }

  .search {
    width: 174px;
  }
}

@media (max-width: 712px) {
  .navbar {
    padding-inline: 7px;
  }

  .nav :deep(.sbtn) {
    width: 27px;
  }

  .search {
    width: 174px;
  }
}

@media (max-width: 548px) {
  .navbar {
    gap: 5px;
    padding: 0 8px;
  }

  .nav [data-nav='forward'],
  .nav [data-nav='refresh'],
  .star {
    display: none;
  }

  .search {
    width: 32px;
    padding: 0;
    border: 0;
    justify-content: center;
    background: none;
    cursor: pointer;
  }

  .search input,
  .search .clear-btn,
  .search .scope-btn {
    display: none;
  }

  .navbar.searching .search {
    display: flex;
    background: #fff;
    border: 1px solid var(--blue, #2164eb);
    width: auto;
    padding: 0 8px;
    flex: 1;
    cursor: text;
  }

  .navbar.searching .search input {
    display: block;
  }

  .navbar.searching .search .clear-btn {
    display: flex;
  }

  .navbar.searching .search .scope-btn {
    display: flex;
  }

  .navbar.searching .path,
  .navbar.searching .nav,
  .navbar.searching .terminal {
    display: none;
  }
}
</style>
