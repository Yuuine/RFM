<script setup lang="ts">
import { computed } from 'vue';
import Icon from '../Icon.vue';
import ConnGlyph from './ConnGlyph.vue';
import ModalFrame from './ModalFrame.vue';
import {
  DEMO_PASSPHRASE_PLACEHOLDER,
  DEMO_PASSWORD_PLACEHOLDER,
  phaseLabel,
} from '../../model/connections';
import type {
  ConnectionsStore,
  DialogState,
  PendingConnect,
  Profile,
} from '../../model/connections';

const props = defineProps<{
  store: ConnectionsStore;
  state: DialogState;
  profiles: Profile[];
  servers: string[];
  pending: PendingConnect | null;
}>();

const emit = defineEmits<{
  (event: 'submit'): void;
  (event: 'close'): void;
}>();

const draft = computed(() => props.state.draft);
const connecting = computed(() => props.state.connecting);
const isPrivateKey = computed(() => draft.value.auth === 'private-key');
const edited = computed(() => props.profiles.find((profile) => profile.id === props.state.profileId));
const nameLocked = computed(() => {
  const profile = edited.value;
  return Boolean(profile && props.servers.includes(profile.name));
});
const title = computed(() => {
  if (props.state.mode === 'new') return '新建连接';
  if (props.state.mode === 'edit') return '编辑连接';
  const name = edited.value?.name || props.state.draft.name || '远程主机';
  return `连接到 ${name}`;
});
const pendingPhase = computed(() =>
  props.pending && props.pending.source === 'dialog' ? props.pending.phase : 'connecting',
);
const statusLabel = computed(() => phaseLabel(pendingPhase.value));
const progress = computed(() =>
  props.pending && props.pending.source === 'dialog' ? Math.max(0, Math.min(100, props.pending.progress)) : 0,
);
const autoFocusName = computed(() => props.state.mode !== 'connect' && !nameLocked.value);
const autoFocusHost = computed(() => props.state.mode !== 'connect' && nameLocked.value);
const autoFocusPrimary = computed(() => props.state.mode === 'connect');
const nameHintId = 'conn-dialog-name-hint';

function clear(field: 'name' | 'host' | 'port' | 'username'): void {
  props.store.clearDialogError(field);
}

function setAuth(method: 'password' | 'private-key'): void {
  props.store.setDialogAuth(method);
}

function toggleRemember(kind: 'password' | 'passphrase'): void {
  props.store.toggleRemember(kind);
}

function selectKeyPath(event: FocusEvent): void {
  const target = event.target;
  if (target instanceof HTMLInputElement) target.select();
}
</script>

