import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { FileDrawer } from './FileDrawer.tsx';
import { click, closed, crmFile, detail, drawing, file, folders, LIB, photo, pick, rules, said, show, type, upload } from './test/fixtures.ts';
import type { FileDetail } from './api.ts';

const open = (f: FileDetail, routes = {}, role: 'admin' | 'member' = 'admin') => {
  const api = mockApi({ [`GET ${LIB}/files/${f.id}`]: f, [`GET ${LIB}/folders`]: folders, [`GET ${LIB}/rules`]: rules(), ...routes });
  const on = { onClose: vi.fn(), onOpen: vi.fn(), onChanged: vi.fn() };
  show(<FileDrawer id={f.id} {...on} />, { role });
  return { api, ...on };
};
const PDF = `${LIB}/files/f1`;
const END = '2027-01-20T10:00:00Z';

test('shows the facts, where it is kept and its history', async () => {
  const { onOpen } = open(detail(file({ folder: 'd1', folderPath: 'Marketing', sender: 'Ben <ben@example.com>', note: 'Final', visibility: 'public', publicUntil: END }), {
    publicUrl: 'https://uploads.dashapp.cloud/api/f/k', publicOpens: 1, copies: [crmFile()],
    history: [
      { action: 'renamed', by: 'asha@acme.com', detail: 'a.pdf → plan.pdf', reason: null, at: '2026-12-02T10:00:00Z' },
      { action: 'archived', by: 'old@acme.com', detail: null, reason: 'Not needed', at: '2026-12-01T10:00:00Z' },
      { action: 'public-ended', by: 'system@uploads', detail: null, reason: null, at: '2026-11-01T10:00:00Z' },
    ],
  }));
  expect(await screen.findByText('Ben <ben@example.com>, through a link of Asha Rao')).toBeInTheDocument();
  expect(screen.getByText('Open it to read it.')).toBeInTheDocument();
  expect(screen.getByText('Marketing')).toBeInTheDocument();
  expect(screen.getByText('Renamed: a.pdf → plan.pdf')).toBeInTheDocument();
  expect(screen.getByText('archived')).toBeInTheDocument();
  expect(screen.getByText(/old@acme.com.*Reason: Not needed/)).toBeInTheDocument();
  expect(screen.getByText(/^Uploads, by itself/)).toBeInTheDocument();
  expect(screen.getByText(`Anyone with this link can open the file until ${formatDateTime(END)}. Opened 1 time.`)).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', `${PDF}/content?open=1`);
  expect(screen.getByRole('link', { name: 'Download' })).toHaveAttribute('href', `${PDF}/content?download=1`);
  const address = screen.getByLabelText<HTMLInputElement>('Public link');
  fireEvent.focus(address);
  expect(address.selectionEnd).toBe(address.value.length);
  click('quote.pdf (CRM)');
  expect(onOpen).toHaveBeenCalledWith('c1');
});

