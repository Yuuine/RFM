import { describe, expect, it } from 'vitest';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import {
  DEMO_KEY_PATH,
  DEMO_PASSPHRASE_PLACEHOLDER,
  DEMO_PASSWORD_PLACEHOLDER,
  FAILED_TIMEOUT_HOST,
  LAB_SAVED_FINGERPRINT,
  abbreviateFingerprint,
  createConnections,
  demoFingerprint,
} from '../../model/connections';
import type { ConnectionsStore } from '../../model/connections';
import ConnectionDialog from './ConnectionDialog.vue';
import ConnectionsPage from './ConnectionsPage.vue';
import DeleteDialog from './DeleteDialog.vue';
import HostKeyDialog from './HostKeyDialog.vue';

function dialogApp(store: ConnectionsStore) {
  if (!store.dialog) throw new Error('expected open dialog');
  return createSSRApp(ConnectionDialog, {
    store,
    state: store.dialog,
    profiles: store.profiles,
    servers: store.servers,
    pending: store.pending,
  });
}

function runUntil(store: ConnectionsStore, predicate: () => boolean, limit = 60): void {
  for (let i = 0; i < limit && !predicate(); i += 1) store.tick();
  expect(predicate()).toBe(true);
}

function autofocusButtonText(html: string): string {
  const match = /<button[^>]*data-autofocus[^>]*>([\s\S]*?)<\/button>/.exec(html);
  return (match?.[1] ?? '').replace(/\s+/g, '');
}

describe('ConnectionsPage', () => {
  it('renders saved demo connections, recent cards and simulation notes without real inputs', async () => {
    const html = await renderToString(
      createSSRApp(ConnectionsPage, { servers: ['serve1', 'dev-box'] }),
    );
    expect(html).toContain('aria-label="连接"');
    expect(html).toContain('最近连接');
    expect(html).toContain('已保存的连接');
    expect(html).toContain('新建连接');
    expect(html).toContain('serve1');
    expect(html).toContain('dev-box');
    expect(html).toContain('lab');
    expect(html).toContain('demo@192.0.2.10:22');
    expect(html).toContain('demo@192.0.2.21:22');
    expect(html).toContain('demo@192.0.2.30:2222');
    expect(html).toContain('2026-12-31 20:15');
    expect(html).toContain('上次连接 · 2026-12-31 19:42');
    expect(html).toContain('已打开');
    expect(html).toContain('内存模拟');
    expect(html).toContain('纯内存演示：不联网，不读取真实凭据或文件。');
    expect(html).not.toContain('192.0.2.99');
    expect(html).not.toContain('lab 演示指纹变更');
    expect(html).not.toContain('type="file"');
    expect(html).not.toContain('type="password"');

    const topButton =
      /<button[^>]*class="new-btn primary"[^>]*>[\s\S]*?<\/button>/.exec(html)?.[0] ?? '';
    expect(topButton).toContain('新建连接');
    expect(topButton).toContain('M12 4v16M4 12h16');
    expect(html.match(/class="new-btn primary"/g) ?? []).toHaveLength(1);
    expect(html).toContain('aria-label="切换到 serve1"');
    expect(html).toContain('aria-label="切换到 dev-box"');
    expect(html).toContain('aria-label="连接到 lab"');
    expect(html).toContain('title="切换到 serve1"');
    expect(html).toContain('title="切换到 dev-box"');
    expect(html).toContain('切换到 serve1（最近连接）');
    expect(html.match(/>切换<\/button>/g) ?? []).toHaveLength(2);
    expect(html.match(/>连接<\/button>/g) ?? []).toHaveLength(1);
  });

  it('emits connect for an already-open row so the shell can activate its existing tab', () => {
    const servers: string[] = [];
    const store = createConnections({ connect: (server) => servers.push(server) });
    store.setServers(['serve1', 'dev-box']);
    store.connectProfile('p-serve1');
    expect(servers).toEqual(['serve1']);
    store.connectProfile('p-dev-box');
    expect(servers).toEqual(['serve1', 'dev-box']);
  });
});

