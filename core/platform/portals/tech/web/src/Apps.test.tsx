import { formatDate } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, cleanup, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { AppBuild, AppDetail, AppRelease, AppRow, StoreApp } from './api.ts';
import { Apps } from './Apps.tsx';
import { fill, gone, options, pick, press, TECH } from './fixtures.ts';

const APPS = `${TECH}/apps`;
const ONE = `${APPS}/a1`;
const at = '2026-12-18T10:00:00Z';
const app: StoreApp = { id: 'a1', name: 'Shop', platform: 'android', identifier: 'com.acme.shop', storeUrl: 'https://store.example.com/shop', minimumVersion: '1.0.0', notice: 'Please update.' };
const release = (id: string, values: Partial<AppRelease>): AppRelease => ({ id, version: '1.4.0', number: 140, track: 'production', state: 'rolling-out', percent: 20, notes: '', why: '', by: 'olga@acme.com', at, changedAt: at, ...values });
const build: AppBuild = { id: 'b1', version: '1.4.0', number: 140, environment: 'production', status: 'built', by: 'key:Build server', at, identifier: 'com.acme.shop', commit: null, url: 'https://files.example.com/a.aab', signingExpires: '2027-12-01', notes: 'Pay later' };
const rows: AppRow[] = [
  { ...app, latest: '1.3.0', devices: 8, outdated: 3, running: release('r1', {}) },
  { ...app, id: 'a2', platform: 'ios', storeUrl: null, minimumVersion: null, notice: '', latest: null, devices: 0, outdated: 0, running: null },
];
const detail: AppDetail = {
  app, canManage: true, builds: [build, { ...build, id: 'b2', version: '1.3.0', number: 130, status: 'failed', url: null, signingExpires: null, notes: null }],
  installs: { days: 30, devices: 8, outdated: 3, blocked: 1, noticed: 2, latest: '1.3.0', versions: [{ version: '1.3.0', count: 5, update: 'none' }, { version: '0.9.0', count: 1, update: 'required' }], systems: [{ name: 'Android 16', count: 8 }] },
  releases: [release('r1', {}), release('r2', { version: '1.3.0', number: 130, track: 'testing', state: 'submitted', percent: 0 }), release('r3', { version: '1.2.0', number: 120, state: 'rejected', why: 'A picture is missing.' })],
  history: [{ id: 'h1', what: 'Added', by: 'olga@acme.com', at }],
};
const fine = { verdict: 'pass', checks: [{ key: 'built', label: 'The build succeeded', state: 'pass', detail: 'It did.' }] };
const routes = { [`GET ${APPS}`]: { items: rows, canManage: true }, [`GET ${ONE}`]: detail };

async function open(answers: Parameters<typeof mockApi>[0] = {}) {
  const api = mockApi({ ...routes, ...answers });
  renderPage(<Apps title="Mobile apps" />, options());
  await userEvent.click(await screen.findByRole('button', { name: 'Open Shop, Android' }));
  const drawer = await screen.findByRole('dialog', { name: 'Shop' });
  await within(drawer).findByText('Who uses which version');
  return { api, drawer };
}