test('a file of another portal is read only and says where it is used', async () => {
  open(detail(crmFile({ kind: 'image', mime: 'image/png' })));
  expect(await screen.findByText('Deals')).toBeInTheDocument();
  expect(screen.getByText('r9')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Open CRM' })).toHaveAttribute('href', 'https://crm.dashapp.cloud');
  expect(screen.queryByRole('button', { name: 'Delete' })).toBeNull();
  fireEvent.error(screen.getByRole('img', { name: 'quote.pdf' }));
  expect(screen.getByText('It cannot be shown here. Open it in CRM.')).toBeInTheDocument();
});

test('a portal this person cannot open, and a file no record holds yet', async () => {
  open(detail(crmFile({ portal: 'legal', module: null, field: null, record: null, previews: false })), {}, 'member');
  expect(await screen.findByText('Not linked to a record yet')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Open legal' })).toHaveAttribute('href', 'https://crm.dashapp.cloud/api/o/acme/files/c1');
  expect(screen.getByText(/has no preview/)).toBeInTheDocument();
});

test('videos and sound play here', async () => {
  open(detail(file({ kind: 'video', mime: 'video/mp4', name: 'tour.mp4' })));
  fireEvent.error(await screen.findByLabelText('tour.mp4', { selector: 'video' }));
  expect(screen.getByText('It cannot be shown here. Download it to open it.')).toBeInTheDocument();
});
test('sound plays here', async () => {
  open(detail(file({ kind: 'audio', mime: 'audio/mpeg', name: 'call.mp3' })));
  expect(await screen.findByLabelText('call.mp3', { selector: 'audio' })).toHaveAttribute('controls');
});

test('rename, move, share and note', async () => {
  const { api, onChanged } = open(detail(file()), { [`PUT ${PDF}`]: { status: 422, body: { error: 'Check the name.', fields: { name: 'Enter a name.' } } } });
  fireEvent.click(await screen.findByRole('button', { name: 'Rename, move, share' }));
  type(/^Name/, '');
  click('Save');
  expect(await screen.findByText('Enter a name.')).toBeInTheDocument();
  api.set(`PUT ${PDF}`, { status: 422, body: { error: 'This folder is gone.', fields: { folder: 'Gone' } } });
  type(/^Name/, 'offer.pdf');
  click('Save');
  expect(await screen.findByText('This folder is gone.')).toBeInTheDocument();
  await pick('Folder', 'Marketing / Banners');
  await pick('Who can see it', 'Public link');
  type('Note', ' Signed ');
  api.set(`PUT ${PDF}`, detail(file()));
  click('Save');
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
  expect(api.to(`PUT ${PDF}`).at(-1)!.body).toEqual({ name: 'offer.pdf', folder: 'd2', visibility: 'public', note: 'Signed', publicDays: 30 });
});

test('a public link keeps its day, or works for other days from today', async () => {
  const { api } = open(detail(file({ visibility: 'public', publicUntil: END })), { [`PUT ${PDF}`]: {} });
  fireEvent.click(await screen.findByRole('button', { name: 'Rename, move, share' }));
  expect(screen.getByText(`It works until ${formatDateTime(END)}. Enter days from today to change that.`)).toBeInTheDocument();
  type('Days the public link works', '0');
  click('Save');
  expect(await screen.findByText('Enter a whole number from 1 to 365.')).toBeInTheDocument();
  expect(api.to(`PUT ${PDF}`)).toHaveLength(0);
  type('Days the public link works', '90');
  click('Save');
  await waitFor(() => expect(api.to(`PUT ${PDF}`)[0]!.body).toMatchObject({ visibility: 'public', publicDays: 90 }));
  await closed();
  fireEvent.click(await screen.findByRole('button', { name: 'Rename, move, share' }));
  click('Save');
  await waitFor(() => expect(api.to(`PUT ${PDF}`)).toHaveLength(2));
  expect(api.to(`PUT ${PDF}`)[1]!.body).not.toHaveProperty('publicDays');
});

test('a public link gets a new address after a question', async () => {
  const { api, onChanged } = open(detail(file({ visibility: 'public', publicUntil: END }), { publicUrl: 'https://uploads.dashapp.cloud/api/f/k', publicOpens: 4 }), { [`PUT ${PDF}`]: { status: 409, body: { error: 'Somebody changed it.' } } });
  expect(await screen.findByText(/Opened 4 times\.$/)).toBeInTheDocument();
  click('New address');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await closed();
  click('New address');
  fireEvent.click(within(await screen.findByRole('dialog', { name: 'Give the public link a new address?' })).getByRole('button', { name: 'New address' }));
  await said('Somebody changed it.');
  expect(onChanged).not.toHaveBeenCalled();
  api.set(`PUT ${PDF}`, {});
  await closed();
  click('New address');
  fireEvent.click(within(await screen.findByRole('dialog', { name: 'Give the public link a new address?' })).getByRole('button', { name: 'New address' }));
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
  expect(api.to(`PUT ${PDF}`).at(-1)!.body).toEqual({ newAddress: true });
});

test('an empty note and folder are sent as none', async () => {
  const { api } = open(detail(file({ note: 'x', folder: 'd1' })), { [`PUT ${PDF}`]: {} });
  fireEvent.click(await screen.findByRole('button', { name: 'Rename, move, share' }));
  await pick('Folder', 'No folder (top level)');
  type('Note', '');
  click('Save');
  await waitFor(() => expect(api.to(`PUT ${PDF}`)[0]!.body).toMatchObject({ folder: null, note: null }));
});

test('delete asks why', async () => {
  const { api, onClose, onChanged } = open(detail(file()), { [`POST ${PDF}/delete`]: {} });
  fireEvent.click(await screen.findByRole('button', { name: 'Delete' }));
  const dialog = await screen.findByRole('dialog', { name: 'Move this file to the trash?' });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
  expect(await screen.findByText('Say why, in a few words.')).toBeInTheDocument();
  type(/^Reason/, ' Old copy ');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(onChanged).toHaveBeenCalled();
  expect(api.to(`POST ${PDF}/delete`)[0]!.body).toEqual({ reason: 'Old copy' });
});

test('replace sends the new bytes; a refusal is told', async () => {
  const up = `${LIB}/uploads`;
  const { api, onChanged } = open(detail(file()), { [`POST ${up}`]: { status: 400, body: { error: 'Too large.' } } });
  await screen.findByRole('button', { name: 'Replace' });
  upload('New file', []);
  const picker = screen.getByLabelText<HTMLInputElement>('New file');
  const clicked = vi.spyOn(picker, 'click');
  click('Replace');
  expect(clicked).toHaveBeenCalled();
  upload('New file', [new File(['abc'], 'new.pdf')]);
  expect(await screen.findByText('Too large.')).toBeInTheDocument();
  api.set(`POST ${up}`, { id: 'u1', partSize: 9, parts: 1 });
  api.set(`PUT ${up}/u1/parts/0`, { status: 204 });
  api.set(`POST ${up}/u1/finish`, file());
  upload('New file', [new File(['abc'], 'new.pdf')]);
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
  expect(api.to(`POST ${up}`)[1]!.body).toEqual({ name: 'new.pdf', size: 3, replace: 'f1' });
});

test('older versions can be opened and brought back', async () => {
  const { api, onChanged } = open(detail(file(), { versions: [{ n: 1, mime: 'application/pdf', size: 1024, width: null, height: null, at: '2026-11-01T10:00:00Z', by: 'asha@acme.com' }] }), { [`POST ${PDF}/versions/1/restore`]: { status: 404, body: { error: 'This version is not kept any more.' } } });
  expect(await screen.findByRole('link', { name: 'Open version 1' })).toHaveAttribute('href', `${PDF}/content?v=1&open=1`);
  click('Bring back version 1');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await closed();
  click('Bring back version 1');
  fireEvent.click(await screen.findByRole('button', { name: 'Bring back' }));
  expect(await screen.findByText('This version is not kept any more.')).toBeInTheDocument();
  expect(onChanged).not.toHaveBeenCalled();
  api.set(`POST ${PDF}/versions/1/restore`, {});
  await closed();
  click('Bring back version 1');
  fireEvent.click(await screen.findByRole('button', { name: 'Bring back' }));
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
});

const gone = { deletedAt: '2026-12-05T10:00:00Z', deletedBy: 'asha@acme.com', deleteReason: 'Twice here' };
test('a deleted file can be restored or, by an admin, deleted for good', async () => {
  const { api, onClose } = open(detail(file(gone)), { [`POST ${PDF}/restore`]: { status: 400, body: { error: 'The library is full.' } }, [`POST ${PDF}/purge`]: { status: 204 } });
  expect(await screen.findByText(/Deleted by Asha Rao.*Twice here/)).toBeInTheDocument();
  click('Restore');
  expect(await screen.findByText('The library is full.')).toBeInTheDocument();
  api.set(`POST ${PDF}/restore`, {});
  click('Restore');
  await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  click('Delete for good');
  type(/^Reason/, 'Private data');
  fireEvent.click(within(screen.getByRole('dialog', { name: 'Delete this file for good?' })).getByRole('button', { name: 'Delete for good' }));
  await waitFor(() => expect(onClose).toHaveBeenCalledTimes(2));
  expect(api.to(`POST ${PDF}/purge`)[0]!.body).toEqual({ reason: 'Private data' });
});

test('someone who may not change it only reads', async () => {
  open(detail(file({ ...gone, deletedBy: null, canChange: false }), { versions: [{ n: 1, mime: 'application/pdf', size: 1, width: 1, height: 1, at: '2026-11-01T10:00:00Z', by: 'x@acme.com' }] }), {}, 'member');
  expect(await screen.findByText(/^Deleted by/)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Restore|Delete|Bring back/ })).toBeNull();
});

