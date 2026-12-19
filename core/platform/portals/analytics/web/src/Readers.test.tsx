import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { BoardReaders, ReadersAnswer } from './api.ts';
import { API, show, toast } from './fixtures.ts';
import { Readers, readersLine } from './Readers.tsx';

const board = (over: Partial<BoardReaders> = {}): BoardReaders => ({ area: 'people', label: 'People', who: 'usual', emails: [], portals: ['HR'], ...over });
const answer: ReadersAnswer = {
  members: ['max@acme.com', 'ravi@acme.com'],
  boards: [board(), board({ area: 'growth', label: 'Growth', who: 'people', emails: ['max@acme.com', 'gone@acme.com'], portals: [] })],
};
const open = async (name: string) => {
  await userEvent.click(await screen.findByRole('button', { name: `Change who opens ${name}` }));
  return within(await screen.findByRole('dialog', { name: `Who opens ${name}?` }));
};
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Readers', () => {
  it('says who opens a dashboard', () => {
    expect(readersLine(board({ portals: ['HR', 'Finance'] }))).toBe('Owners, admins and who may open HR and Finance');
    expect(readersLine(board({ portals: [] }))).toBe('Everybody in Analytics');
    expect(readersLine(board({ who: 'team' }))).toBe('Everybody in Analytics');
    expect(readersLine(board({ who: 'managers' }))).toBe('Owners and admins');
    expect(readersLine(board({ who: 'people', emails: ['a@b.co'] }))).toBe('Owners, admins, a@b.co');
  });

  it('lets an admin choose members, or nobody but the managers', async () => {
    const api = mockApi({ [`GET ${API}/readers`]: answer, [`PUT ${API}/readers/people`]: {}, [`PUT ${API}/readers/growth`]: {} });
    show(<Readers />);
    expect(await screen.findByText('Usually: Everybody in Analytics')).toBeInTheDocument();
    const people = await open('People');
    await userEvent.click(people.getByRole('radio', { name: 'Owners, admins and the members I choose' }));
    await userEvent.click(people.getByRole('button', { name: 'Save' }));
    expect(await people.findByText('Choose who')).toBeInTheDocument();
    await userEvent.click(people.getByRole('checkbox', { name: 'ravi@acme.com' }));
    await userEvent.click(people.getByRole('button', { name: 'Save' }));
    await toast('Saved who opens People.');
    expect(api.to(`PUT ${API}/readers/people`)[0]!.body).toEqual({ who: 'people', emails: ['ravi@acme.com'] });
    await gone();

    const growth = await open('Growth');
    expect(growth.getByRole('checkbox', { name: 'max@acme.com' })).toBeChecked();
    await userEvent.click(growth.getByRole('radio', { name: 'Owners and admins only' }));
    expect(growth.queryByRole('checkbox')).not.toBeInTheDocument();
    await userEvent.click(growth.getByRole('button', { name: 'Save' }));
    await toast('Saved who opens Growth.');
    expect(api.to(`PUT ${API}/readers/growth`)[0]!.body).toEqual({ who: 'managers', emails: [] });
    await gone();
  });

  it('offers no members when there are none, and can be left', async () => {
    mockApi({ [`GET ${API}/readers`]: { ...answer, members: [] } });
    show(<Readers />);
    const dialog = await open('People');
    expect(dialog.getAllByRole('radio')).toHaveLength(3);
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await gone();
  });
});
