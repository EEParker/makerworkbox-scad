import { beforeEach, expect, test, vi } from 'vitest';

const { check, ask, notify, state } = vi.hoisted(() => ({
  check: vi.fn(),
  ask: vi.fn(),
  notify: vi.fn(),
  state: { open: { file: { dirty: false } } },
}));
vi.mock('@tauri-apps/plugin-updater', () => ({ check }));
vi.mock('../src/store.ts', () => ({ ask, notify, useApp: { getState: () => state, setState: vi.fn() } }));

const root = { inert: false };
const update = { version: '0.1.2', download: vi.fn(), install: vi.fn(), close: vi.fn() };
beforeEach(() => {
  vi.resetModules();
  vi.resetAllMocks();
  state.open.file.dirty = false;
  vi.stubGlobal('document', { getElementById: () => root });
  vi.stubGlobal('localStorage', { getItem: vi.fn(), setItem: vi.fn(), removeItem: vi.fn() });
  check.mockResolvedValue(update);
  update.close.mockResolvedValue(undefined);
  ask.mockResolvedValue('');
});

test('automatic checks only notify and respect the daily interval', async () => {
  const { checkUpdates } = await import('../src/host/updates.ts');
  await checkUpdates(true);
  expect(notify).toHaveBeenCalledWith(expect.stringContaining('0.1.2'));
  const { useApp } = await import('../src/store.ts');
  expect(useApp.setState).toHaveBeenCalledWith({ availableUpdate: update.version });
  expect(localStorage.removeItem).toHaveBeenCalled();
  expect(ask).not.toHaveBeenCalled();
  expect(update.close).toHaveBeenCalledOnce();
  check.mockResolvedValueOnce(null);
  await checkUpdates(true);
  expect(useApp.setState).toHaveBeenLastCalledWith({ availableUpdate: undefined });
  expect(localStorage.setItem).toHaveBeenCalled();
  vi.mocked(localStorage.getItem).mockReturnValue(String(Date.now()));
  await checkUpdates(true);
  expect(check).toHaveBeenCalledTimes(2);
});

test('cancellation and unsaved changes both prevent downloads', async () => {
  const { checkUpdates } = await import('../src/host/updates.ts');
  ask.mockResolvedValueOnce(undefined);
  await checkUpdates();
  state.open.file.dirty = true;
  await checkUpdates();
  expect(ask).toHaveBeenCalledOnce();
  expect(update.download).not.toHaveBeenCalled();
  expect(update.close).toHaveBeenCalledTimes(2);
});

test('edits made during download prevent installation', async () => {
  const { checkUpdates } = await import('../src/host/updates.ts');
  update.download.mockImplementation(() => (state.open.file.dirty = true));
  await checkUpdates();
  expect(update.install).not.toHaveBeenCalled();
  expect(update.close).toHaveBeenCalledOnce();
});

test('verification failures stop installation and allow a retry', async () => {
  const { checkUpdates } = await import('../src/host/updates.ts');
  update.download.mockRejectedValueOnce(new Error('Invalid signature'));
  await checkUpdates();
  expect(update.install).not.toHaveBeenCalled();
  expect(notify).toHaveBeenCalledWith(expect.stringContaining('Invalid signature'), 'error');
  update.install.mockImplementation(() => expect(root.inert).toBe(true));
  await checkUpdates();
  expect(update.install).toHaveBeenCalledOnce();
  expect(root.inert).toBe(false);
});

test('offline startup is quiet and manual checks explain failures', async () => {
  const { checkUpdates } = await import('../src/host/updates.ts');
  check.mockRejectedValue('offline');
  await checkUpdates(true);
  expect(notify).not.toHaveBeenCalled();
  await checkUpdates();
  expect(notify).toHaveBeenCalledWith(expect.stringContaining('offline'), 'error');
});