test('a picture opens in the picture tools', async () => {
  drawing();
  const { onChanged, api } = open(detail(photo()), { [`GET ${LIB}/files/p1/content`]: () => new Response(new Blob(['x'])) });
  fireEvent.click(await screen.findByRole('button', { name: 'Edit picture' }));
  const save = await screen.findByRole('button', { name: 'Save new version' });
  await waitFor(() => expect(save).toBeEnabled());
  api.set(`POST ${LIB}/uploads`, { id: 'u1', partSize: 99, parts: 1 });
  api.set(`PUT ${LIB}/uploads/u1/parts/0`, { status: 204 });
  api.set(`POST ${LIB}/uploads/u1/finish`, photo());
  fireEvent.click(save);
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
});

test('a file that cannot be loaded can be tried again', async () => {
  const { api } = open(detail(file()), { [`GET ${PDF}`]: { status: 404, body: { error: 'This file does not exist.' } } });
  expect(await screen.findByText('This file does not exist.')).toBeInTheDocument();
  api.set(`GET ${PDF}`, detail(file()));
  click(/retry|try again/i);
  expect(await screen.findByText('Uploaded by')).toBeInTheDocument();
});

test('says where its copy in Google Drive is, or why there is none', async () => {
  open(detail(file({ version: 2 }), { drive: { current: false, link: 'https://drive.google.com/f9', at: '2026-12-02T10:00:00Z', error: 'Google Drive is full.' } }));
  expect(await screen.findByRole('link', { name: 'Copy in Google Drive' })).toHaveAttribute('href', 'https://drive.google.com/f9');
  expect(screen.getByText(/It is of an older version/)).toBeInTheDocument();
  expect(screen.getByText('Not copied to Google Drive: Google Drive is full. It is tried again by itself.')).toBeInTheDocument();
});
