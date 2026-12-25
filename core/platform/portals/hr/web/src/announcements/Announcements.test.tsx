import { checkForm, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, asha, HR, M, member, page, ravi } from '../fixtures.ts';
import { Announcements, announcementSchema, standing, type Announcement } from './Announcements.tsx';

const left = record({ name: 'Nia Old', email: 'nia@acme.com', department: 'Old desk', status: 'exited' }, { id: 'e9' });
const one: Announcement = {
  id: 'a1', title: 'Office moves', body: 'To floor 4', category: 'event', audience: 'department', department: 'Tech', employees: [], pinned: true,
  publishDate: '2026-01-02', expiresOn: '', status: 'published', version: 3, editedBy: 'hr@acme.com', editedAt: '2026-01-02T09:00:00Z',
};
const two: Announcement = { ...one, id: 'a2', title: 'Quiet word', audience: 'people', department: '', employees: ['e9'], status: 'draft', publishDate: '', expiresOn: '2027-01-01' };
const three: Announcement = { ...one, id: 'a3', title: 'Party', audience: 'all', department: '' };
const four: Announcement = { ...two, id: 'a4', title: 'Two of us', employees: ['e1', 'e2'] };
const routes = { [`GET ${HR}/announcements`]: { items: [one, two, three, four] }, [`GET ${M('employees')}`]: page([asha, ravi, left]) };
const open = () => renderPage(<Announcements title="Announcements" />, admin);
const choose = async (field: string | RegExp, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: field }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const save = () => userEvent.click(screen.getByRole('button', { name: 'Save' }));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Announcements of HR', () => {
  it('lists them with who sees each, and writes a new one for chosen people', async () => {
    const api = mockApi({ ...routes, [`POST ${HR}/announcements`]: one });
    open();
    const table = within(await screen.findByRole('table', { name: 'Announcements' }));
    for (const said of ['Tech', '1 person', '2 people', 'Everyone']) expect(table.getByText(said)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New announcement' }));
    await save();
    expect(await screen.findByText('Give it a title.')).toBeInTheDocument();
    expect(screen.getByText('Write the message.')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: /^Title/ }), { target: { value: 'Lunch' } });
    fireEvent.change(screen.getByRole('textbox', { name: /^Message/ }), { target: { value: 'At one' } });
    await choose('Who sees it', 'Chosen people');
    await choose(/^People/, 'Ravi Kumar (ravi@acme.com)');
    await save();
    await closed();
    expect(api.to(`POST ${HR}/announcements`)[0]!.body).toMatchObject({ title: 'Lunch', body: 'At one', audience: 'people', employees: ['e2'], department: '', status: 'published', pinned: false });
    expect(api.to(`GET ${HR}/announcements`)).toHaveLength(2);
  }, 40_000);

  it('changes one, keeps people who left as a choice, and deletes after a question', async () => {
    const api = mockApi({ ...routes, [`PUT ${HR}/announcements/a2`]: two, [`DELETE ${HR}/announcements/a1`]: { status: 204 } });
    open();
    await userEvent.click(await screen.findByText('Quiet word'));
    expect(screen.getByText('Nia Old (nia@acme.com)')).toBeInTheDocument();
    await save();
    await closed();
    expect(api.to(`PUT ${HR}/announcements/a2`)[0]!.body).toMatchObject({ version: 3, status: 'draft', employees: ['e9'] });
    await userEvent.click(screen.getByText('Office moves'));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    const ask = async () => within(await screen.findByRole('dialog', { name: 'Delete this announcement?' }));
    await userEvent.click((await ask()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Delete this announcement?' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click((await ask()).getByRole('button', { name: 'Delete' }));
    await closed();
    expect(api.to(`DELETE ${HR}/announcements/a1`)).toHaveLength(1);
    await userEvent.click(await screen.findByText('Party'));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await closed();
  }, 40_000);

  it('says how each stands, and checks who and the days', () => {
    const at = (more: Partial<Announcement>) => standing({ ...one, ...more }, '2026-02-01').label;
    expect([at({}), at({ status: 'draft' }), at({ publishDate: '2026-03-01' }), at({ expiresOn: '2026-01-31' })]).toEqual(['Out now', 'Draft', expect.stringMatching(/^From /), 'Over']);
    const values = { title: 'A', body: 'B', category: 'general', audience: 'people', department: '', employees: [], pinned: false, publishDate: '2026-03-02', expiresOn: '2026-03-01', status: 'draft' };
    expect(checkForm(announcementSchema, values).errors).toEqual({ employees: 'Choose at least one person.', expiresOn: 'The last day cannot be before the first one.' });
    expect(checkForm(announcementSchema, { ...values, audience: 'department', expiresOn: '' }).errors).toEqual({ department: 'Choose the department.' });
  });

  it('is only for HR', () => {
    mockApi({});
    renderPage(<Announcements title="Announcements" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});
