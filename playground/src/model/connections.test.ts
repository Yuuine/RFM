import { describe, expect, it } from 'vitest';
import { isReactive } from 'vue';
import {
  DEMO_KEY_PATH,
  FAILED_AUTH_HOST,
  FAILED_TIMEOUT_HOST,
  LAB_SAVED_FINGERPRINT,
  abbreviateFingerprint,
  createConnections,
  demoFingerprint,
  emptyDraft,
  formatEndpoint,
  phaseLabel,
  recentProfiles,
  validateDraft,
} from './connections';
import type { ConnectionsStore } from './connections';

function setup(servers: string[] = []) {
  const events = {
    connect: [] as string[],
    notify: [] as string[],
    cancel: 0,
  };
  const store = createConnections({
    connect: (server) => events.connect.push(server),
    notify: (text) => events.notify.push(text),
    cancel: () => {
      events.cancel += 1;
    },
  });
  store.setServers(servers);
  return { store, events };
}

function runUntil(
  store: ConnectionsStore,
  predicate: () => boolean,
  limit = 60,
): void {
  for (let i = 0; i < limit && !predicate(); i += 1) {
    store.tick();
  }
  expect(predicate()).toBe(true);
}

function profileNamed(store: ConnectionsStore, name: string) {
  const profile = store.profiles.find((item) => item.name === name);
  expect(profile).toBeTruthy();
  return profile!;
}

function addProfile(
  store: ConnectionsStore,
  values: {
    name: string;
    host: string;
    username?: string;
    rememberPassword?: boolean;
    auth?: 'password' | 'private-key';
  },
): void {
  store.openNew();
  expect(store.dialog).toBeTruthy();
  const draft = store.dialog!.draft;
  draft.name = values.name;
  draft.host = values.host;
  draft.username = values.username ?? 'demo';
  if (values.auth === 'private-key') {
    store.setDialogAuth('private-key');
    store.fillSampleKey();
  } else if (values.rememberPassword !== undefined) {
    draft.rememberPassword = values.rememberPassword;
  }
}

