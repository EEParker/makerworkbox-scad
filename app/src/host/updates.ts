import { check } from '@tauri-apps/plugin-updater';
import { version } from '../../package.json';
import { ask, notify, useApp } from '../store.ts';

const lastCheck = `scad.lastUpdateCheck.${version}`;
let busy = false;
let installed = false;

function ready() {
  const { open, question, dialog } = useApp.getState();
  if (Object.values(open).some((file) => file.dirty)) {
    notify('Save or close all changed files before updating.', 'error');
    return false;
  }
  return !question && !dialog;
}

export async function checkUpdates(background = false) {
  if (installed) return notify('Restart the app to finish updating.');
  if (busy) {
    if (!background) notify('An update check is already in progress.');
    return;
  }
  busy = true;
  try {
    const elapsed = Date.now() - Number(localStorage.getItem(lastCheck));
    if (background && elapsed >= 0 && elapsed < 86_400_000) return;
    if (!background) notify('Checking for updates…');
    const update = await check({ timeout: 15000 });
    try {
      useApp.setState({ availableUpdate: update?.version });
      // Recheck pending updates after a restart so the install button stays discoverable.
      if (update) localStorage.removeItem(lastCheck);
      else localStorage.setItem(lastCheck, String(Date.now()));
      if (!update) {
        if (!background) notify(`Version ${version} is up to date.`);
        return;
      }
      if (background) {
        notify(`Version ${update.version} is available. Select Update on the toolbar to install it.`);
        return;
      }
      if (!ready()) return;
      const answer = await ask({
        text: `Update from ${version} to ${update.version}?`,
        details: update.body?.slice(0, 4000),
        action: 'Download and install',
      });
      if (answer === undefined) return;
      notify('Downloading and verifying the update…');
      await update.download(undefined, { timeout: 300000 });
      // Windows exits immediately on installation. Edits can occur during the download.
      if (!ready()) return;
      const root = document.getElementById('root')!;
      root.inert = true;
      try {
        await update.install();
        installed = true;
        notify('Update installed. Restart the app to use the new version.');
      } finally {
        root.inert = false;
      }
    } finally {
      await update?.close().catch(() => {});
    }
  } catch (error) {
    if (!background) notify(`Update failed. ${String(error)}`, 'error');
  } finally {
    busy = false;
  }
}