<template>
  <ModalFrame :label="title" :z-index="30" @cancel="emit('close')">
    <div class="conn-dialog">
      <header class="dialog-head">
        <div class="head-title">
          <h2>{{ title }}</h2>
          <span class="sim-chip">内存模拟</span>
        </div>
        <button
          type="button"
          class="icon-btn"
          title="关闭"
          aria-label="关闭连接对话框"
          @click="emit('close')"
        >
          <Icon name="close" :size="16" />
        </button>
      </header>

      <form class="dialog-form" novalidate @submit.prevent="emit('submit')">
        <div class="dialog-body">
          <div class="form-row first">
            <label class="field-label" for="conn-dialog-name">名称</label>
            <div class="field-control">
              <input
                id="conn-dialog-name"
                v-model="props.state.draft.name"
                type="text"
                class="tinput"
                :class="{ invalid: !!props.state.nameError }"
                placeholder="可选，留空使用 用户名@主机"
                autocomplete="off"
                spellcheck="false"
                :disabled="connecting || nameLocked"
                :aria-invalid="!!props.state.nameError"
                :aria-describedby="nameLocked || props.state.nameError ? nameHintId : undefined"
                :data-autofocus="autoFocusName ? '' : undefined"
                @input="clear('name')"
              />
              <p v-if="nameLocked" :id="nameHintId" class="field-hint">
                已连接的服务器不能改名或删除，请先关闭对应标签页。
              </p>
              <p v-else-if="props.state.nameError" :id="nameHintId" class="field-error" role="alert">
                {{ props.state.nameError }}
              </p>
            </div>
          </div>

          <div class="form-row">
            <label class="field-label" for="conn-dialog-host">主机</label>
            <div class="host-grid">
              <div class="field-control">
                <input
                  id="conn-dialog-host"
                  v-model="props.state.draft.host"
                  type="text"
                  class="tinput"
                  :class="{ invalid: !!props.state.errors.host }"
                  placeholder="例如：192.0.2.10 或 server.example.com"
                  autocomplete="off"
                  spellcheck="false"
                  :disabled="connecting"
                  :aria-invalid="!!props.state.errors.host"
                  :data-autofocus="autoFocusHost ? '' : undefined"
                  @input="clear('host')"
                />
                <p v-if="props.state.errors.host" class="field-error" role="alert">
                  {{ props.state.errors.host }}
                </p>
              </div>
              <div class="port-col">
                <label class="port-label" for="conn-dialog-port">端口</label>
                <input
                  id="conn-dialog-port"
                  v-model="props.state.draft.port"
                  type="text"
                  inputmode="numeric"
                  class="tinput"
                  :class="{ invalid: !!props.state.errors.port }"
                  placeholder="22"
                  aria-label="端口"
                  maxlength="5"
                  autocomplete="off"
                  :disabled="connecting"
                  :aria-invalid="!!props.state.errors.port"
                  @input="clear('port')"
                />
                <p v-if="props.state.errors.port" class="field-error" role="alert">
                  {{ props.state.errors.port }}
                </p>
              </div>
            </div>
          </div>

          <div class="form-row">
            <label class="field-label" for="conn-dialog-username">用户名</label>
            <div class="field-control">
              <input
                id="conn-dialog-username"
                v-model="props.state.draft.username"
                type="text"
                class="tinput"
                :class="{ invalid: !!props.state.errors.username }"
                placeholder="例如：demo"
                autocomplete="off"
                spellcheck="false"
                :disabled="connecting"
                :aria-invalid="!!props.state.errors.username"
                @input="clear('username')"
              />
              <p v-if="props.state.errors.username" class="field-error" role="alert">
                {{ props.state.errors.username }}
              </p>
            </div>
          </div>

          <div class="form-row auth-row">
            <span class="field-label">认证方式</span>
            <div class="field-control">
              <div class="radio-group" role="radiogroup" aria-label="认证方式">
                <label
                  class="radio"
                  :class="{ on: draft.auth === 'password', disabled: connecting }"
                >
                  <input
                    type="radio"
                    name="conn-auth"
                    value="password"
                    :checked="draft.auth === 'password'"
                    :disabled="connecting"
                    @change="setAuth('password')"
                  />
                  <span class="radio-dot" aria-hidden="true" />
                  <span>密码</span>
                </label>
                <label
                  class="radio"
                  :class="{ on: draft.auth === 'private-key', disabled: connecting }"
                >
                  <input
                    type="radio"
                    name="conn-auth"
                    value="private-key"
                    :checked="draft.auth === 'private-key'"
                    :disabled="connecting"
                    @change="setAuth('private-key')"
                  />
                  <span class="radio-dot" aria-hidden="true" />
                  <span>私钥</span>
                </label>
              </div>
            </div>
          </div>

          <template v-if="!isPrivateKey">
            <div class="form-row">
              <label class="field-label" for="conn-dialog-password">密码</label>
              <div class="field-control">
                <div class="input-wrap">
                  <input
                    id="conn-dialog-password"
                    type="text"
                    class="tinput demo-secret"
                    :placeholder="DEMO_PASSWORD_PLACEHOLDER"
                    aria-label="密码（演示只读占位，不接受真实密码）"
                    autocomplete="off"
                    readonly
                    disabled
                    tabindex="-1"
                  />
                  <span class="readonly-tag" aria-hidden="true">模拟</span>
                </div>
              </div>
            </div>
            <div class="form-row check-row">
              <span class="field-label" aria-hidden="true" />
              <label class="check">
                <input
                  type="checkbox"
                  :checked="draft.rememberPassword"
                  :disabled="connecting"
                  @change="toggleRemember('password')"
                />
                <span>记住密码（仅内存模拟）</span>
              </label>
            </div>
          </template>

          <template v-else>
            <div class="form-row">
              <label class="field-label" for="conn-dialog-key">私钥文件</label>
              <div class="field-control">
                <div class="key-row">
                  <input
                    id="conn-dialog-key"
                    :value="draft.keyPath"
                    type="text"
                    class="tinput readonly"
                    :class="{ invalid: !!props.state.errors.keyPath }"
                    placeholder="点击「填入示例」使用固定示例路径"
                    aria-label="私钥文件（只读示例路径，不读取本机文件）"
                    autocomplete="off"
                    spellcheck="false"
                    readonly
                    :disabled="connecting"
                    :aria-invalid="!!props.state.errors.keyPath"
                    @focus="selectKeyPath"
                  />
                  <button
                    type="button"
                    class="dbtn secondary browse-btn"
                    title="填入虚拟示例私钥路径（不读取本机文件）"
                    :disabled="connecting"
                    @click="props.store.fillSampleKey()"
                  >
                    填入示例
                  </button>
                </div>
                <p v-if="props.state.errors.keyPath" class="field-error" role="alert">
                  {{ props.state.errors.keyPath }}
                </p>
              </div>
            </div>

            <div class="form-row">
              <label class="field-label" for="conn-dialog-passphrase">口令</label>
              <div class="field-control">
                <div class="input-wrap">
                  <input
                    id="conn-dialog-passphrase"
                    type="text"
                    class="tinput demo-secret"
                    :placeholder="DEMO_PASSPHRASE_PLACEHOLDER"
                    aria-label="口令（演示只读占位，不接受真实口令）"
                    autocomplete="off"
                    readonly
                    disabled
                    tabindex="-1"
                  />
                  <span class="readonly-tag" aria-hidden="true">模拟</span>
                </div>
              </div>
            </div>

            <div class="form-row check-row">
              <span class="field-label" aria-hidden="true" />
              <label class="check">
                <input
                  type="checkbox"
                  :checked="draft.rememberPassphrase"
                  :disabled="connecting"
                  @change="toggleRemember('passphrase')"
                />
                <span>记住口令（仅内存模拟）</span>
              </label>
            </div>
            <p class="helper">仅使用固定示例路径，不读取本机文件（RSA / ECDSA / Ed25519）。</p>
          </template>

          <div v-if="props.state.formError" class="form-error" role="alert">
            <ConnGlyph name="circle-alert" :size="16" />
            <span>{{ props.state.formError }}</span>
          </div>
        </div>

        <footer class="dialog-foot">
          <div
            v-if="connecting"
            class="progress-track"
            role="progressbar"
            aria-label="连接进度"
            aria-valuemin="0"
            aria-valuemax="100"
            :aria-valuenow="Math.round(progress)"
          >
            <i :style="{ width: progress + '%' }" />
          </div>
          <div class="foot-row">
            <div class="foot-status" role="status">
              <template v-if="connecting">
                <span class="spinner" aria-hidden="true" />
                <span>{{ statusLabel }}</span>
              </template>
            </div>
            <div class="foot-actions">
              <button type="button" class="dbtn secondary" @click="emit('close')">取消</button>
              <button
                type="submit"
                class="dbtn primary"
                :disabled="connecting"
                :data-autofocus="autoFocusPrimary ? '' : undefined"
              >
                保存并连接
              </button>
            </div>
          </div>
        </footer>
      </form>
    </div>
  </ModalFrame>
