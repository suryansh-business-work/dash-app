import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { PaperGroups as Answer } from './api.ts';
import { owner, definition, LEGAL, member } from './fixtures.ts';
import { PaperGroups } from './PaperGroups.tsx';

const GROUPS = `${LEGAL}/paper-groups`;
const contract = { id: 'c1', module: 'contracts', kind: 'contract', title: 'Employment contract' } as const;
const policy = { id: 'p1', module: 'policies', kind: 'policy', title: 'Code of conduct' } as const;
const joining = { id: 'g1', version: 2, name: 'Joining papers', description: 'For the first day', papers: [contract] };
const answer: Answer = { groups: [joining, { id: 'g2', version: 0, name: 'Old papers', description: null, papers: [] }], papers: [policy, contract] };

const open = (session = owner) => renderPage(<PaperGroups title="Groups of papers" />, { definition, session });
const dialog = () => within(screen.getByRole('dialog'));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Groups of papers', () => {
  it('makes, changes and deletes a group', async () => {
    const api = mockApi({ [`GET ${GROUPS}`]: answer, [`POST ${GROUPS}`]: {}, [`PUT ${GROUPS}/g1`]: {}, [`DELETE ${GROUPS}/g1`]: null });
    open();
    expect(await screen.findByRole('link', { name: 'Employment contract' })).toHaveAttribute('href', '/o/acme/contracts?open=c1');
    expect(screen.getByText('None of its papers is in use any more.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New group' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await dialog().findByText('Give it a name')).toBeInTheDocument();
    expect(dialog().getByText('Choose at least one paper')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText(/^Name/), 'Vendors');
    await userEvent.click(dialog().getByRole('combobox', { name: /^Papers/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Code of conduct (Policy)' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`POST ${GROUPS}`)[0]!.body).toEqual({ name: 'Vendors', description: '', papers: ['p1'] });

    await userEvent.click(screen.getByRole('button', { name: 'Change: Joining papers' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`PUT ${GROUPS}/g1`)[0]!.body).toEqual({ name: 'Joining papers', description: 'For the first day', papers: ['c1'], version: 2 });

    await userEvent.click(screen.getByRole('button', { name: 'Delete: Joining papers' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Delete' }));
    await closed();
    expect(api.to(`DELETE ${GROUPS}/g1`)).toHaveLength(1);
  });

  it('hands a group over and says what could not be sent', async () => {
    const api = mockApi({ [`GET ${GROUPS}`]: answer, [`POST ${GROUPS}/g1/hand`]: { asked: ['Employment contract'], left: [] } });
    open();
    const hand = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'Hand over: Joining papers' }));
      await userEvent.type(dialog().getByLabelText(/^Name/), 'Asha Rao');
      await userEvent.type(dialog().getByLabelText(/^Email/), 'asha@acme.com');
      await userEvent.click(dialog().getByRole('button', { name: 'Send' }));
      await closed();
    };
    await hand();
    expect(await screen.findByText('Sent: Employment contract.')).toBeInTheDocument();
    expect(api.to(`POST ${GROUPS}/g1/hand`)[0]!.body).toEqual({ person: { name: 'Asha Rao', email: 'asha@acme.com', designation: '' }, message: '' });
    api.set(`POST ${GROUPS}/g1/hand`, { asked: [], left: [{ title: 'Employment contract', why: 'Everyone has already signed this.' }] });
    await hand();
    expect(await screen.findByText('Nothing was sent.')).toBeInTheDocument();
    expect(screen.getByText('Employment contract: Everyone has already signed this.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Nothing was sent.')).not.toBeInTheDocument();
  });

  it('only shows them to a member, says when there are none, and when it failed', async () => {
    const api = mockApi({ [`GET ${GROUPS}`]: { status: 500, body: { error: 'Down for a moment' } } });
    const { unmount } = open(member);
    expect(await screen.findByText('Down for a moment')).toBeInTheDocument();
    unmount();
    api.set(`GET ${GROUPS}`, { groups: [], papers: [] });
    open(member);
    expect(await screen.findByText('No groups yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New group' })).not.toBeInTheDocument();
  });
});