describe('ConnectionDialog', () => {
  it('renders disabled read-only password placeholders and never accepts real secrets', async () => {
    const store = createConnections();
    store.openNew();
    const html = await renderToString(dialogApp(store));
    expect(html).toContain('新建连接');
    expect(html).toContain('内存模拟');
    expect(html).toContain('认证方式');
    expect(html).toContain('记住密码（仅内存模拟）');
    expect(html).toContain(DEMO_PASSWORD_PLACEHOLDER);
    const passwordTag = html.match(/<input[^>]*id="conn-dialog-password"[^>]*>/)?.[0] ?? '';
    expect(passwordTag).toContain('type="text"');
    expect(passwordTag).toContain('disabled');
    expect(passwordTag).toContain('readonly');
    expect(passwordTag).toContain(DEMO_PASSWORD_PLACEHOLDER);
    expect(passwordTag).not.toContain('type="password"');
    expect(html).not.toContain('type="file"');
    expect(html).not.toContain('浏览…');
  });

  it('switches to the private-key demo with a fixed sample path and read-only passphrase', async () => {
    const store = createConnections();
    store.openNew();
    store.setDialogAuth('private-key');
    let html = await renderToString(dialogApp(store));
    expect(html).toContain('私钥文件');
    expect(html).toContain('填入示例');
    expect(html).toContain('仅使用固定示例路径，不读取本机文件');
    expect(html).toContain('记住口令（仅内存模拟）');
    expect(html).toContain(DEMO_PASSPHRASE_PLACEHOLDER);
    const passphraseTag = html.match(/<input[^>]*id="conn-dialog-passphrase"[^>]*>/)?.[0] ?? '';
    expect(passphraseTag).toContain('disabled');
    expect(passphraseTag).toContain('readonly');
    expect(passphraseTag).toContain(DEMO_PASSPHRASE_PLACEHOLDER);
    const keyTag = html.match(/<input[^>]*id="conn-dialog-key"[^>]*>/)?.[0] ?? '';
    expect(keyTag).toContain('readonly');
    expect(keyTag).not.toContain('disabled');
    expect(keyTag).not.toContain('type="file"');

    store.fillSampleKey();
    html = await renderToString(dialogApp(store));
    const filledKeyTag = html.match(/<input[^>]*id="conn-dialog-key"[^>]*>/)?.[0] ?? '';
    expect(filledKeyTag).toContain(DEMO_KEY_PATH);
    expect(store.dialog?.draft.keyPath).toBe(DEMO_KEY_PATH);
  });

  it('shows connect mode, progress, host-key waiting and preserved errors', async () => {
    const connectStore = createConnections();
    connectStore.connectProfile('p-lab');
    const connectHtml = await renderToString(dialogApp(connectStore));
    expect(connectHtml).toContain('连接到 lab');
    const submitTag = connectHtml.match(/<button[^>]*type="submit"[^>]*>/)?.[0] ?? '';
    expect(submitTag).toContain('data-autofocus');
    expect(submitTag).not.toContain('disabled');

    connectStore.submitDialog();
    let html = await renderToString(dialogApp(connectStore));
    expect(html).toContain('正在连接…');
    expect(html).toContain('role="progressbar"');
    expect(html).toContain('aria-valuenow="8"');
    const busySubmit = html.match(/<button[^>]*type="submit"[^>]*>/)?.[0] ?? '';
    expect(busySubmit).toContain('disabled');
    const hostTag = html.match(/<input[^>]*id="conn-dialog-host"[^>]*>/)?.[0] ?? '';
    expect(hostTag).toContain('disabled');

    runUntil(connectStore, () => connectStore.hostKey !== null);
    html = await renderToString(dialogApp(connectStore));
    expect(connectStore.pending?.phase).toBe('hostkey');
    expect(html).toContain('正在等待确认主机指纹…');
    expect(html).toContain('aria-valuenow="48"');

    const timeoutStore = createConnections();
    timeoutStore.openNew();
    timeoutStore.dialog!.draft.name = 'slow';
    timeoutStore.dialog!.draft.host = FAILED_TIMEOUT_HOST;
    timeoutStore.dialog!.draft.username = 'demo';
    timeoutStore.submitDialog();
    runUntil(timeoutStore, () => timeoutStore.pending === null);
    html = await renderToString(dialogApp(timeoutStore));
    expect(html).toContain('连接超时，请检查主机地址或网络');
    expect(html).toContain('role="alert"');
    const keptHost = html.match(/<input[^>]*id="conn-dialog-host"[^>]*>/)?.[0] ?? '';
    expect(keptHost).toContain(`value="${FAILED_TIMEOUT_HOST}"`);
    expect(keptHost).not.toContain('disabled');
  });
});

