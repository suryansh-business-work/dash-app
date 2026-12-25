import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { SharedBug } from './api.ts';
import { BugDetail } from './BugDetail.tsx';
import { API, caseRecord, definition, member } from './fixtures.ts';
import { bugToken, PublicBug } from './PublicBug.tsx';

const LINKS = `GET ${API}/links`;
const MAKE = `POST ${API}/bugs/b1/share`;
const REVOKE = `POST ${API}/links/l1/revoke`;
const link = (over: object = {}) => ({ id: 'l1', status: 'active', createdBy: 'asha@acme.com', createdAt: '2026-12-10T10:00:00Z', expiresAt: null, ...over });
const page = { bug: { ...caseRecord, id: 'b1' }, error: null, stack: '', environments: [], lastDevice: '', statusChanges: [] };

describe('Links to a bug', () => {
  const open = async () => {
    renderPage(<BugDetail id="b1" />, { definition, session: member, path: '/o/acme/bugs?bug=b1' });
    await userEvent.click(await screen.findByRole('button', { name: 'Share' }));
    return screen.findByRole('dialog', { name: 'Share this bug' });
  };
  const routes = { [`GET ${API}/bugs/b1/page`]: page };

  it('makes one, shows it once and revokes it', async () => {
    const api = mockApi({ ...routes, [LINKS]: { items: [] }, [MAKE]: link({ url: 'https://tests.example.com/s/abc' }), [REVOKE]: link({ status: 'revoked' }) });
    const dialog = await open();
    expect(within(dialog).queryByRole('table')).not.toBeInTheDocument();
    api.set(LINKS, { items: [link(), link({ id: 'l2', status: 'expired', expiresAt: '2026-12-11T10:00:00Z' })] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Make a link' }));
    expect(await within(dialog).findByText('https://tests.example.com/s/abc')).toBeInTheDocument();
    expect(api.to(MAKE)[0]?.body).toEqual({ expiresInDays: 30 });
    expect(Object.fromEntries(api.to(LINKS)[0]!.query)).toEqual({ kind: 'bug', subject: 'b1' });
    const rows = await within(dialog).findByRole('table', { name: 'Links' });
    expect(rows).toHaveTextContent('No end date');
    expect(rows).toHaveTextContent('Expired');
    await userEvent.click(within(rows).getByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('The link no longer works.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when the links cannot be read', async () => {
    mockApi({ ...routes, [LINKS]: { status: 500, body: { error: 'No links now.' } } });
    expect(await within(await open()).findByText('No links now.')).toBeInTheDocument();
  });
});

describe('The page of a link', () => {
  const PAGE = 'GET /api/t/abc';
  const shared: SharedBug = {
    org: { name: 'Acme' },
    page: {
      title: 'Cart is empty', project: 'Shop', status: 'fixed', statusLabel: 'Fixed', severity: 'high', severityLabel: 'High', environment: 'Production', build: '1.4', dueDate: '2026-12-20',
      description: 'It loses the items.', steps: ['Open the cart', 'Press Pay'], occurrences: 9, createdAt: '2026-12-10T10:00:00Z', updatedAt: '2026-12-11T10:00:00Z',
    },
  };

  it('is only at the address of a link', () => {
    expect([bugToken('/s/a-b_1'), bugToken('/s/a/'), bugToken('/o/acme/bugs')]).toEqual(['a-b_1', 'a', null]);
  });

  it('shows the bug without an account', async () => {
    mockApi({ [PAGE]: shared });
    render(<PublicBug token="abc" />);
    expect(await screen.findByRole('heading', { name: 'Cart is empty' })).toBeInTheDocument();
    for (const text of ['Acme · Shop', 'Fixed', 'High', 'It loses the items.', 'Production', '9']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getAllByRole('listitem').map((li) => li.textContent)).toEqual(['Open the cart', 'Press Pay']);
  });

  it('leaves out what was not written', async () => {
    mockApi({ [PAGE]: { ...shared, page: { ...shared.page, project: null, status: 'open', statusLabel: 'Open', description: '', steps: [], dueDate: '' } } });
    render(<PublicBug token="abc" />);
    expect(await screen.findByText('Acme')).toBeInTheDocument();
    expect(screen.queryByText('What happens')).not.toBeInTheDocument();
    expect(screen.queryByText('Steps to see it')).not.toBeInTheDocument();
  });

  it('says why it cannot be read', async () => {
    const api = mockApi({ [PAGE]: { status: 410, body: { error: 'This link has expired.' } } });
    const first = render(<PublicBug token="abc" />);
    expect(await screen.findByText(/does not work any more/)).toBeInTheDocument();
    first.unmount();
    api.set(PAGE, { status: 429, body: { error: 'Slow down.' } });
    render(<PublicBug token="abc" />);
    expect(await screen.findByText(/try again in a moment/)).toBeInTheDocument();
  });
});
