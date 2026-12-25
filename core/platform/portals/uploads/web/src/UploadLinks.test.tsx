import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { click, closed, folders, LIB, link, people, pick, said, show, type } from './test/fixtures.ts';
import { UploadLinks } from './UploadLinks.tsx';

const LIST = `GET ${LIB}/links`;
const items = [link(), link({ id: 'l2', title: 'Invoices', folderPath: null, status: 'expired', createdBy: 'x@acme.com', files: 0, lastAt: null })];
const setup = (routes = {}) => {
  const api = mockApi({ [LIST]: { items, people }, [`GET ${LIB}/folders`]: folders, ...routes });
  show(<UploadLinks title="Upload links" />);
  return api;
};

test('lists links and stops one', async () => {
  const api = setup({ [`POST ${LIB}/links/l1/revoke`]: { status: 404, body: { error: 'It is gone.' } } });
  await screen.findByText('Event photos');
  const table = screen.getByRole('table', { name: 'Upload links' });
  expect(screen.getByRole('link', { name: '2 of 10 (2 KB)' })).toHaveAttribute('href', '/o/acme/files?link=l1');
  expect(table).toHaveTextContent('0 of 10');
  expect(table).toHaveTextContent('None yet');
  expect(table).toHaveTextContent('Images, Videos, up to 25 MB');
  expect(table).toHaveTextContent('Top level');
  expect(table).toHaveTextContent('Expired');
  expect(screen.getAllByRole('button', { name: 'Stop' })).toHaveLength(1);
  click('Stop');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await closed();
  click('Stop');
  fireEvent.click(await screen.findByRole('button', { name: 'Stop link' }));
  await said('It is gone.');
  api.set(`POST ${LIB}/links/l1/revoke`, {});
  await closed();
  click('Stop');
  fireEvent.click(await screen.findByRole('button', { name: 'Stop link' }));
  await said('Link stopped.');
  expect(api.to(LIST)).toHaveLength(2);
});

test('makes a link, shows it once and copies it', async () => {
  const MAKE = `POST ${LIB}/links`;
  const api = setup({ [MAKE]: { status: 422, body: { error: 'Check the form.', fields: { title: 'Use other words.' } } } });
  await screen.findByText('Event photos');
  click('New upload link');
  click('Limits');
  click('More options');
  type('Files in all', '500');
  for (const name of ['Images', 'Documents']) fireEvent.click(screen.getByRole('checkbox', { name }));
  click('Make the link');
  expect(await screen.findByText('Say what you ask for.')).toBeInTheDocument();
  expect(screen.getByText('Enter a whole number from 1 to 100.')).toBeInTheDocument();
  expect(screen.getByText('Choose at least one type.')).toBeInTheDocument();
  type(/^What you ask for/, 'Logos');
  type('Message (optional)', 'Send SVG too');
  type('Files in all', '5');
  type('Largest file (MB)', '20');
  type('Days it works', '3');
  fireEvent.click(screen.getByRole('checkbox', { name: 'Images' }));
  fireEvent.click(screen.getByRole('switch', { name: 'Ask for the sender’s name and email' }));
  await pick('Put the files in', 'Legal');
  await pick('Who can see it', 'Only me');
  click('Make the link');
  expect(await screen.findByText('Use other words.')).toBeInTheDocument();
  api.set(MAKE, { ...link(), url: 'https://uploads.dashapp.cloud/s/abc' });
  click('Make the link');
  expect(await screen.findByDisplayValue('https://uploads.dashapp.cloud/s/abc')).toBeInTheDocument();
  expect(api.to(MAKE)[1]!.body).toEqual({ title: 'Logos', message: 'Send SVG too', kinds: ['image'], maxFiles: 5, maxMb: 20, days: 3, folder: 'd3', visibility: 'private', askName: false });
  await closed();
  const writeText = vi.fn(async () => undefined);
  vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
  click('Copy');
  await said('Link copied.');
  expect(writeText).toHaveBeenCalledWith('https://uploads.dashapp.cloud/s/abc');
  writeText.mockRejectedValue(new Error('no'));
  click('Copy');
  await said('The link could not be copied. Select it and copy it yourself.');
  click('Close');
  expect(screen.queryByDisplayValue(/abc/)).toBeNull();
}, 20_000);

test('an untouched folder is the top level, and cancel makes nothing', async () => {
  const api = setup({ [`GET ${LIB}/folders`]: { status: 500, body: {} }, [`POST ${LIB}/links`]: { url: 'https://x/s/1' } });
  await screen.findByText('Event photos');
  click('New upload link');
  click('Cancel');
  await closed();
  click('New upload link');
  type(/^What you ask for/, 'Logos');
  click('Make the link');
  await waitFor(() => expect(api.to(`POST ${LIB}/links`)[0]!.body).toMatchObject({ folder: null, askName: true }));
});

test('says when the links cannot be loaded', async () => {
  setup({ [LIST]: { status: 500, body: { error: 'Away.' } } });
  expect(await screen.findByText('Away.')).toBeInTheDocument();
});
