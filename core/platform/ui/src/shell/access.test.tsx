import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { PortalApp } from '../PortalApp.tsx';
import { definition, session } from '../test/fixtures.ts';
import { mockApi, record, renderPage, sessionAs } from '../testing.tsx';
import type { MemberLimits, OrgRole } from '../types.ts';
import { UserMenu } from './UserMenu.tsx';

const person = (name: string, role: OrgRole, limits: MemberLimits | null = null) => ({ name, email: `${name.toLowerCase()}@acme.com`, role, limits });
const pages = [{ id: 'overview', label: 'Overview', group: null }, { id: 'deals', label: 'Deals', group: 'Sales' }];
const LIST = 'GET /api/o/acme/access';

it('lets an owner give a member some pages, only to read', async () => {
  const user = userEvent.setup();
  const people = [person('Asha', 'owner'), person('Bela', 'admin'), person('Ravi', 'member'), person('Zoya', 'member', { readOnly: true, pages: null }), person('Yash', 'member', { readOnly: false, pages: ['deals'] }), { ...person('Uma', 'member'), byRole: true }];
  const api = mockApi({ [LIST]: { people, pages }, 'PUT /api/o/acme/access/ravi%40acme.com': { readOnly: true, pages: ['deals'] }, 'PUT /api/o/acme/access/yash%40acme.com': { readOnly: false, pages: null } });
  const as = sessionAs('crm', 'owner');
  renderPage(<UserMenu session={as} org={as.orgs[0]} />, { session: as });
  await user.click(screen.getByRole('button', { name: /Account/ }));
  await user.click(screen.getByRole('menuitem', { name: 'Who may do what' }));
  const list = await screen.findByRole('list', { name: 'People' });
  expect(within(list).getAllByRole('listitem').map((row) => row.textContent)).toEqual([
    'AshaOwner: everything', 'BelaAdmin: everything', 'RaviEvery page, and may change what members may changeChange',
    'ZoyaEvery page, only to readChange', 'YashOnly 1 pageChange', 'UmaEvery page, only to read because of a role from AdminChange',
  ]);

  await user.click(within(list).getByRole('button', { name: 'Change what Ravi may do' }));
  const dialog = await screen.findByRole('dialog', { name: 'What Ravi may do' });
  await user.click(within(dialog).getByRole('switch', { name: /Only read/ }));
  await user.click(within(dialog).getByRole('radio', { name: 'Only these' }));
  await user.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await within(dialog).findByText('Choose one or more pages.')).toBeInTheDocument();
  await user.click(within(dialog).getByRole('checkbox', { name: 'Sales: Deals' }));
  api.set(LIST, { people: people.map((p) => (p.name === 'Ravi' ? { ...p, limits: { readOnly: true, pages: ['deals'] } } : p)), pages });
  await user.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('Saved what Ravi may do.')).toBeInTheDocument();
  expect(api.to('PUT /api/o/acme/access/ravi%40acme.com')[0]!.body).toEqual({ readOnly: true, pages: ['deals'] });
  expect(await screen.findByText('Only 1 page, only to read')).toBeInTheDocument();

  await user.click(screen.getByRole('button', { name: 'Change what Yash may do' }));
  const yash = await screen.findByRole('dialog', { name: 'What Yash may do' });
  await user.click(within(yash).getByRole('radio', { name: 'Every page' }));
  await user.click(within(yash).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(api.to('PUT /api/o/acme/access/yash%40acme.com')[0]!.body).toEqual({ readOnly: false, pages: null }));
  await waitFor(() => expect(screen.queryByRole('dialog', { name: 'What Yash may do' })).not.toBeInTheDocument());

  await user.click(screen.getByRole('button', { name: 'Change what Uma may do' }));
  const uma = await screen.findByRole('dialog', { name: 'What Uma may do' });
  expect(within(uma).getByText('A role from Admin lets them only read, whatever is chosen here.')).toBeInTheDocument();
  await user.click(within(uma).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog', { name: 'What Uma may do' })).not.toBeInTheDocument());

  await user.click(screen.getByRole('button', { name: 'Change what Zoya may do' }));
  await user.click(within(await screen.findByRole('dialog', { name: 'What Zoya may do' })).getByRole('button', { name: 'Cancel' }));
  api.set(LIST, { people: [], pages });
  await user.type(screen.getByRole('textbox', { name: 'Search people' }), 'nobody');
  expect(await screen.findByText('Nobody found.')).toBeInTheDocument();
  expect(api.to(LIST).at(-1)!.query.get('q')).toBe('nobody');
  await user.click(screen.getByRole('button', { name: 'Close' }));
  await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Search people' })).not.toBeInTheDocument());
});

it('is not there for a member, and says when the list cannot be read', async () => {
  const member = sessionAs('crm', 'member');
  const view = renderPage(<UserMenu session={member} org={member.orgs[0]} />, { session: member });
  await userEvent.click(screen.getByRole('button', { name: /Account/ }));
  expect(screen.queryByRole('menuitem', { name: 'Who may do what' })).not.toBeInTheDocument();
  view.unmount();
  mockApi({ [LIST]: { status: 500, body: { error: 'The server is down' } } });
  renderPage(<UserMenu session={session} org={session.orgs[0]} />);
  await userEvent.click(screen.getByRole('button', { name: /Account/ }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Who may do what' }));
  expect(await screen.findByText('The server is down')).toBeInTheDocument();
});

it('shows somebody with limits only their pages, and nothing to change', async () => {
  window.history.pushState(null, '', '/o/acme');
  const limited = { ...session, orgs: [{ ...session.orgs[0]!, role: 'member' as const, limits: { readOnly: true, pages: ['deals'] } }] };
  mockApi({ 'GET /api/session': limited, 'GET /api/o/acme/m/deals': { items: [record({ name: 'Big deal', stage: 'new' })], total: 1, page: 1, pageSize: 25 } });
  render(<PortalApp definition={definition} />);
  expect(await screen.findByText('Big deal')).toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'Overview' })).not.toBeInTheDocument();
  expect(screen.getByText('Read only')).toBeInTheDocument();
  for (const name of ['New deal', 'Select']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
});
