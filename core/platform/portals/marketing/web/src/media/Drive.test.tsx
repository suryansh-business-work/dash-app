import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { Drive } from './Drive.tsx';
import type { DriveFile, Status } from './driveApi.ts';

vi.setConfig({ testTimeout: 40_000 });
const D = `${API}/drive`;
const AT = '2026-12-01T10:00:00.000Z';
const show = (tab = 'browse', session = owner) => renderPage(<Drive title="Google Drive" />, { definition, session, path: `/o/acme/drive?selectedtab=${tab}` });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const pick = async (label: string, option: string, from: HTMLElement = document.body) => {
  await userEvent.click(within(from).getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

const file = (over: Partial<DriveFile> = {}): DriveFile => ({
  id: 'd1', name: 'logo.png', kind: 'image', mime: 'image/png', size: 2048, modifiedAt: AT, createdAt: AT, owners: ['me@acme.com'], link: 'https://drive.google.com/file/d/d1/view',
  thumbnail: 'https://lh3/x', shared: true, canShare: true, width: 640, height: 480, durationMs: null, ...over,
});
const status = (over: Partial<Status> = {}): Status => ({
  connected: true, email: 'me@acme.com', name: 'Acme', access: 'manage', folder: 'Brand', canBrowse: true, canShare: true,
  storage: { limit: 1000, usage: 500, drive: 400, trash: 100 }, percentUsed: 50, checks: [{ id: 'connection', ok: true, text: 'Connected.' }, { id: 'space', ok: false, text: 'Almost full.' }], ...over,
});
const files = [
  file(),
  file({ id: 'fo', name: 'Brand', kind: 'folder', mime: 'application/vnd.google-apps.folder', size: null, modifiedAt: null, owners: [], link: null, thumbnail: null, shared: false, width: null, height: null }),
  file({ id: 'v1', name: 'clip.mp4', kind: 'video', mime: 'video/mp4', thumbnail: null, width: null }),
  file({ id: 'p1', name: 'menu.pdf', kind: 'pdf', mime: 'application/pdf', thumbnail: null, width: null }),
  file({ id: 'x1', name: 'odd.bin', kind: 'other', mime: 'application/octet-stream', thumbnail: null, width: null }),
];

describe('Browsing the Drive', () => {
  it('searches, filters, opens folders, goes back and turns pages', async () => {
    const api = mockApi({
      [`GET ${D}/status`]: status(),
      [`GET ${D}/drives`]: { drives: [{ id: 'sd1', name: 'Team' }] },
      [`GET ${D}/files`]: ({ query }: { query: URLSearchParams }) => ({ files: query.get('folder') === 'fo' ? [] : files, nextPageToken: query.get('pageToken') ? '' : 'next', incomplete: query.get('drive') === 'sd1' }),
    });
    show();
    expect(await screen.findByRole('article', { name: 'logo.png' })).toBeInTheDocument();
    expect(screen.getByText(/^Pictures · 2 KB · 640×480 · .* · me@acme.com$/)).toBeInTheDocument();
    expect(within(screen.getByRole('article', { name: 'odd.bin' })).getByText(/^File · /)).toBeInTheDocument();
    expect(screen.getAllByText('Shared')).toHaveLength(4);
    expect(within(screen.getByRole('article', { name: 'clip.mp4' })).queryByRole('checkbox')).not.toBeInTheDocument();
    await press('More files');
    await waitFor(() => expect(api.to(`GET ${D}/files`).at(-1)?.query.get('pageToken')).toBe('next'));
    await press('Back');
    await waitFor(() => expect(api.to(`GET ${D}/files`).at(-1)?.query.get('pageToken')).toBe(''));
    await userEvent.click(within(screen.getByRole('article', { name: 'Brand' })).getByRole('button', { name: 'Open' }));
    expect(await screen.findByText('No file fits.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '› Brand' })).toBeInTheDocument();
    await press('› Brand');
    await press('Drive');
    expect(await screen.findByRole('article', { name: 'logo.png' })).toBeInTheDocument();
    await pick('Drive', 'Team');
    expect(await screen.findByText(/^The Drive did not search everywhere/)).toBeInTheDocument();
    await pick('Kind', 'PDFs');
    await userEvent.type(screen.getByRole('textbox', { name: 'Search the Drive' }), 'm');
    const q = api.to(`GET ${D}/files`).at(-1)!.query;
    expect([q.get('drive'), q.get('kind'), q.get('search'), q.get('folder')]).toEqual(['sd1', 'pdf', 'm', '']);
  });

  it('says what the connection lacks and why files could not load', async () => {
    const api = mockApi({
      [`GET ${D}/status`]: status({ connected: false, error: 'No Google Drive is connected.', checks: [] }),
      [`GET ${D}/drives`]: { status: 500, body: { error: 'x' } },
      [`GET ${D}/files`]: { status: 502, body: { error: 'Drive is down' } },
    });
    show();
    expect(await screen.findByText(/^No Google Drive is connected\. Connect a Google Drive/)).toBeInTheDocument();
    expect(await screen.findByText('Drive is down')).toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Drive' })).not.toBeInTheDocument();
    api.set(`GET ${D}/status`, status({ canBrowse: false }));
    api.set(`GET ${D}/files`, { files: [], nextPageToken: '', incomplete: false });
    await press('Try again');
    expect(await screen.findByText('No file fits.')).toBeInTheDocument();
  });

  it('shows the narrow access warning', async () => {
    mockApi({ [`GET ${D}/status`]: status({ canBrowse: false }), [`GET ${D}/drives`]: { drives: [] }, [`GET ${D}/files`]: { files: [], nextPageToken: '', incomplete: false } });
    show();
    expect(await screen.findByText(/^The connection sees only files made through it/)).toBeInTheDocument();
  });

  it('takes picked files into the library', async () => {
    const api = mockApi({
      [`GET ${D}/status`]: status(),
      [`GET ${D}/drives`]: { drives: [] },
      [`GET ${D}/files`]: { files, nextPageToken: '', incomplete: false },
      [`POST ${D}/import`]: ({ body }: { body: unknown }) => ((body as { files: string[] }).files.length === 2
        ? { took: 1, files: [{ file: 'd1', ok: true, media: 'm1', name: 'logo' }, { file: 'p1', ok: false, error: 'menu.pdf is too big.' }] }
        : { took: 1, files: [{ file: 'd1', ok: true, media: 'm1', name: 'logo' }] }),
    });
    show();
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Pick logo.png' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick menu.pdf' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick menu.pdf' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick menu.pdf' }));
    await press('Take 2 files into the library');
    const d = await screen.findByRole('dialog', { name: 'Take 2 files into the library' });
    const folder = within(d).getByRole('textbox', { name: 'Folder of the library' });
    await userEvent.type(folder, '/bad');
    await userEvent.click(within(d).getByRole('button', { name: 'Take them' }));
    expect(await within(d).findByText(/^Folders go at most five deep/)).toBeInTheDocument();
    await userEvent.clear(folder);
    await userEvent.type(folder, 'Brand/Logos');
    await pick('For', 'Logo', d);
    await userEvent.click(within(d).getByRole('button', { name: 'Take them' }));
    expect(await within(d).findByText(/^1 file came into the library\./)).toBeInTheDocument();
    expect(within(d).getByText('menu.pdf is too big.', { exact: false })).toBeInTheDocument();
    expect(api.to(`POST ${D}/import`)[0].body).toEqual({ files: ['d1', 'p1'], folder: 'Brand/Logos', kind: 'logo', tags: ['drive'] });
    await userEvent.click(within(d).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick logo.png' }));
    await press('Take 1 file into the library');
    const one = await screen.findByRole('dialog');
    await userEvent.click(within(one).getByRole('button', { name: 'Take them' }));
    expect(await within(one).findByRole('alert')).toHaveTextContent('1 file came into the library.');
  });
});

describe('Sharing a file', () => {
  const routes = (perms: unknown) => ({
    [`GET ${D}/status`]: status(),
    [`GET ${D}/drives`]: { drives: [] },
    [`GET ${D}/files`]: { files: [file()], nextPageToken: '', incomplete: false },
    [`GET ${D}/files/d1/permissions`]: perms,
    [`POST ${D}/files/d1/permissions`]: { permission: { id: 'p9' } },
    [`DELETE ${D}/files/d1/permissions/p2`]: { removed: true },
  });
  const open = async () => {
    await userEvent.click(await screen.findByRole('button', { name: 'Sharing of logo.png' }));
    return screen.findByRole('dialog', { name: 'Sharing of logo.png' });
  };

  it('owners see who has it, share with a person and a domain, and take a share back', async () => {
    const api = mockApi(routes({
      permissions: [
        { id: 'p1', type: 'user', role: 'owner', email: 'me@acme.com', domain: null, name: 'Me' },
        { id: 'p2', type: 'user', role: 'reader', email: 'zoe@x.com', domain: null, name: null },
        { id: 'p3', type: 'domain', role: 'commenter', email: null, domain: 'x.com', name: null },
        { id: 'p4', type: 'anyone', role: 'odd', email: null, domain: null, name: null },
        { id: 'p5', type: 'strange', role: 'writer', email: null, domain: null, name: null },
      ],
    }));
    show();
    const d = await open();
    expect(await within(d).findByText('Me')).toBeInTheDocument();
    expect(within(d).getByText('Owner')).toBeInTheDocument();
    expect(within(d).getByText('Anyone with the link')).toBeInTheDocument();
    expect(within(d).getByText('odd')).toBeInTheDocument();
    expect(within(d).getByText('strange')).toBeInTheDocument();
    expect(within(d).queryByRole('button', { name: 'Stop sharing with me@acme.com' })).not.toBeInTheDocument();
    expect(within(d).getByRole('button', { name: 'Stop sharing with x.com' })).toBeInTheDocument();
    await userEvent.click(within(d).getByRole('button', { name: 'Share' }));
    expect(await within(d).findByText('Give an email address')).toBeInTheDocument();
    await userEvent.type(within(d).getByRole('textbox', { name: 'Email' }), 'li@x.com');
    await pick('They may', 'Can edit', d);
    await userEvent.click(within(d).getByRole('switch', { name: 'Google tells them by email' }));
    await userEvent.click(within(d).getByRole('button', { name: 'Share' }));
    await waitFor(() => expect(api.to(`POST ${D}/files/d1/permissions`)).toHaveLength(1));
    expect(api.to(`POST ${D}/files/d1/permissions`)[0].body).toEqual({ type: 'user', role: 'writer', email: 'li@x.com', domain: '', notify: false });
    await pick('Share with', 'Everybody of a domain', d);
    await userEvent.type(within(d).getByRole('textbox', { name: 'Domain' }), 'bad');
    await userEvent.click(within(d).getByRole('button', { name: 'Share' }));
    expect(await within(d).findByText('Write the domain like example.com')).toBeInTheDocument();
    await userEvent.clear(within(d).getByRole('textbox', { name: 'Domain' }));
    await userEvent.type(within(d).getByRole('textbox', { name: 'Domain' }), 'acme.com');
    await userEvent.click(within(d).getByRole('button', { name: 'Share' }));
    await waitFor(() => expect(api.to(`POST ${D}/files/d1/permissions`)).toHaveLength(2));
    await pick('Share with', 'Anyone with the link', d);
    expect(within(d).queryByRole('textbox')).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Stop sharing with zoe@x.com' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop sharing with zoe@x.com?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${D}/files/d1/permissions/p2`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Stop sharing with zoe@x.com?' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Stop sharing with zoe@x.com' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop sharing with zoe@x.com?' })).getByRole('button', { name: 'Stop sharing' }));
    expect(await screen.findByText('The share was taken back.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Stop sharing with zoe@x.com?' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Stop sharing with Anyone with the link' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop sharing with Anyone with the link?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Stop sharing with Anyone with the link?' })).not.toBeInTheDocument());
  });

  it('members only look; owners without the manage access are told why', async () => {
    const api = mockApi(routes({ status: 500, body: { error: 'Sharing is down' } }));
    show('browse', member);
    const d = await open();
    expect(await within(d).findByText('Sharing is down')).toBeInTheDocument();
    expect(within(d).getByText('Only owners and admins share files.')).toBeInTheDocument();
    expect(within(d).getByRole('button', { name: 'Share' })).toBeDisabled();
    api.set(`GET ${D}/files/d1/permissions`, { permissions: [] });
    await userEvent.click(within(d).getByRole('button', { name: 'Try again' }));
    expect(await within(d).findByText('Shared with nobody.')).toBeInTheDocument();
    await userEvent.click(within(d).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('tells owners without the manage access why they cannot share', async () => {
    mockApi({ ...routes({ permissions: [] }), [`GET ${D}/status`]: status({ canShare: false }) });
    show();
    const d = await open();
    expect(await within(d).findByText(/^Sharing needs the access “manage”/)).toBeInTheDocument();
  });
});

describe('Space and checks', () => {
  it('shows the account, the space and the checks, and counts what the Drive holds', async () => {
    const api = mockApi({
      [`GET ${D}/status`]: status(),
      [`POST ${D}/scan`]: {
        files: 3, totalBytes: 3000, truncated: true, byKind: [{ kind: 'image', count: 2, bytes: 2000 }, { kind: 'zip', count: 1, bytes: 1000 }],
        duplicates: { wastedBytes: 1000, groups: [{ size: 1000, wasted: 1000, files: [{ id: 'a', name: 'a.png', link: 'https://d/a' }, { id: 'b', name: 'b.png', link: null }] }] },
      },
    });
    show('space');
    expect(await screen.findByText('Acme (me@acme.com)')).toBeInTheDocument();
    expect(screen.getByText(/^Reaches: The whole Drive, sharing too\. New files go into the folder “Brand”\./)).toBeInTheDocument();
    expect(screen.getByText(/\(50%\): /)).toBeInTheDocument();
    expect(screen.getByText('Connected.')).toBeInTheDocument();
    expect(screen.getByText('Almost full.')).toBeInTheDocument();
    await press('Count what the Drive holds');
    expect(await screen.findByText(/^3 files, .* \(the first 5,000 files\)\. Pictures: 2 .* · zip: 1/)).toBeInTheDocument();
    expect(screen.getByText(/are copies of files that are there already\.$/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'a.png' })).toBeInTheDocument();
    expect(screen.getByText('b.png')).toBeInTheDocument();
    expect(api.to(`POST ${D}/scan`)[0].body).toEqual({ folder: '' });
    api.set(`POST ${D}/scan`, { files: 0, totalBytes: 0, truncated: false, byKind: [], duplicates: { wastedBytes: 0, groups: [] } });
    await press('Count what the Drive holds');
    expect(await screen.findByText('No file is there twice.')).toBeInTheDocument();
  });

  it('shows a Drive without a limit or a name, and an empty one', async () => {
    const api = mockApi({ [`GET ${D}/status`]: status({ name: '', access: undefined, folder: '', storage: { limit: null, usage: null, drive: null, trash: null } }) });
    show('space', member);
    expect(await screen.findByText('me@acme.com')).toBeInTheDocument();
    expect(screen.getByText(/^Reaches: Only files made through the connection\. New files go into the folder “DashApp”\./)).toBeInTheDocument();
    expect(screen.getByText(/used, no limit: /)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Count what the Drive holds' })).not.toBeInTheDocument();
    api.set(`GET ${D}/status`, status({ storage: undefined }));
    show('space');
    expect(await screen.findAllByText('Connected.')).not.toHaveLength(0);
  });

  it('shows a Drive with a limit that has not said what is used', async () => {
    mockApi({ [`GET ${D}/status`]: status({ storage: { limit: 1024, usage: null, drive: null, trash: null } }) });
    show('space', member);
    expect(await screen.findByText(/^0 B of 1 KB used/)).toBeInTheDocument();
  });

  it('says when it is not connected or could not load', async () => {
    const api = mockApi({ [`GET ${D}/status`]: { status: 500, body: { error: 'Status is down' } } });
    show('space');
    expect(await screen.findByText('Status is down')).toBeInTheDocument();
    api.set(`GET ${D}/status`, status({ connected: false, checks: [{ id: 'connection', ok: false, text: 'Not connected.' }] }));
    await press('Try again');
    expect(await screen.findByText('Not connected.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Count what the Drive holds' })).not.toBeInTheDocument();
  });
});