describe('connections model', () => {
  it('creates isolated reactive demo data with reserved example addresses', () => {
    const store = createConnections();
    const other = createConnections();
    expect(isReactive(store)).toBe(true);
    expect(store.profiles.map((profile) => profile.name)).toEqual(['serve1', 'dev-box', 'lab']);
    expect(store.profiles.map((profile) => profile.username)).toEqual(['demo', 'demo', 'demo']);
    for (const profile of store.profiles) {
      expect(profile.host).toMatch(/^192\.0\.2\.\d+$/);
      expect(Object.keys(profile)).not.toContain('password');
    }
    const serve = profileNamed(store, 'serve1');
    expect(serve).toMatchObject({
      host: '192.0.2.10',
      port: 22,
      auth: 'password',
      keyPath: '',
      rememberPassword: true,
    });
    const dev = profileNamed(store, 'dev-box');
    expect(dev).toMatchObject({
      host: '192.0.2.21',
      port: 22,
      auth: 'private-key',
      keyPath: DEMO_KEY_PATH,
      rememberPassphrase: true,
    });
    expect(DEMO_KEY_PATH).toContain('demo');
    const lab = profileNamed(store, 'lab');
    expect(lab.host).toBe('192.0.2.30');
    expect(lab.port).toBe(2222);
    expect(lab.rememberPassword).toBe(false);

    expect(recentProfiles(store.profiles).map((profile) => profile.name)).toEqual([
      'serve1',
      'dev-box',
    ]);
    expect(store.knownHosts['192.0.2.30:2222']).toMatchObject({
      fingerprint: LAB_SAVED_FINGERPRINT,
      changed: true,
    });
    expect(store.knownHosts['192.0.2.30:2222']?.current).toBe(demoFingerprint('192.0.2.30', 2222));
    expect(demoFingerprint('192.0.2.30', 2222)).not.toBe(LAB_SAVED_FINGERPRINT);
    expect(demoFingerprint('192.0.2.40', 22)).toBe(demoFingerprint('192.0.2.40', 22));
    expect(demoFingerprint('192.0.2.40', 22)).toMatch(/^SHA256:[A-Za-z0-9+/]{43}$/);

    store.profiles[0]!.name = 'changed';
    store.knownHosts['192.0.2.10:22'] = { fingerprint: 'other' };
    expect(other.profiles[0]?.name).toBe('serve1');
    expect(other.knownHosts['192.0.2.10:22']?.fingerprint).not.toBe('other');
  });

  it('formats endpoints, fingerprints and phase labels like the native client', () => {
    expect(formatEndpoint('192.0.2.10', 22)).toBe('192.0.2.10:22');
    expect(formatEndpoint('::1', 22)).toBe('[::1]:22');
    expect(
      abbreviateFingerprint(
        'SHA256:7f3c9a2e41b8f6a2e5b9c3d7f1a0e6b2c4d5e8f9a0b1c2d0c41d',
      ),
    ).toBe('SHA256:7f3c9a2e41b8…d0c41d');
    expect(abbreviateFingerprint('SHA256:short')).toBe('SHA256:short');
    expect(abbreviateFingerprint('MD5:0123456789abcdef')).toBe('MD5:0123456789abcdef');
    expect(phaseLabel('connecting')).toBe('正在连接…');
    expect(phaseLabel('hostkey')).toBe('正在等待确认主机指纹…');
    expect(phaseLabel('authenticating')).toBe('正在认证…');
  });

  it('validates drafts with native Chinese messages and example-host rules', () => {
    const profiles = createConnections().profiles;
    const empty = validateDraft(emptyDraft(), profiles);
    expect(empty.valid).toBe(false);
    expect(empty.errors).toEqual({ host: '请输入主机地址', username: '请输入用户名' });

    const invalidHost = validateDraft(
      { ...emptyDraft(), name: '', host: '10.0.0.8', port: '22', username: 'demo' },
      profiles,
    );
    expect(invalidHost.errors.host).toBe('演示仅接受示例地址（192.0.2.x 或 *.example）');
    expect(
      validateDraft({ ...emptyDraft(), host: 'bad host', username: 'demo' }, profiles).errors.host,
    ).toBe('主机地址不能包含空格');
    expect(
      validateDraft({ ...emptyDraft(), host: '192.0.2.256', username: 'demo' }, profiles).errors
        .host,
    ).toContain('演示仅接受示例地址');

    for (const port of ['0', '65536', 'abc', '22.5', '']) {
      const result = validateDraft(
        { ...emptyDraft(), host: '192.0.2.40', port, username: 'demo' },
        profiles,
      );
      expect(result.errors.port).toBeTruthy();
    }
    expect(
      validateDraft({ ...emptyDraft(), host: '192.0.2.40', username: 'bad user' }, profiles).errors
        .username,
    ).toBe('用户名不能包含空格');
    expect(
      validateDraft({ ...emptyDraft(), host: '192.0.2.40', username: '' }, profiles).errors.username,
    ).toBe('请输入用户名');

    const privateKey = validateDraft(
      {
        ...emptyDraft(),
        name: 'keybox',
        host: 'server.example.com',
        username: 'demo',
        auth: 'private-key',
      },
      profiles,
    );
    expect(privateKey.errors.keyPath).toBe('请选择私钥文件');

    const valid = validateDraft(
      {
        ...emptyDraft(),
        name: '',
        host: '192.0.2.40',
        port: '22',
        username: 'demo',
        auth: 'private-key',
        keyPath: DEMO_KEY_PATH,
      },
      profiles,
    );
    expect(valid.valid).toBe(true);
    expect(valid.normalized).toEqual({
      name: 'demo@192.0.2.40',
      host: '192.0.2.40',
      port: 22,
      username: 'demo',
      keyPath: DEMO_KEY_PATH,
    });

    const duplicate = validateDraft(
      { ...emptyDraft(), name: 'SERVE1', host: '192.0.2.40', username: 'demo' },
      profiles,
    );
    expect(duplicate.nameError).toBe('已存在同名连接');
    expect(
      validateDraft(
        { ...emptyDraft(), name: 'renamed', host: '192.0.2.10', username: 'demo' },
        profiles,
        'p-serve1',
        true,
      ).nameError,
    ).toBe('已连接的服务器不能改名，请先关闭对应标签页');
    expect(
      validateDraft(
        { ...emptyDraft(), name: 'serve1', host: '192.0.2.10', username: 'demo' },
        profiles,
        'p-serve1',
        true,
      ).valid,
    ).toBe(true);
  });

  it('switches directly to already-open servers without starting a connection', () => {
    const { store, events } = setup(['serve1', 'dev-box']);
    store.connectProfile('p-serve1');
    expect(store.pending).toBeNull();
    expect(store.dialog).toBeNull();
    expect(events.connect).toEqual(['serve1']);
    expect(events.notify).toEqual(['已切换到 serve1']);
  });

  it('connects a saved password profile through progress and records last used', () => {
    const { store, events } = setup([]);
    store.connectProfile('p-serve1');
    expect(store.dialog).toBeNull();
    expect(store.pending).toMatchObject({
      name: 'serve1',
      endpoint: '192.0.2.10:22',
      source: 'home',
      phase: 'connecting',
    });
    expect(events.connect).toEqual([]);
    runUntil(store, () => events.connect.length === 1);
    expect(events.connect).toEqual(['serve1']);
    expect(store.pending).toBeNull();
    expect(store.hostKey).toBeNull();
    expect(events.notify).toContain('已连接 serve1');
    const serve = profileNamed(store, 'serve1');
    expect(serve.lastUsedAt).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);
    expect(recentProfiles(store.profiles)[0]?.name).toBe('serve1');
  });

  it('opens the connect dialog for profiles without a saved password, then handles changed key', () => {
    const { store, events } = setup([]);
    store.connectProfile('p-lab');
    expect(store.pending).toBeNull();
    expect(store.dialog?.mode).toBe('connect');
    expect(store.dialog?.profileId).toBe('p-lab');
    expect(store.dialog?.draft).toMatchObject({
      name: 'lab',
      host: '192.0.2.30',
      port: '2222',
      username: 'demo',
      auth: 'password',
      rememberPassword: false,
    });

    store.submitDialog();
    expect(store.dialog?.connecting).toBe(true);
    expect(store.pending?.source).toBe('dialog');

    runUntil(store, () => store.hostKey !== null);
    expect(store.pending?.phase).toBe('hostkey');
    expect(store.hostKey).toMatchObject({
      profileId: 'p-lab',
      name: 'lab',
      endpoint: '192.0.2.30:2222',
      kind: 'changed',
      armed: false,
      savedFingerprint: LAB_SAVED_FINGERPRINT,
    });
    expect(abbreviateFingerprint(store.hostKey!.savedFingerprint!)).toContain('…');
    expect(store.hostKey!.currentFingerprint).toBe(demoFingerprint('192.0.2.30', 2222));
    expect(events.connect).toEqual([]);

    store.pressHostKeyPrimary();
    expect(store.hostKey?.armed).toBe(true);
    expect(store.pending?.phase).toBe('hostkey');
    expect(events.connect).toEqual([]);

    store.pressHostKeyPrimary();
    expect(store.hostKey).toBeNull();
    expect(store.pending?.phase).toBe('authenticating');
    runUntil(store, () => events.connect.length === 1);
    expect(events.connect).toEqual(['lab']);
    expect(store.dialog).toBeNull();
    expect(store.knownHosts['192.0.2.30:2222']).toEqual({
      fingerprint: demoFingerprint('192.0.2.30', 2222),
    });

    store.connectProfile('p-lab');
    expect(store.dialog?.mode).toBe('connect');
    store.dialog!.draft.rememberPassword = true;
    store.submitDialog();
    runUntil(store, () => store.pending === null && store.dialog === null);
    expect(events.connect).toEqual(['lab', 'lab']);
    expect(profileNamed(store, 'lab').rememberPassword).toBe(true);

    store.connectProfile('p-lab');
    expect(store.pending?.source).toBe('home');
    expect(store.hostKey).toBeNull();
  });

  it('cancels first-contact or changed host keys without trusting or connecting', () => {
    const { store, events } = setup([]);
    store.connectProfile('p-lab');
    store.submitDialog();
    runUntil(store, () => store.hostKey !== null);
    store.cancelHostKey();
    expect(events.cancel).toBe(1);
    expect(events.connect).toEqual([]);
    expect(store.pending).toBeNull();
    expect(store.hostKey).toBeNull();
    expect(store.dialog).toBeTruthy();
    expect(store.dialog?.connecting).toBe(false);
    expect(store.dialog?.formError).toBe('已取消主机密钥确认，连接已中止');
    expect(store.knownHosts['192.0.2.30:2222']?.changed).toBe(true);

    const home = setup([]);
    profileNamed(home.store, 'lab').rememberPassword = true;
    home.store.connectProfile('p-lab');
    expect(home.store.pending?.source).toBe('home');
    runUntil(home.store, () => home.store.hostKey !== null);
    home.store.cancelHostKey();
    expect(home.events.cancel).toBe(1);
    expect(home.events.connect).toEqual([]);
    expect(home.store.error).toMatchObject({
      name: 'lab',
      message: '已取消主机密钥确认，连接已中止',
      kind: 'cancelled',
    });
    expect(home.events.notify).toContain('已取消主机密钥确认，连接已中止');
    expect(home.store.knownHosts['192.0.2.30:2222']?.changed).toBe(true);
  });

  it('creates a new profile, confirms an unknown fingerprint, and connects its alias', () => {
    const { store, events } = setup([]);
    store.openNew();
    expect(store.dialog?.mode).toBe('new');
    store.submitDialog();
    expect(store.dialog?.errors).toMatchObject({
      host: '请输入主机地址',
      username: '请输入用户名',
    });
    expect(store.pending).toBeNull();

    addProfile(store, { name: 'build', host: '10.0.0.5' });
    store.submitDialog();
    expect(store.dialog?.errors.host).toBe('演示仅接受示例地址（192.0.2.x 或 *.example）');

    store.dialog!.draft.host = '192.0.2.40';
    store.submitDialog();
    expect(store.dialog?.mode).toBe('edit');
    expect(store.pending?.source).toBe('dialog');
    expect(profileNamed(store, 'build').host).toBe('192.0.2.40');
    runUntil(store, () => store.hostKey !== null);
    expect(store.hostKey).toMatchObject({
      name: 'build',
      endpoint: '192.0.2.40:22',
      kind: 'unknown',
      armed: false,
      currentFingerprint: demoFingerprint('192.0.2.40', 22),
    });
    expect(store.hostKey?.savedFingerprint).toBeUndefined();
    expect(store.hostKey!.currentFingerprint).toMatch(/^SHA256:/);

    store.pressHostKeyPrimary();
    expect(store.hostKey).toBeNull();
    expect(store.pending?.phase).toBe('authenticating');
    runUntil(store, () => events.connect.length === 1);
    expect(events.connect).toEqual(['build']);
    expect(store.dialog).toBeNull();
    expect(store.knownHosts['192.0.2.40:22']).toEqual({
      fingerprint: demoFingerprint('192.0.2.40', 22),
    });
    expect(profileNamed(store, 'build').rememberPassword).toBe(true);
  });

  it('supports private-key demos with a fixed sample path and no real file access', () => {
    const { store, events } = setup([]);
    addProfile(store, { name: 'keybox', host: '192.0.2.50', auth: 'private-key' });
    const dialog = store.dialog!;
    expect(dialog.draft.auth).toBe('private-key');
    expect(dialog.draft.keyPath).toBe(DEMO_KEY_PATH);
    expect(dialog.draft.rememberPassword).toBe(true);
    expect(dialog.draft.rememberPassphrase).toBe(false);

    store.setDialogAuth('password');
    expect(dialog.draft.auth).toBe('password');
    store.fillSampleKey();
    store.setDialogAuth('private-key');
    store.toggleRemember('passphrase');
    expect(dialog.draft.rememberPassphrase).toBe(true);
    store.submitDialog();
    expect(dialog.profileId).toBeTruthy();
    expect(store.pending?.source).toBe('dialog');
    runUntil(store, () => store.hostKey !== null);
    expect(store.hostKey?.kind).toBe('unknown');
    store.pressHostKeyPrimary();
    runUntil(store, () => events.connect.length === 1);
    const keybox = profileNamed(store, 'keybox');
    expect(keybox).toMatchObject({
      auth: 'private-key',
      keyPath: DEMO_KEY_PATH,
      rememberPassword: false,
      rememberPassphrase: true,
    });

    store.openNew();
    store.setDialogAuth('private-key');
    store.dialog!.draft.name = 'nokey';
    store.dialog!.draft.host = '192.0.2.51';
    store.dialog!.draft.username = 'demo';
    store.submitDialog();
    expect(store.dialog?.errors.keyPath).toBe('请选择私钥文件');
    store.fillSampleKey();
    expect(store.dialog?.errors.keyPath).toBeUndefined();
    expect(store.dialog?.draft.keyPath).toBe(DEMO_KEY_PATH);
    expect(events.notify).toContain('已填入示例私钥路径（仅演示）');
  });

  it('shows timeout and authentication failures in the dialog and preserves inputs', () => {
    const { store, events } = setup([]);
    addProfile(store, { name: 'slow', host: FAILED_TIMEOUT_HOST, rememberPassword: false });
    store.submitDialog();
    expect(store.pending?.source).toBe('dialog');
    runUntil(store, () => store.pending === null);
    expect(store.dialog).toBeTruthy();
    expect(store.dialog?.connecting).toBe(false);
    expect(store.dialog?.formError).toBe('连接超时，请检查主机地址或网络');
    expect(store.dialog?.draft.host).toBe(FAILED_TIMEOUT_HOST);
    expect(events.connect).toEqual([]);

    store.dialog!.draft.host = FAILED_AUTH_HOST;
    store.submitDialog();
    expect(store.dialog?.formError).toBe('');
    runUntil(store, () => store.hostKey !== null);
    expect(store.hostKey?.kind).toBe('unknown');
    store.pressHostKeyPrimary();
    runUntil(store, () => store.pending === null);
    expect(store.dialog?.formError).toBe('认证失败，请检查用户名或密码');
    expect(store.dialog?.connecting).toBe(false);
    expect(store.dialog?.profileId).toBeTruthy();
    expect(events.connect).toEqual([]);

    store.dialog!.draft.host = '192.0.2.40';
    store.submitDialog();
    runUntil(store, () => store.hostKey !== null);
    expect(store.hostKey?.kind).toBe('unknown');
    store.pressHostKeyPrimary();
    runUntil(store, () => store.pending === null && store.dialog === null);
    expect(events.connect).toEqual(['slow']);
    expect(store.knownHosts[`${FAILED_AUTH_HOST}:22`]?.fingerprint).toBe(
      demoFingerprint(FAILED_AUTH_HOST, 22),
    );
  });

  it('reports home-originated failures and cancellations as banners and notifications', () => {
    const { store, events } = setup([]);
    addProfile(store, { name: 'slow', host: '192.0.2.40', rememberPassword: true });
    store.submitDialog();
    runUntil(store, () => store.hostKey !== null);
    store.pressHostKeyPrimary();
    runUntil(store, () => store.pending === null && store.dialog === null);
    expect(events.connect).toEqual(['slow']);

    profileNamed(store, 'slow').host = FAILED_TIMEOUT_HOST;
    store.connectProfile(profileNamed(store, 'slow').id);
    expect(store.pending?.source).toBe('home');
    runUntil(store, () => store.pending === null);
    expect(store.error).toMatchObject({
      name: 'slow',
      message: '连接超时，请检查主机地址或网络',
      kind: 'error',
    });
    expect(events.notify).toContain('连接超时，请检查主机地址或网络');
    store.dismissError();
    expect(store.error).toBeNull();

    store.connectProfile('p-serve1');
    expect(store.pending?.source).toBe('home');
    store.tick();
    store.cancelPending();
    expect(store.pending).toBeNull();
    expect(store.error).toMatchObject({ name: 'serve1', message: '连接已取消', kind: 'cancelled' });
    expect(events.cancel).toBe(1);
    expect(events.notify).toContain('连接已取消');
  });

  it('aborts a dialog-originated attempt when the dialog is closed or cancelled', () => {
    const { store, events } = setup([]);
    addProfile(store, { name: 'build', host: '192.0.2.40', rememberPassword: true });
    store.submitDialog();
    expect(store.pending?.source).toBe('dialog');
    store.closeDialog();
    expect(store.dialog).toBeNull();
    expect(store.pending).toBeNull();
    expect(events.cancel).toBe(1);
    expect(events.connect).toEqual([]);

    addProfile(store, { name: 'build2', host: '192.0.2.41', rememberPassword: true });
    store.submitDialog();
    expect(store.pending?.source).toBe('dialog');
    store.cancelPending();
    expect(store.dialog).toBeNull();
    expect(store.pending).toBeNull();
    expect(store.error).toBeNull();
    expect(events.cancel).toBe(2);
    expect(events.connect).toEqual([]);
  });

  it('duplicates profiles with native copy names and no saved credentials', () => {
    const { store, events } = setup(['serve1']);
    store.duplicate('p-serve1');
    const first = profileNamed(store, 'serve1 副本');
    expect(first).toMatchObject({
      host: '192.0.2.10',
      port: 22,
      username: 'demo',
      auth: 'password',
      rememberPassword: false,
      rememberPassphrase: false,
      lastUsedAt: null,
    });
    expect(first.id).not.toBe('p-serve1');
    store.duplicate('p-serve1');
    expect(profileNamed(store, 'serve1 副本 2')).toBeTruthy();
    store.duplicate('p-lab');
    expect(profileNamed(store, 'lab 副本')).toBeTruthy();
    expect(events.notify).toContain('已复制配置：serve1 副本');
    expect(recentProfiles(store.profiles).map((profile) => profile.name)).toEqual([
      'serve1',
      'dev-box',
    ]);
  });

  it('protects connected servers from deletion and renaming but allows edits and copies', () => {
    const { store, events } = setup(['serve1']);
    store.requestDelete('p-serve1');
    expect(store.deleteTarget).toBeNull();
    expect(events.notify.at(-1)).toBe('已连接的服务器不能删除，请先关闭对应标签页');

    store.openEdit('p-serve1');
    expect(store.dialog?.mode).toBe('edit');
    expect(store.dialog?.draft.name).toBe('serve1');
    store.dialog!.draft.name = 'renamed';
    store.submitDialog();
    expect(store.dialog?.nameError).toBe('已连接的服务器不能改名，请先关闭对应标签页');
    expect(store.pending).toBeNull();
    expect(profileNamed(store, 'serve1')).toMatchObject({ name: 'serve1' });

    store.dialog!.draft.name = 'serve1';
    store.dialog!.draft.username = 'ops';
    store.submitDialog();
    expect(store.pending?.source).toBe('dialog');
    runUntil(store, () => events.connect.length === 1);
    expect(events.connect).toEqual(['serve1']);
    expect(profileNamed(store, 'serve1').username).toBe('ops');

    store.setServers([]);
    store.requestDelete('p-serve1');
    expect(store.deleteTarget?.name).toBe('serve1');
    store.cancelDelete();
    expect(store.deleteTarget).toBeNull();
    expect(store.profiles.some((profile) => profile.id === 'p-serve1')).toBe(true);
  });

  it('deletes unconnected profiles after confirmation and removes them from recents', () => {
    const { store, events } = setup(['serve1', 'dev-box']);
    store.requestDelete('p-lab');
    expect(store.deleteTarget).toEqual({ id: 'p-lab', name: 'lab' });
    expect(store.profiles).toHaveLength(3);
    store.confirmDelete();
    expect(store.deleteTarget).toBeNull();
    expect(store.profiles.map((profile) => profile.name)).toEqual(['serve1', 'dev-box']);
    expect(events.notify).toContain('已删除连接：lab');

    store.requestDelete('p-dev-box');
    store.cancelDelete();
    expect(store.profiles).toHaveLength(2);

    store.requestDelete('p-dev-box');
    store.deleteTarget = { id: 'p-dev-box', name: 'dev-box' };
    store.setServers([]);
    store.confirmDelete();
    expect(store.profiles.map((profile) => profile.name)).toEqual(['serve1']);
    expect(recentProfiles(store.profiles).map((profile) => profile.name)).toEqual(['serve1']);
  });

  it('blocks deleting a profile while its connection attempt is in flight', () => {
    const { store, events } = setup([]);
    profileNamed(store, 'lab').rememberPassword = true;
    store.connectProfile('p-lab');
    expect(store.pending?.profileId).toBe('p-lab');
    store.requestDelete('p-lab');
    expect(store.deleteTarget).toBeNull();
    expect(events.notify.at(-1)).toBe('正在连接该主机，请先取消连接');
    expect(store.profiles).toHaveLength(3);
  });

  it('clears field errors as the user edits and resets state cleanly', () => {
    const { store } = setup(['serve1']);
    store.openNew();
    store.submitDialog();
    expect(store.dialog?.errors.host).toBeTruthy();
    store.dialog!.draft.host = '192.0.2.40';
    store.clearDialogError('host');
    expect(store.dialog?.errors.host).toBeUndefined();
    store.dialog!.nameError = '错误';
    store.clearDialogError('name');
    expect(store.dialog?.nameError).toBe('');
    store.dialog!.draft.username = 'demo';
    store.dialog!.draft.name = 'pending';

    store.submitDialog();
    runUntil(store, () => store.hostKey !== null);
    store.deleteTarget = { id: 'p-lab', name: 'lab' };
    store.error = { name: 'x', message: 'y', kind: 'error' };
    store.reset();
    expect(store.profiles.map((profile) => profile.name)).toEqual(['serve1', 'dev-box', 'lab']);
    expect(store.pending).toBeNull();
    expect(store.hostKey).toBeNull();
    expect(store.dialog).toBeNull();
    expect(store.deleteTarget).toBeNull();
    expect(store.error).toBeNull();
    expect(store.knownHosts['192.0.2.30:2222']?.changed).toBe(true);
    expect(store.knownHosts['192.0.2.10:22']?.fingerprint).toBe(demoFingerprint('192.0.2.10', 22));
    expect(store.servers).toEqual(['serve1']);
  });
});