</template>

<style scoped>
.conn-dialog {
  display: flex;
  flex-direction: column;
  min-height: 0;
  max-height: calc(100vh - 24px);
  font-size: calc(var(--rfm-s, 14px) - 1px);
}

.dialog-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 18px 24px 0;
  min-height: 44px;
}

.head-title {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.dialog-head h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  line-height: 24px;
  color: var(--ink, #1c2430);
  overflow-wrap: anywhere;
}

.sim-chip {
  flex: none;
  padding: 1px 7px;
  border-radius: 999px;
  background: #eaf2fb;
  color: #5f7c9c;
  font-size: 11px;
  line-height: 18px;
  white-space: nowrap;
}

.icon-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  color: #647082;
}

.icon-btn:hover {
  background: #f0f0f0;
  color: #1c2430;
}

.icon-btn:focus-visible,
.dbtn:focus-visible,
.tinput:focus-visible,
.radio input:focus-visible + .radio-dot,
.check input:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

.dialog-form {
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-height: 0;
}

.dialog-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 22px 24px 0;
  overscroll-behavior: contain;
}

.form-row {
  display: grid;
  grid-template-columns: 92px minmax(0, 1fr);
  align-items: start;
  margin-top: 18px;
}

.form-row.first {
  margin-top: 0;
}

