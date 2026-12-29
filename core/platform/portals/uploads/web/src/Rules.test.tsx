import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import { Rules } from './Rules.tsx';
import { click, closed, LIB, pick, rules, said, show, type } from './test/fixtures.ts';

const PUT = `PUT ${LIB}/rules`;
const setup = (routes = {}, role: 'admin' | 'member' = 'admin') => {
  const api = mockApi({ [`GET ${LIB}/rules`]: rules(), ...routes });
  show(<Rules title="Upload rules" />, { role });
  return api;
};
const confirm = async () => fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save rules' }));

test('changes the rules of the portals', async () => {
  const api = setup({ [`${PUT}/portals`]: { status: 422, body: { error: 'Check the rules.', fields: { videoMaxMb: 'Too large for this plan.' } } } });
  await screen.findByRole('region', { name: 'Rules for Portals' });
  type('Images: largest file (MB)', '');
  click('Save rules');
  expect(await screen.findByText('Enter a whole number from 1 to 50 MB.')).toBeInTheDocument();
  expect(screen.queryByRole('dialog')).toBeNull();
  type('Images: largest file (MB)', '20');
  type('Videos: largest file (MB)', '150');
  const archives = screen.getByRole('group', { name: 'Archives formats' });
  fireEvent.click(within(archives).getByRole('checkbox', { name: 'ZIP' }));
  fireEvent.click(within(archives).getByRole('checkbox', { name: 'GZ' }));
  fireEvent.click(within(archives).getByRole('checkbox', { name: 'ZIP' }));
  fireEvent.click(screen.getByRole('switch', { name: 'Make pictures smaller before they are sent' }));
  fireEvent.change(screen.getByRole('slider', { name: 'Picture quality' }), { target: { value: 60 } });
  await pick('Save pictures as', 'WebP');
  type('Days in the trash', '10');
  fireEvent.click(screen.getByRole('switch', { name: 'Keep a copy of every file in Google Drive' }));
  click('Save rules');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await closed();
  click('Save rules');
  await confirm();
  expect(await screen.findByText('Too large for this plan.')).toBeInTheDocument();
  api.set(`${PUT}/portals`, {});
  await confirm();
  await said('Upload rules saved.');
  const sent = api.to(`${PUT}/portals`)[1]!.body as { version: number; values: object };
  expect(sent.version).toBe(2);
  expect(sent.values).toMatchObject({ imageMaxMb: 20, videoMaxMb: 150, archiveFormats: ['zip'], compressImages: false, imageQuality: 60, convertTo: 'webp', trashDays: 10, driveCopies: true });
  expect(api.to(`GET ${LIB}/rules`)).toHaveLength(2);
});

test('each place has its own rules, which can be copied', async () => {
  const api = setup({ [`${PUT}/mobile`]: {} });
  await screen.findByRole('region', { name: 'Rules for Portals' });
  click('Mobile app', 'tab');
  const mobile = await screen.findByRole('region', { name: 'Rules for Mobile app' });
  expect(within(mobile).getByLabelText('Images: largest file (MB)')).toHaveValue(5);
  expect(within(mobile).queryByLabelText('Days in the trash')).toBeNull();
  expect(within(mobile).queryByRole('switch', { name: /Google Drive/ })).toBeNull();
  click('Copy from Portals');
  expect(within(mobile).getByLabelText('Images: largest file (MB)')).toHaveValue(15);
  click('Save rules');
  await confirm();
  await said('Upload rules saved.');
  const sent = api.to(`${PUT}/mobile`)[0]!.body as { version?: number; values: object };
  expect(sent.version).toBeUndefined();
  expect(sent.values).toMatchObject({ surface: 'mobile', title: 'Mobile app', imageMaxMb: 15 });
});

test('a member reads them; missing formats mean none', async () => {
  const view = rules();
  delete view.surfaces[0]!.values.audioFormats;
  setup({ [`GET ${LIB}/rules`]: view }, 'member');
  expect(await screen.findByText('Only admins change the rules.')).toBeInTheDocument();
  expect(screen.getByRole('checkbox', { name: 'MP3' })).not.toBeChecked();
  expect(screen.getByRole('checkbox', { name: 'ZIP' })).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save rules' })).toBeNull();
});

test('says when they cannot be loaded', async () => {
  setup({ [`GET ${LIB}/rules`]: { status: 500, body: { error: 'Away.' } } });
  expect(await screen.findByText('Away.')).toBeInTheDocument();
});
