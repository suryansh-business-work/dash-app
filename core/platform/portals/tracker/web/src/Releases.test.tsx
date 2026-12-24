import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { RELEASE, Releases } from './Releases.tsx';
import { boss, click, confirm, exported, file, open, pick, release, type } from './test/fixtures.ts';

const rowOf = (version: string) => screen.getAllByText(version).at(0)!;
const LIST = 'GET /api/releases';
const show = (releases = [release(), release({ id: 'r3', version: '1.3.0', published: false, publishedAt: null, minimumVersion: '1.1.0', files: [] })], routes: Record<string, unknown> = {}) =>
  open(<Releases title="App versions" />, boss(), { [LIST]: { releases }, ...routes });

test('what a version needs', () => {
  const input = { version: '1.4.0', minimumVersion: '', notes: '', published: true, files: [file()] };
  expect(checkForm(RELEASE, input).errors).toEqual({});
  expect(checkForm(RELEASE, { ...input, version: '2', files: [] }).errors).toEqual({ version: 'Use a version like 1.4.0', files: 'Add at least one file before you publish' });
  expect(checkForm(RELEASE, { ...input, minimumVersion: '1.5.0' }).errors).toEqual({ minimumVersion: 'It cannot be newer than this version' });
  expect(checkForm(RELEASE, { ...input, version: '', minimumVersion: '1.5.0' }).errors.version).toBeTruthy();
  expect(checkForm(RELEASE, { ...input, published: false, files: [{ ...file(), url: 'http://files.example.com/a', sha256: 'abc' }] }).errors).toEqual({ 'files.0.url': 'Use an https:// address', 'files.0.sha256': 'Use the 64 characters of a SHA-256' });
});

test('the platform team adds a version with its files', async () => {
  const { api } = show([], { 'POST /api/releases': {} });
  expect(await screen.findByText(/^No version yet/)).toBeInTheDocument();
  click('New version');
  type(/^Version(?!s)/, '1.4.0');
  click('Add a file');
  await pick(/^Processor/, /^ARM/);
  type(/^File name/, 'tt.exe');
  type(/^Address/, 'https://files.example.com/tt.exe');
  type(/^Size in bytes/, '1000');
  click(/^Published/, 'switch');
  click('Save');
  await waitFor(() => expect(api.to('POST /api/releases')[0]?.body).toEqual({
    version: '1.4.0', minimumVersion: '', notes: '', published: true, files: [{ platform: 'win32', arch: 'arm64', name: 'tt.exe', url: 'https://files.example.com/tt.exe', size: 1000, sha256: '' }],
  }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('New version');
  click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('a version is changed or deleted', async () => {
  const { api } = show(undefined, { 'PUT /api/releases/r2': {}, 'DELETE /api/releases/r2': { status: 500, body: { error: 'Not now' } } });
  expect((await screen.findAllByText('Faster start.')).length).toBeGreaterThan(0);
  expect(screen.getByText('Draft')).toBeInTheDocument();
  expect(await exported()).toMatch(/1\.3\.0,Draft,—,1\.1\.0,0,/);
  fireEvent.click(rowOf('1.2.0'));
  type('What is new', 'Faster start.');
  click('Save');
  await waitFor(() => expect(api.to('PUT /api/releases/r2')[0]?.body).toMatchObject({ version: '1.2.0', notes: 'Faster start.', files: [file()] }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(rowOf('1.2.0'));
  click('Delete this version');
  await confirm('Cancel');
  click('Delete this version');
  await confirm('Delete');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('DELETE /api/releases/r2', {});
  api.set(LIST, { releases: [] });
  click('Delete this version');
  await confirm('Delete');
  expect(await screen.findByText(/^No version yet/)).toBeInTheDocument();
});

test('a version the build left on the server is shown, and saving it writes one of our own', async () => {
  const built = release({ id: 'build-1.9.0', version: '1.9.0', auto: true, notes: 'Built from abc1234.' });
  const { api } = show([built], { 'POST /api/releases': {} });
  fireEvent.click((await screen.findAllByText('1.9.0')).at(0)!);
  expect(screen.getByText(/^The build put these files on the server/)).toBeInTheDocument();
  expect(screen.queryByText('Delete this version')).toBeNull();
  click('Save');
  await waitFor(() => expect(api.to('POST /api/releases')[0]?.body).toMatchObject({ version: '1.9.0', published: true }));
  expect(api.to('PUT /api/releases/build-1.9.0')).toHaveLength(0);
});
