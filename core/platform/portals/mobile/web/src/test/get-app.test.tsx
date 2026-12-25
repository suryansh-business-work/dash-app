import type { PortalDefinition } from '@dashapp/platform-ui';
import { answer, click, opener, rec } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import { custom } from '../custom.tsx';

vi.setConfig({ testTimeout: 60_000 });
const API = '/api/o/acme/mobile';
const open = opener(portal as PortalDefinition, {});
const visit = (data: object, routes = {}) => open(custom.get!, 'get', { [`GET ${API}/studio`]: { apps: [], builds: [], releases: [], ...data }, ...routes }, 'member');

describe('get the app', () => {
  it('hands out the newest build that has a file, the team first', async () => {
    const apps = [rec('a1', { name: 'Casa', kind: 'food', appStoreUrl: 'https://apple.test/casa' }), rec('a2', { name: 'Casa Riders', kind: 'rider' })];
    const build = (id: string, values: object) => rec(id, { label: `Riders ${id}`, app: 'a2', status: 'built', apk: 'x', versionName: '1.0.0', ...values });
    const builds = [build('b4', { status: 'failed', apk: '' }), build('b3', { apk: '' }), build('b2', { versionName: '1.2.0' }), build('b1', {})];
    const { api } = visit({ apps, builds }, { [`POST ${API}/builds/b2/link/apk`]: { url: 'https://mobile.test/file/x' } });
    expect(await screen.findByText(/^Version 1.2.0 for Android/)).toBeInTheDocument();
    expect(screen.getByText('No file for Android yet.')).toBeInTheDocument();
    expect(screen.getAllByText(/^For /).map((e) => e.textContent)).toEqual(['For the team', 'For customers']);
    expect(screen.getByRole('link', { name: 'App Store' })).toHaveAttribute('href', 'https://apple.test/casa');
    await click('Get it: Casa Riders for Android');
    expect(await screen.findByRole('link', { name: 'Download the file' })).toHaveAttribute('href', 'https://mobile.test/file/x');
    expect(api.to(`POST ${API}/builds/b2/link/apk`)).toHaveLength(1);
    await answer('Close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when there is none', async () => {
    visit({});
    expect(await screen.findByText('There is no app yet.')).toBeInTheDocument();
  });
});