describe('Mobile apps', () => {
  it('lists the apps and adds one with a checked name', async () => {
    const api = mockApi({ ...routes, [`POST ${APPS}`]: { status: 201, body: { app } } });
    renderPage(<Apps title="Mobile apps" />, options());
    const table = await screen.findByRole('table', { name: 'Apps' });
    expect(within(table).getByText('Rolling out').closest('td')).toHaveTextContent('20%');
    expect(within(table).getByText('iPhone and iPad · com.acme.shop')).toBeInTheDocument();
    await press(document.body, 'Add an app');
    await press(await screen.findByRole('dialog'), 'Cancel');
    await gone();
    await press(document.body, 'Add an app');
    const dialog = await screen.findByRole('dialog', { name: 'Add an app' });
    fill(dialog, 'Store page', 'http://store');
    fill(dialog, 'Oldest version that still works', 'one');
    await press(dialog, 'Add');
    expect(await within(dialog).findByText('Give the app a name.')).toBeInTheDocument();
    expect(within(dialog).getByText("Use the app's name in its store, such as com.example.shop.")).toBeInTheDocument();
    expect(within(dialog).getByText('Use an address that starts with https://.')).toBeInTheDocument();
    expect(within(dialog).getByText('Use a version such as 1.4.0.')).toBeInTheDocument();
    fill(dialog, 'Name', 'Till');
    fill(dialog, 'Name in the store', 'com.acme.till');
    fill(dialog, 'Store page', '');
    fill(dialog, 'Oldest version that still works', '');
    await press(dialog, 'Add');
    await gone();
    expect(api.to(`POST ${APPS}`)[0]?.body).toEqual({ name: 'Till', platform: 'android', identifier: 'com.acme.till', storeUrl: '', minimumVersion: '', notice: '' });
  });

  it('shows one app: who uses what, its releases and builds', async () => {
    const { drawer } = await open();
    const inside = within(drawer);
    expect(within(inside.getByRole('table', { name: 'Versions' })).getByText('Must update')).toBeInTheDocument();
    expect(inside.getByText('Systems: Android 16 (8)')).toBeInTheDocument();
    expect(inside.getByText('A picture is missing.')).toBeInTheDocument();
    expect(inside.getByRole('link', { name: '1.4.0 (140)' })).toHaveAttribute('href', build.url);
    expect(inside.getByText(formatDate('2027-12-01'))).toBeInTheDocument();
    expect(inside.queryByRole('button', { name: 'Move 1.2.0 for everyone' })).not.toBeInTheDocument();
    await press(drawer, 'Close');
    await gone();
  });

  it('changes an app, and removes it after a question', async () => {
    const { api, drawer } = await open({ [`PUT ${ONE}`]: { app }, [`DELETE ${ONE}`]: null });
    await press(drawer, 'Change the app');
    const dialog = await screen.findByRole('dialog', { name: 'Change Shop' });
    fill(dialog, 'Oldest version that still works', '1.2.0');
    await press(dialog, 'Save');
    await gone('Change Shop');
    expect(api.to(`PUT ${ONE}`)[0]?.body).toEqual({ name: 'Shop', platform: 'android', identifier: 'com.acme.shop', storeUrl: app.storeUrl, minimumVersion: '1.2.0', notice: 'Please update.' });
    await press(drawer, 'Remove');
    await press(await screen.findByRole('dialog', { name: 'Remove Shop?' }), 'Cancel');
    await gone('Remove Shop?');
    await press(drawer, 'Remove');
    await press(await screen.findByRole('dialog', { name: 'Remove Shop?' }), 'Remove');
    expect(await screen.findByText('Removed.')).toBeInTheDocument();
    await gone();
    expect(api.to(`DELETE ${ONE}`)).toHaveLength(1);
  });

  it('adds a build, with the next number filled in', async () => {
    const { api, drawer } = await open({ [`POST ${ONE}/builds`]: { status: 201, body: { build } } });
    await press(drawer, 'Add a build');
    const dialog = await screen.findByRole('dialog', { name: 'Add a build' });
    expect(within(dialog).getByLabelText('Build number')).toHaveValue(141);
    await press(dialog, 'Add');
    expect(await within(dialog).findByText('Use a version such as 1.4.0.')).toBeInTheDocument();
    fill(dialog, 'Version', '1.5.0');
    await press(dialog, 'Add');
    await gone('Add a build');
    expect(api.to(`POST ${ONE}/builds`)[0]?.body).toEqual({
      version: '1.5.0', number: 141, environment: 'production', status: 'built', identifier: 'com.acme.shop', commit: '', url: '', signingExpires: '2027-12-01', notes: '',
    });
  });

  it('checks a build before it goes to everyone', async () => {
    const warned = { verdict: 'warn', checks: [{ key: 'tested', label: 'Testers had it', state: 'warn', detail: 'This version never went to testers.' }] };
    const { api, drawer } = await open({
      [`POST ${ONE}/check`]: (call: { body: unknown }) => ((call.body as { track: string }).track === 'testing' ? fine : warned),
      [`POST ${ONE}/releases`]: { status: 422, body: { error: 'Check the form.', fields: { accept: 'Read the warnings and accept them first.' } } },
    });
    await press(drawer, 'Release a build');
    const dialog = await screen.findByRole('dialog', { name: 'Release a build' });
    expect(await within(dialog).findByText('It did.')).toBeInTheDocument();
    await pick(dialog, 'For', 'Everyone');
    expect(await within(dialog).findByText('This version never went to testers.')).toBeInTheDocument();
    await press(dialog, 'Release');
    expect(await within(dialog).findByText('Type the version of the build to go on.')).toBeInTheDocument();
    fill(dialog, 'Type 1.4.0 to release it to everyone', '1.4.0');
    await press(dialog, 'Release');
    expect(await within(dialog).findByText('Read the warnings and accept them first.')).toBeInTheDocument();
    fill(dialog, 'What is new', 'Pay later');
    await waitFor(() => expect(api.to(`POST ${ONE}/check`).at(-1)?.body).toEqual({ build: 'b1', track: 'production', notes: 'written' }));
    api.set(`POST ${ONE}/releases`, detail);
    await userEvent.click(await within(dialog).findByRole('checkbox', { name: 'I read the warnings and go on' }));
    await press(dialog, 'Release');
    await gone('Release a build');
    expect(api.to(`POST ${ONE}/releases`).at(-1)?.body).toEqual({ build: 'b1', track: 'production', notes: 'Pay later', accept: true, confirm: '1.4.0' });
  });

  it('says what stops a release, or that the checks did not run', async () => {
    const { api, drawer } = await open({ [`POST ${ONE}/check`]: { verdict: 'stop', checks: [{ key: 'running', label: 'One release at a time', state: 'stop', detail: '1.4.0 is still going out.' }] } });
    await press(drawer, 'Release a build');
    const dialog = await screen.findByRole('dialog', { name: 'Release a build' });
    expect(await within(dialog).findByText(/cannot go out until what stops it is fixed/)).toBeInTheDocument();
    api.set(`POST ${ONE}/check`, { status: 500, body: { error: 'Try later' } });
    await pick(dialog, 'Build', '1.3.0 (130)');
    expect(await within(dialog).findByText('Try later')).toBeInTheDocument();
    await press(dialog, 'Cancel');
    await gone('Release a build');
  });

  it('shows the checks of what is chosen now, also when an older answer comes late', async () => {
    for (const late of [{ verdict: 'stop', checks: [] }, { status: 500, body: { error: 'Try later' } }]) {
      let answer = () => {};
      const waits = new Promise<void>((resolve) => { answer = resolve; });
      const { drawer } = await open({
        [`POST ${ONE}/check`]: async (call: { body: unknown }) => {
          if ((call.body as { track: string }).track !== 'testing') return fine;
          await waits;
          return late;
        },
      });
      await press(drawer, 'Release a build');
      const dialog = await screen.findByRole('dialog', { name: 'Release a build' });
      await pick(dialog, 'For', 'Everyone');
      expect(await within(dialog).findByText('It did.')).toBeInTheDocument();
      await act(async () => { answer(); await waits; await new Promise((resolve) => { setTimeout(resolve, 20); }); });
      expect(within(dialog).getByText('It did.')).toBeInTheDocument();
      expect(within(dialog).queryByRole('alert')).not.toBeInTheDocument();
      cleanup();
      window.history.replaceState(null, '', '/');
    }
  });

  it('moves a release along, with a share or a reason', async () => {
    const { api, drawer } = await open({ [`PUT ${ONE}/releases/r1`]: detail, [`PUT ${ONE}/releases/r2`]: detail });
    await press(drawer, 'Move 1.4.0 for everyone');
    const dialog = await screen.findByRole('dialog', { name: 'Where 1.4.0 stands' });
    expect(within(dialog).getByLabelText('How many of 100 people get it')).toHaveValue(20);
    fill(dialog, 'How many of 100 people get it', '120');
    await press(dialog, 'Save');
    expect(await within(dialog).findByText('Use a whole number from 1 to 99.')).toBeInTheDocument();
    fill(dialog, 'How many of 100 people get it', '50');
    await press(dialog, 'Save');
    await gone('Where 1.4.0 stands');
    expect(api.to(`PUT ${ONE}/releases/r1`)[0]?.body).toEqual({ state: 'rolling-out', percent: 50, why: '' });
    await press(drawer, 'Move 1.3.0 for testers');
    const second = await screen.findByRole('dialog', { name: 'Where 1.3.0 stands' });
    expect(within(second).getByLabelText('How many of 100 people get it')).toHaveValue(10);
    await pick(second, 'It is now', 'Cancelled');
    await press(second, 'Save');
    expect(await within(second).findByText('Say why.')).toBeInTheDocument();
    fill(second, 'Why', 'A wrong price.');
    await press(second, 'Save');
    await gone('Where 1.3.0 stands');
    expect(api.to(`PUT ${ONE}/releases/r2`)[0]?.body).toEqual({ state: 'cancelled', why: 'A wrong price.' });
  });

  it('lets a member add builds and release to testers only', async () => {
    const none = { ...detail.installs, versions: [], systems: [] };
    const { api, drawer } = await open({ [`GET ${APPS}`]: { items: rows, canManage: false }, [`GET ${ONE}`]: { ...detail, canManage: false, installs: none }, [`POST ${ONE}/check`]: fine });
    expect(within(drawer).getByText(/Only owners and admins change the app/)).toBeInTheDocument();
    for (const name of ['Change the app', 'Remove', 'Move 1.4.0 for everyone']) expect(within(drawer).queryByRole('button', { name })).not.toBeInTheDocument();
    await press(drawer, 'Release a build');
    const dialog = await screen.findByRole('dialog', { name: 'Release a build' });
    await userEvent.click(within(dialog).getByLabelText('For'));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['Testers']);
    await userEvent.keyboard('{Escape}');
    await press(dialog, 'Cancel');
    await gone('Release a build');
    api.set(`GET ${ONE}`, { ...detail, app: { ...app, storeUrl: null, minimumVersion: null, notice: '' }, builds: [], releases: [] });
    await press(drawer, 'Close');
    await gone();
    await userEvent.click(screen.getByRole('button', { name: 'Open Shop, Android' }));
    const again = await screen.findByRole('dialog', { name: 'Shop' });
    expect(await within(again).findByText('No build yet.')).toBeInTheDocument();
    expect(within(again).queryByRole('button', { name: 'Release a build' })).not.toBeInTheDocument();
    await press(again, 'Add a build');
    const first = await screen.findByRole('dialog', { name: 'Add a build' });
    expect(within(first).getByLabelText('Build number')).toHaveValue(1);
  });
});
