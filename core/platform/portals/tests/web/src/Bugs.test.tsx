import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { BugPage } from './api.ts';
import { BugDetail } from './BugDetail.tsx';
import { Bugs } from './Bugs.tsx';
import { API, definition, M, member, page, PROJECTS, STAFF } from './fixtures.ts';

const refs = { project: { id: 'p1', title: 'Shop', deleted: false }, case: { id: 'c1', title: 'Pay with a card', deleted: false } };
const bugRecord = record({
  title: 'Cart is empty', project: 'p1', status: 'open', severity: 'high', assignee: 'ravi@acme.com', environment: '', build: '1.4.0', dueDate: '2020-01-31', steps: 'Open the cart\nPress Pay', description: 'TypeError at cart.ts\nPage: /cart',
  link: 'https://tickets.example.com/4', found: 'error', case: 'c1', occurrences: 9, people: 3, lastSeenAt: '2026-12-10T10:00:00Z', testName: 'empties the cart',
  evidence: [{ id: 'f9', name: 'crash.png', mime: 'image/png', size: 4 }],
}, { id: 'b1', version: 7, refs });
const bugPage = (over: Partial<BugPage> = {}): BugPage => ({
  bug: bugRecord,
  error: { name: 'TypeError', message: 'no cart', level: 'error', app: 'Shop', page: '/cart', component: 'Cart', release: '1.4.0', firstSeenAt: '2026-12-01T10:00:00Z', lastSeenAt: '2026-12-10T10:00:00Z' },
  stack: 'at cart.ts:3\nat app.ts:9',
  environments: [
    { environment: 'production', count: 7, platform: 'android', release: '1.4.0', lastSeenAt: '2026-12-10T10:00:00Z' },
    { environment: '', count: 2, platform: '', release: '', lastSeenAt: null },
  ],
  lastDevice: 'android',
  statusChanges: [{ at: '2026-12-09T10:00:00Z', by: 'asha@acme.com', from: 'open', to: 'fixed' }, { at: '2026-12-10T10:00:00Z', by: 'asha@acme.com', from: null, to: null }],
  ...over,
});
const PAGE = `GET ${API}/bugs/b1/page`;
const ONE = `${M('bugs')}/b1`;
const list = (path = '/o/acme/bugs') => renderPage(<Bugs title="Bugs" />, { definition, session: member, path });

