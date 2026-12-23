import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { EnvMatrix, Expiry, PackageReport } from './api.ts';
import { Certificates } from './Domains.tsx';
import { emptyPage, fill, gone, M, options, pick, press, TECH } from './fixtures.ts';
import { Environments, PackageUpdates } from './Operations.tsx';
import { keyNamesIn } from './schemas.ts';

describe('Importing packages', () => {
  it('sends the file of a project and shows where projects differ', async () => {
    const report: PackageReport = {
      counts: {}, projects: [], items: [],
      drift: [{ package: 'zod', registry: 'npm', ranges: [{ range: '^3.0.0', projects: ['site'] }, { range: '^4.0.0', projects: ['api', 'web'] }] }],
    };
    const api = mockApi({ [`GET ${TECH}/packages`]: report, [`POST ${TECH}/packages/import`]: { found: 9, added: 7, updated: 1, removed: 2 }, [`GET ${M}/package-updates`]: emptyPage });
    renderPage(<PackageUpdates title="Package updates" />, options());
    const drift = await screen.findByRole('table', { name: 'Not the same everywhere' });
    expect(within(drift).getByText('^4.0.0 in api, web')).toBeInTheDocument();
    await press(document.body, 'Import a project');
    const dialog = await screen.findByRole('dialog');
    await press(dialog, 'Import');
    expect(await within(dialog).findByText('Name the project.')).toBeInTheDocument();
    expect(within(dialog).getByText('Paste the whole file.')).toBeInTheDocument();
    await press(dialog, 'Cancel');
    await gone();
    await press(document.body, 'Import a project');
    const again = await screen.findByRole('dialog');
    fill(again, 'Project *', 'web');
    fill(again, 'package.json or Cargo.toml *', '{"dependencies":{}}');
    await press(again, 'Import');
    expect(await screen.findByText('9 packages in the file: 7 new, 1 changed, 2 no longer there.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/packages/import`)[0]?.body).toEqual({ project: 'web', text: '{"dependencies":{}}' });
  });
});

describe('Keys from a file and from the server', () => {
  const matrix: EnvMatrix = { environments: [], services: [], missing: 0, rows: [] };
  const routes = { [`GET ${TECH}/environments`]: matrix, [`GET ${M}/env-keys`]: emptyPage };

  it('reads names only', () => {
    expect(keyNamesIn('# A=1\nA_KEY=secret\nexport B2 = x\nlower=1\nA_KEY=again\n  C=')).toEqual(['A_KEY', 'B2', 'C']);
  });

  it('sends the names of an example file, never a value', async () => {
    const api = mockApi({ ...routes, [`POST ${TECH}/environments/names`]: { added: 2, already: 1 } });
    renderPage(<Environments title="Environments" />, options());
    await screen.findByText('No keys recorded yet.');
    await press(document.body, 'Add from a file');
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('No name found yet.')).toBeInTheDocument();
    fill(dialog, 'Service *', 'api');
    fill(dialog, 'Example file (.env) *', 'nothing here');
    await press(dialog, 'Add keys');
    expect(await within(dialog).findByText(/Paste lines such as DATABASE_URL=/)).toBeInTheDocument();
    fill(dialog, 'Example file (.env) *', 'DATABASE_URL=mongodb://hidden\nPORT=4000\n');
    expect(within(dialog).getByText(/2 names found/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('switch', { name: 'These keys have a value there' }));
    await press(dialog, 'Add keys');
    const notice = await screen.findByText('2 keys added, 1 were listed already.');
    expect(api.to(`POST ${TECH}/environments/names`)[0]?.body).toEqual({ service: 'api', environment: 'production', names: ['DATABASE_URL', 'PORT'], present: true });
    await userEvent.click(within(notice.closest<HTMLElement>('[role="alert"]')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/2 keys added/)).not.toBeInTheDocument();
  });

  it('says when keys of outside services were left to Integrations', async () => {
    mockApi({ ...routes, [`POST ${TECH}/environments/names`]: { added: 1, already: 0, managed: 2 } });
    renderPage(<Environments title="Environments" />, options());
    await screen.findByText('No keys recorded yet.');
    await press(document.body, 'Add from a file');
    const dialog = await screen.findByRole('dialog');
    fill(dialog, 'Service *', 'api');
    fill(dialog, 'Example file (.env) *', 'PORT=4000\nSLACK_BOT_TOKEN=x\nSMTP_PASSWORD=y\n');
    await press(dialog, 'Add keys');
    expect(await screen.findByText('1 keys added, 0 were listed already, 2 left out because Integrations keeps them.')).toBeInTheDocument();
  });

  it('compares the list with the server', async () => {
    const api = mockApi({ ...routes, [`POST ${TECH}/environments/server`]: { added: 3, nowSet: 1, nowMissing: 2 } });
    renderPage(<Environments title="Environments" />, options());
    await screen.findByText('No keys recorded yet.');
    await press(document.body, 'Compare with this server');
    await press(await screen.findByRole('dialog'), 'Cancel');
    await gone();
    await press(document.body, 'Compare with this server');
    const dialog = await screen.findByRole('dialog');
    await pick(dialog, 'This server is', 'Staging');
    await press(dialog, 'Compare');
    expect(await screen.findByText('Compared with this server: 3 keys added, 1 now set, 2 now missing.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/environments/server`)[0]?.body).toEqual({ environment: 'staging' });
  });
});

describe('Certificates seen on the hosts', () => {
  it('opens the hosts, finds more, and lists those without one', async () => {
    const expiry: Expiry = { today: '2026-12-19', certificates: [], domains: [] };
    const CHECK = `POST ${TECH}/certificates/check`;
    const api = mockApi({ [`GET ${TECH}/expiry`]: expiry, [`GET ${M}/ssl-certificates`]: emptyPage, [CHECK]: { checked: 3, changed: 2, skipped: 1, failed: [] } });
    renderPage(<Certificates title="SSL certificates" />, options());
    await screen.findByText('Look at the hosts');
    await press(document.body, 'Check now');
    expect(await screen.findByText('3 hosts opened, 2 certificates changed, 1 wildcards left as they are.')).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Without a certificate' })).not.toBeInTheDocument();
    api.set(CHECK, { checked: 4, changed: 0, skipped: 0, failed: [{ host: 'old.example.com', why: 'It could not be reached.' }] });
    await press(document.body, 'Find hosts from DNS');
    expect(within(await screen.findByRole('table', { name: 'Without a certificate' })).getByText('It could not be reached.')).toBeInTheDocument();
    expect(api.to(CHECK).map((c) => c.body)).toEqual([{ find: false }, { find: true }]);
  });
});
