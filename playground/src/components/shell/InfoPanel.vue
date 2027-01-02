<script setup lang="ts">
import { computed } from 'vue';
import FileIcon from '../FileIcon.vue';
import Icon from '../Icon.vue';
import { fileType, formatPermission, formatSize } from '../../model/files';
import type { Entry, PermissionFormat } from '../../model/files';
import { baseName } from '../../shell/paths';

const props = withDefaults(
  defineProps<{
    open: boolean;
    cwd: string;
    selected: Entry[];
    showPermission?: boolean;
    permissionFormat?: PermissionFormat;
  }>(),
  {
    showPermission: true,
    permissionFormat: 'numeric',
  },
);

const emit = defineEmits<{
  (e: 'close'): void;
  (e: 'download'): void;
}>();

const display = computed<Entry>(() => {
  const first = props.selected[0];
  if (first) return first;
  return { name: baseName(props.cwd), dir: true, size: 0, time: '', mode: '' };
});

const displayName = computed(() => display.value.displayName ?? display.value.name);

const propList = computed<[string, string][]>(() => {
  const selected = props.selected;
  const entry = display.value;
  if (selected.length > 1) {
    const dirs = selected.filter((item) => item.dir).length;
    return [
      ['已选', `${selected.length} 项`],
      ['目录', String(dirs)],
      ['文件', String(selected.length - dirs)],
    ];
  }
  const rows: [string, string][] = [
    ['类型', fileType(entry)],
    ['位置', props.cwd],
  ];
  if (selected.length > 0) {
    if (props.showPermission) rows.push(['权限', formatPermission(entry, props.permissionFormat)]);
    rows.push(['修改', entry.time]);
  }
  if (!entry.dir) rows.push(['大小', formatSize(entry.size)]);
  return rows;
});

const heading = computed(() =>
  props.selected.length > 1 ? `${props.selected.length} 个项目` : displayName.value,
);
</script>

<template>
  <aside v-if="open" class="info-panel" aria-label="详细信息">
    <div class="info-head">
      <b>详细信息</b>
      <i class="spacer" />
      <button class="sbtn is-icon" title="关闭详情" aria-label="关闭详情" @click="emit('close')">
        <Icon name="close" :size="17" />
      </button>
    </div>
    <div class="info-big">
      <FileIcon :name="displayName" :dir="display.dir" :size="52" />
    </div>
    <div class="cut info-name" :title="heading">{{ heading }}</div>
    <dl class="props">
      <template v-for="[label, value] in propList" :key="label">
        <dt>{{ label }}</dt>
        <dd>{{ value }}</dd>
      </template>
    </dl>
    <button v-if="selected.length" class="sbtn is-outline info-download" @click="emit('download')">
      <Icon name="download" :size="16" />
      <span>下载</span>
    </button>
  </aside>
</template>

<style scoped>
.info-panel {
  padding: 12px 18px 15px;
  width: 242px;
  flex: none;
  overflow: auto;
  border-left: 1px solid var(--line, #e4e8ef);
  background: #fbfcfe;
  min-height: 0;
}

.info-head {
  display: flex;
  align-items: center;
  gap: 4px;
}

.info-big {
  margin: 8px auto;
  display: grid;
  place-items: center;
}

.info-name {
  text-align: center;
  font-weight: 600;
  font-size: calc(var(--rfm-s) - 1px);
}

.props {
  margin: 20px 0 10px;
  display: grid;
  grid-template-columns: 56px 1fr;
  gap: 13px 8px;
  font-size: calc(var(--rfm-s) - 1px);
}

.props dt {
  color: #718098;
}

.props dd {
  overflow-wrap: anywhere;
  user-select: text;
}

.info-download {
  height: 32px;
  margin-top: 4px;
}

@media (max-width: 818px) {
  .info-panel {
    position: absolute;
    inset: 0 0 0 auto;
    z-index: 4;
    width: 242px;
    border-top: 1px solid var(--line, #e4e8ef);
    box-shadow: -4px 0 16px #21345212;
  }
}
</style>