describe('HostKeyDialog', () => {
  it('renders the first-contact confirmation with default focus on cancel', async () => {
    const store = createConnections();
    store.openNew();
    store.dialog!.draft.name = 'hostkey';
    store.dialog!.draft.host = '192.0.2.60';
    store.dialog!.draft.username = 'demo';
    store.submitDialog();
    runUntil(store, () => store.hostKey !== null);
    expect(store.hostKey?.kind).toBe('unknown');
    const html = await renderToString(createSSRApp(HostKeyDialog, { prompt: store.hostKey! }));
    expect(html).toContain('确认主机指纹');
    expect(html).toContain('首次连接到 192.0.2.60:22，无法验证服务器身份。');
    expect(html).toContain('密钥指纹（SHA256）');
    expect(html).toContain(demoFingerprint('192.0.2.60', 22));
    expect(html).toContain('请与服务器管理员核对指纹后再继续。');
    expect(html).toContain('取消');
    expect(html).toContain('信任并保存');
    expect(autofocusButtonText(html)).toBe('取消');
  });

  it('renders the changed-key warning, abbreviated comparison and two-step update', async () => {
    const store = createConnections();
    store.connectProfile('p-lab');
    store.submitDialog();
    runUntil(store, () => store.hostKey !== null);
    let html = await renderToString(createSSRApp(HostKeyDialog, { prompt: store.hostKey! }));
    expect(html).toContain('主机指纹已变更');
    expect(html).toContain('已保存');
    expect(html).toContain('当前');
    expect(html).toContain(abbreviateFingerprint(LAB_SAVED_FINGERPRINT));
    expect(html).toContain(abbreviateFingerprint(demoFingerprint('192.0.2.30', 2222)));
    expect(html).toContain('连接已中断。');
    expect(html).toContain('如无法确认原因，请先断开连接并联系服务器管理员。');
    expect(html).toContain('更新指纹并继续');
    expect(html).toContain('断开（推荐）');
    expect(autofocusButtonText(html)).toBe('断开（推荐）');

    store.pressHostKeyPrimary();
    expect(store.hostKey?.armed).toBe(true);
    html = await renderToString(createSSRApp(HostKeyDialog, { prompt: store.hostKey! }));
    expect(html).toContain('确认更新并继续');
    expect(html).not.toContain('更新指纹并继续');
  });
});

describe('DeleteDialog', () => {
  it('renders the confirmation copy and safe default focus', async () => {
    const html = await renderToString(createSSRApp(DeleteDialog, { name: 'lab' }));
    expect(html).toContain('删除连接');
    expect(html).toContain('确定要删除连接“lab”吗？');
    expect(html).toContain('模拟保存的密码或口令也会一并清除，此操作不可恢复。');
    expect(html).toContain('取消');
    expect(html).toContain('删除');
    expect(autofocusButtonText(html)).toBe('取消');
  });
});
