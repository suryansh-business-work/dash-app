import type { PortalDefinition } from '@dashapp/platform-ui';
import { answer, click, here, opener, rec, refused, type } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import { custom } from '../custom.tsx';
import { nextVersion } from '../Studio.tsx';

vi.setConfig({ testTimeout: 60_000 });
const API = '/api/o/acme/mobile';
const open = opener(portal as PortalDefinition, {});
const app = (values = {}) => rec('a1', { name: 'Casa', color: '#aa3300', latest: '1.2.0', devices: 7, icon: { id: 'f1' }, playUrl: 'https://play.test/casa', ...values });
const build = (id: string, values = {}) => rec(id, { label: `Casa ${id}`, platform: 'android', status: 'built', signed: true, apk: 'x', aab: 'y', ...values });
const release = (id: string, values = {}) => rec(id, { label: `Casa ${id}`, platform: 'android', track: 'production', percent: 10, status: 'asked', askedBy: 'hand@acme.com', ...values });
const visit = (data = {}, routes = {}, role: 'admin' | 'member' = 'admin') => open(custom.studio!, 'studio', { [`GET ${API}/studio`]: { apps: [app()], builds: [], releases: [], ...data }, ...routes }, role);
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const cancelled = async () => { await answer('Cancel'); await gone(); };

describe('build and release', () => {
  it('makes an app', async () => {
    const { api } = visit({ apps: [app(), rec('a2', { name: 'Bare' })] }, { [`POST ${API}/builds`]: refused('This app is being made right now.') });
    expect(await screen.findByText('Version 1.2.0')).toBeInTheDocument();
    expect(screen.getByText('Not in a store yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Google Play' })).toHaveAttribute('href', 'https://play.test/casa');
    screen.getAllByRole('button', { name: 'Make it' })[0]!.click();
    await cancelled();
    screen.getAllByRole('button', { name: 'Make it' })[0]!.click();
    await screen.findByRole('dialog');
    expect(screen.getByLabelText(/^Version/)).toHaveValue('1.3.0');
    fireEvent.click(screen.getByLabelText('Android'));
    await answer('Make it');
    expect(await screen.findByText('This app is being made right now.')).toBeInTheDocument();
    api.set(`POST ${API}/builds`, { items: [] });
    await answer('Make it');
    await gone();
    expect(api.to(`POST ${API}/builds`).at(-1)!.body).toEqual({ app: 'a1', platform: 'android', version: '1.3.0' });
    screen.getAllByRole('button', { name: 'Edit' })[0]!.click();
    await waitFor(() => expect(here()).toBe('/apps/a1'));
  });

  it('starts with the first app', async () => {
    visit({ apps: [] });
    expect(await screen.findByText(/^Add your first app/)).toBeInTheDocument();
    await click('New app');
    expect(here()).toBe('/apps/new');
    expect(nextVersion('')).toBe('1.0.0');
  });

  it('hands out files and shows what the machine said', async () => {
    const builds = [build('b1'), build('b2', { platform: 'ios', status: 'failed', apk: '', aab: '', signed: false, error: 'No key', log: 'line one' }), build('b3', { status: 'running', apk: '', aab: '', signed: false })];
    const { api } = visit({ builds }, { [`POST ${API}/builds/b1/link/apk`]: { url: 'https://mobile.test/file/x' }, [`POST ${API}/builds/b3/cancel`]: {} });
    await click('APK of Casa b1');
    expect(await screen.findByRole('link', { name: 'Download the file' })).toHaveAttribute('href', 'https://mobile.test/file/x');
    await answer('Close');
    await gone();
    expect(screen.getByText('No key')).toBeInTheDocument();
    await click('Words of the machine');
    expect(await screen.findByText('line one')).toBeInTheDocument();
    await answer('Close');
    await gone();
    await click('Cancel');
    await waitFor(() => expect(api.to(`POST ${API}/builds/b3/cancel`)).toHaveLength(1));
  });

  it('sends a build to a store', async () => {
    const { api } = visit({ builds: [build('b1'), build('b2', { platform: 'ios', ipa: 'z' })] }, { [`POST ${API}/releases`]: {} });
    (await screen.findAllByRole('button', { name: 'Release' }))[1]!.click();
    await screen.findByRole('dialog');
    fireEvent.click(screen.getByLabelText(/^Everyone/));
    expect(screen.queryByLabelText(/^Percent/)).not.toBeInTheDocument();
    await answer('Cancel');
    await answer('Yes, close');
    await gone();
    screen.getAllByRole('button', { name: 'Release' })[0]!.click();
    await screen.findByRole('dialog');
    expect(screen.queryByLabelText(/^Percent/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByLabelText(/^Everyone/));
    fireEvent.change(await screen.findByLabelText(/^Percent/), { target: { value: '20' } });
    type('What is new', 'Faster');
    await answer('Release it');
    await gone();
    expect(api.to(`POST ${API}/releases`)[0]!.body).toEqual({ build: 'b1', track: 'production', percent: 20, note: 'Faster' });
  });

  it('is decided, given to more people and halted', async () => {
    const releases = [release('r1'), release('r2', { status: 'live' }), release('r3', { status: 'halted' }), release('r4', { track: 'internal', status: 'failed', error: 'Used already' })];
    const { api } = visit({ releases }, { [`POST ${API}/releases/r1/decide`]: {}, [`POST ${API}/releases/r2/percent`]: {}, [`POST ${API}/releases/r3/percent`]: {} });
    expect(await screen.findByText('Used already')).toBeInTheDocument();
    const row = (id: string) => within(screen.getByText(`Casa ${id}`).closest('tr')!);
    row('r1').getByRole('button', { name: 'Say yes' }).click();
    await waitFor(() => expect(api.to(`POST ${API}/releases/r1/decide`)[0]!.body).toEqual({ yes: true }));
    row('r1').getByRole('button', { name: 'Say no' }).click();
    await screen.findByRole('dialog');
    type('Why', 'Not today');
    await answer('Say no');
    await gone();
    expect(api.to(`POST ${API}/releases/r1/decide`)[1]!.body).toEqual({ yes: false, why: 'Not today' });
    row('r2').getByRole('button', { name: 'Halt' }).click();
    await waitFor(() => expect(api.to(`POST ${API}/releases/r2/percent`)[0]!.body).toEqual({ percent: 0 }));
    expect(row('r3').queryByRole('button', { name: 'Halt' })).not.toBeInTheDocument();
    row('r3').getByRole('button', { name: 'To more people' }).click();
    await answer('Go on');
    await gone();
    expect(api.to(`POST ${API}/releases/r3/percent`)[0]!.body).toEqual({ percent: 100 });
  });

  it('lets members look', async () => {
    visit({ builds: [build('b1', { status: 'queued' })], releases: [release('r1')] }, {}, 'member');
    expect(await screen.findByRole('button', { name: 'Make it' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Say yes' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
  });
});