.field-label {
  display: flex;
  align-items: center;
  height: 36px;
  flex: none;
  font-size: 14px;
  line-height: 20px;
  color: var(--ink, #1c2430);
}

.field-control {
  min-width: 0;
}

.tinput {
  display: block;
  width: 100%;
  height: 36px;
  padding: 0 11px;
  border: 1px solid #d5dfeb;
  border-radius: 10px;
  background: #fff;
  color: var(--ink, #1c2430);
  font: inherit;
  font-size: 14px;
  line-height: 22px;
  user-select: text;
  transition: border-color 0.12s ease, box-shadow 0.12s ease;
}

.tinput::placeholder {
  color: #a3aebb;
}

.tinput:hover:not(:disabled):not(.readonly) {
  border-color: #b8c7da;
}

.tinput:focus {
  border-color: #4082ee;
  box-shadow: 0 0 0 2px #dceaff;
}

.tinput.invalid {
  border-color: #c0392b;
}

.tinput:disabled {
  background: #f0f5fa;
  color: #7c8898;
  cursor: default;
}

.tinput.readonly {
  background: #f7fafd;
  color: #44546b;
  cursor: default;
}

.tinput.demo-secret {
  padding-right: 54px;
  color: #8a97a8;
}

.tinput.demo-secret::placeholder {
  color: #8a97a8;
  opacity: 1;
}

.input-wrap {
  position: relative;
  min-width: 0;
}

.readonly-tag {
  position: absolute;
  top: 50%;
  right: 8px;
  transform: translateY(-50%);
  padding: 1px 6px;
  border-radius: 5px;
  background: #eaf2fb;
  color: #5f7c9c;
  font-size: 11px;
  line-height: 18px;
  pointer-events: none;
}

.host-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 132px;
  gap: 13px;
  align-items: start;
  min-width: 0;
}

.port-col {
  min-width: 0;
}

.port-label {
  display: none;
}

.key-row {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.key-row .tinput {
  flex: 1 1 auto;
  min-width: 0;
}

.browse-btn {
  flex: none;
  padding: 0 12px;
}

.field-error {
  margin: 4px 0 0;
  color: #c0392b;
  font-size: 12px;
  line-height: 16px;
  overflow-wrap: anywhere;
}

.field-hint {
  margin: 4px 0 0;
  color: #647082;
  font-size: 12px;
  line-height: 16px;
  overflow-wrap: anywhere;
}

.radio-group {
  display: flex;
  align-items: center;
  gap: 38px;
  min-height: 36px;
  flex-wrap: wrap;
}

.radio {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--ink, #1c2430);
  cursor: pointer;
  white-space: nowrap;
}

.radio input {
  position: absolute;
  inset: 0;
  opacity: 0;
  margin: 0;
  cursor: inherit;
}

.radio-dot {
  display: block;
  width: 14px;
  height: 14px;
  flex: none;
  border: 2px solid #8a8a8a;
  border-radius: 50%;
  background: #fff;
  box-sizing: border-box;
}

.radio.on .radio-dot {
  border: 4px solid var(--blue, #1676d2);
}

.radio.disabled {
  color: #a3aebb;
  cursor: default;
}

.radio.disabled .radio-dot {
  border-color: #c5cfdb;
}

.check-row {
  margin-top: 12px;
  align-items: center;
}

.check {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 24px;
  color: var(--ink, #1c2430);
  cursor: pointer;
}

.check input {
  width: 14px;
  height: 14px;
  margin: 0;
  accent-color: var(--blue, #1676d2);
  cursor: inherit;
}

.check input:disabled {
  cursor: default;
}

.check input:disabled + span {
  color: #a3aebb;
}

.helper {
  margin: 10px 0 0;
  padding-left: 92px;
  color: #647082;
  font-size: 12px;
  line-height: 16px;
  overflow-wrap: anywhere;
}

.form-error {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 16px;
  padding: 8px 12px;
  border: 1px solid #f1b8b4;
  border-radius: 10px;
  background: #fdecec;
  color: #c0392b;
  font-size: 13px;
  line-height: 18px;
  overflow-wrap: anywhere;
}

.form-error :deep(.conn-glyph) {
  flex: none;
}

.dialog-foot {
  flex: none;
  padding: 18px 24px 22px;
}

.progress-track {
  height: 3px;
  margin-bottom: 12px;
  overflow: hidden;
  border-radius: 3px;
  background: #e0e7f1;
}

.progress-track i {
  display: block;
  height: 100%;
  border-radius: 3px;
  background: var(--blue, #1676d2);
  transition: width 0.25s ease;
}

.foot-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}

.foot-status {
  flex: 1 1 120px;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 7px;
  color: #647082;
  font-size: 13px;
  line-height: 18px;
}

.spinner {
  width: 14px;
  height: 14px;
  flex: none;
  border: 2px solid #cfe1f8;
  border-top-color: var(--blue, #1676d2);
  border-radius: 50%;
  animation: conn-spin 0.8s linear infinite;
}

@keyframes conn-spin {
  to {
    transform: rotate(360deg);
  }
}

.foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
  flex-wrap: wrap;
}

.dbtn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 36px;
  min-width: 84px;
  padding: 0 20px;
  border-radius: 10px;
  font: inherit;
  font-size: 14px;
  font-weight: 500;
  white-space: nowrap;
  transition: background-color 0.12s ease, border-color 0.12s ease, color 0.12s ease;
}

.dbtn.secondary {
  border: 1px solid #dce2eb;
  background: #fff;
  color: var(--ink, #1c2430);
}

.dbtn.secondary:hover:not(:disabled) {
  background: #f2f7fc;
}

.dbtn.primary {
  border: 1px solid var(--blue, #1676d2);
  background: var(--blue, #1676d2);
  color: #fff;
}

.dbtn.primary:hover:not(:disabled) {
  border-color: #1266b8;
  background: #1266b8;
}

.dbtn:disabled {
  border-color: #dce5ef;
  background: #f0f5fa;
  color: #a3aebb;
  cursor: default;
}

@media (max-width: 560px) {
  .dialog-head {
    padding: 14px 16px 0;
  }

  .dialog-body {
    padding: 18px 16px 0;
  }

  .dialog-foot {
    padding: 14px 16px 16px;
  }

  .form-row {
    grid-template-columns: minmax(0, 1fr);
    margin-top: 14px;
    row-gap: 5px;
  }

  .form-row.first {
    margin-top: 0;
  }

  .field-label {
    height: auto;
  }

  .host-grid {
    grid-template-columns: minmax(0, 1fr) 96px;
    gap: 10px;
  }

  .helper {
    padding-left: 0;
  }

  .radio-group {
    gap: 26px;
  }

  .dbtn {
    padding: 0 15px;
    min-width: 72px;
  }

  .browse-btn {
    padding: 0 10px;
  }
}

@media (max-width: 360px) {
  .form-row.check-row {
    grid-template-columns: minmax(0, 1fr);
  }

  .form-row.check-row .field-label {
    display: none;
  }
}
</style>