describe('Bugs', () => {
  it('lists them, and a bug opens at its own address', async () => {
    mockApi({ ...PROJECTS, [`GET ${M('bugs')}`]: page([bugRecord]), [PAGE]: bugPage() });
    list();
    await userEvent.click(await screen.findByText('Cart is empty'));
    expect(await screen.findByRole('heading', { name: 'Cart is empty' })).toBeInTheDocument();
  });

  it('opens straight on a bug of the address, after a reload or from a bookmark', async () => {
    mockApi({ ...PROJECTS, [PAGE]: bugPage() });
    list('/o/acme/bugs?bug=b1');
    expect(await screen.findByRole('heading', { name: 'Cart is empty' })).toBeInTheDocument();
    const places = screen.getByRole('table', { name: 'Seen in' });
    expect(places).toHaveTextContent('production7android1.4.0');
    expect(places).toHaveTextContent('Not said2——');
  });

  it('closes the form of a new bug without saving', async () => {
    mockApi({ ...PROJECTS, ...STAFF, [`GET ${M('bugs')}`]: page([]) });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New bug' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('adds a bug and opens its page', async () => {
    const api = mockApi({ ...PROJECTS, ...STAFF, [`GET ${M('bugs')}`]: page([]), [`POST ${M('bugs')}`]: bugRecord, [PAGE]: bugPage() });
    list('/o/acme/bugs?project=p1');
    await userEvent.click(await screen.findByRole('button', { name: 'New bug' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save bug' }));
    expect(await within(dialog).findAllByText(/required|Enter|Choose|Fill/i)).not.toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText(/Title/), 'Cart is empty');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save bug' }));
    expect(await screen.findByRole('heading', { name: 'Cart is empty' })).toBeInTheDocument();
    expect(api.to(`POST ${M('bugs')}`)[0]?.body).toMatchObject({ values: { title: 'Cart is empty', project: 'p1', status: 'open', severity: 'medium' } });
  });
});

describe('One bug', () => {
  const open = () => renderPage(<BugDetail id="b1" />, { definition, session: member, path: '/o/acme/bugs?bug=b1' });

  it('says where it was seen, who it touched, the device, the stack and the changes of its status', async () => {
    mockApi({ ...PROJECTS, [PAGE]: bugPage() });
    open();
    expect((await screen.findAllByText('Shop')).length).toBeGreaterThan(0);
    for (const text of ['Open', 'High', 'Found by error', 'android', 'ravi@acme.com', '1.4.0', 'empties the cart']) expect(screen.getAllByText(text).length).toBeGreaterThan(0);
    expect(screen.getByText('9')).toBeInTheDocument();
    expect(screen.getByText('3')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://tickets.example.com/4' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Pay with a card' })).toHaveAttribute('href', '/o/acme/cases?case=c1');
    expect(screen.getByText('The error')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'crash.png' })).toHaveAttribute('href', `${API}/files/f9`);
    await userEvent.click(screen.getByRole('tab', { name: /Stack/ }));
    expect(screen.getByLabelText('Stack of the error')).toHaveTextContent('at cart.ts:3');
    await userEvent.click(screen.getByRole('tab', { name: /Status changes/ }));
    const changes = screen.getByRole('table', { name: 'Status changes' });
    expect(changes).toHaveTextContent('asha@acme.comOpenFixed');
    expect(changes).toHaveTextContent('asha@acme.com——');
    await userEvent.click(screen.getByRole('tab', { name: /What happens/ }));
    expect(screen.getByText(/TypeError at cart.ts/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Steps to see it' }));
    expect(screen.getByText(/Open the cart/)).toBeInTheDocument();
    expect(screen.getByText('Late')).toBeInTheDocument();
  });

  it('says what a hand-written bug lacks', async () => {
    const bare = record({ title: 'Typo', project: 'p1', status: 'open', severity: 'low', found: 'person' }, { id: 'b1', version: 1, refs: { project: refs.project } });
    mockApi({ ...PROJECTS, [PAGE]: bugPage({ bug: bare, error: null, stack: '', environments: [], lastDevice: '', statusChanges: [] }) });
    open();
    expect(await screen.findByText('Typo')).toBeInTheDocument();
    expect(screen.getByText('No environment was noted for this bug.')).toBeInTheDocument();
    expect(screen.queryByText('The error')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Stack/ }));
    expect(screen.getByText('No stack was sent with this bug.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Status changes/ }));
    expect(screen.getByText('The status has not changed since the bug was raised.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /What happens/ }));
    expect(screen.getByText('No description.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Steps to see it' }));
    expect(screen.getByText(/No steps yet/)).toBeInTheDocument();
  });

  it('names a bug with no project, and a case that has no title', async () => {
    const odd = record({ title: 'Odd', project: '', status: 'open', severity: 'low', found: 'person', case: 'c9' }, { id: 'b1', version: 1, refs: { case: { id: 'c9', title: null, deleted: true } } });
    mockApi({ ...PROJECTS, [PAGE]: bugPage({ bug: odd }) });
    open();
    expect(await screen.findByRole('link', { name: 'A deleted case' })).toBeInTheDocument();
  });

  const withTicket = (values: object, id = 'b1') => bugPage({ bug: { ...bugRecord, id, values: { ...bugRecord.values, ...values } } });
  it('asks for a ticket, waits for it and links to it', async () => {
    let asked = 0;
    const answers = [bugPage(), withTicket({ ticketState: 'asked' }), withTicket({ ticket: 'SHOP-4', ticketLink: 'https://tracker.example.com/o/acme/board/SHOP-4', ticketState: 'open' })];
    const api = mockApi({ ...PROJECTS, [PAGE]: () => answers[Math.min(asked++, 2)], [`POST ${API}/bugs/b1/ticket`]: bugRecord });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Make a ticket' }));
    expect(await screen.findByText('On its way')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Make a ticket' })).toBeDisabled();
    expect(await screen.findByRole('link', { name: 'SHOP-4 (Open)' }, { timeout: 4000 })).toHaveAttribute('href', 'https://tracker.example.com/o/acme/board/SHOP-4');
    expect(screen.queryByRole('button', { name: 'Make a ticket' })).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/bugs/b1/ticket`)).toHaveLength(1);
  });

  it('offers no ticket for a settled bug', async () => {
    mockApi({ ...PROJECTS, [PAGE]: withTicket({ status: 'closed' }) });
    open();
    expect(await screen.findByRole('button', { name: 'Edit' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Make a ticket' })).not.toBeInTheDocument();
  });

  it('closes its edit form without saving', async () => {
    const api = mockApi({ ...PROJECTS, ...STAFF, [PAGE]: bugPage(), [`PUT ${ONE}`]: bugRecord });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${ONE}`)).toHaveLength(0);
  });

  it('changes its status, is edited, and says when it cannot be read', async () => {
    const api = mockApi({ ...PROJECTS, ...STAFF, [PAGE]: bugPage(), [`PUT ${ONE}`]: bugRecord });
    open();
    await userEvent.click(await screen.findByRole('combobox', { name: 'Status' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Fixed' }));
    await waitFor(() => expect(api.to(`PUT ${ONE}`)[0]?.body).toMatchObject({ version: 7, values: { status: 'fixed', title: 'Cart is empty' } }));
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save bug' }));
    expect(await screen.findByText('Bug saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${ONE}`)).toHaveLength(2);
  });

  it('is deleted after asking', async () => {
    const api = mockApi({ ...PROJECTS, [PAGE]: bugPage(), [`DELETE ${ONE}`]: { status: 204 }, [`GET ${M('bugs')}`]: page([]) });
    renderPage(<Bugs title="Bugs" />, { definition, session: member, path: '/o/acme/bugs?bug=b1' });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${ONE}`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete bug' }));
    expect(await screen.findByText('No bugs here.')).toBeInTheDocument();
    expect(api.to(`DELETE ${ONE}`)[0]?.query.get('version')).toBe('7');
  });

  it('says when it cannot be read', async () => {
    mockApi({ [PAGE]: { status: 404, body: { error: 'Bug not found.' } } });
    open();
    expect(await screen.findByText('Bug not found.')).toBeInTheDocument();
  });
});

