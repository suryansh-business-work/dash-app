/** The org chart: teams, the tree, adding, editing, moving and removing seats. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { HR, admin, member, page } from '../fixtures.ts';
import { REMOVE, SEAT, SEATS, SLOW, TEAMS, after, dialog, digits, head, item, panel, pick, press, rep, routes, team, type, valueOf } from './fixtures.ts';
import { OrgChart } from './OrgChart.tsx';

const open = (path?: string) => renderPage(<OrgChart title="Org chart" />, { ...admin, path });
const card = (name: string) => item(name).closest<HTMLElement>('.MuiPaper-root')!;
/** A fake DataTransfer that carries what dragstart puts on it. */
const transfer = () => {
  let data = '';
  return { setData: (_: string, value: string) => { data = value; }, getData: () => data };
};
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Org chart', () => {
  it('shows the seats of the current team, who sits in them and the cost', async () => {
    const api = mockApi(routes());
    open();
    expect(await screen.findByText('Head of sales')).toBeInTheDocument();
    expect(await screen.findByText('Head · Asha Rao')).toBeInTheDocument();
    expect(screen.getByText('Role · Open seat')).toBeInTheDocument();
    expect(screen.getByText('Who sells')).toBeInTheDocument();
    const cost = screen.getByRole('group', { name: 'Team cost' });
    expect(within(cost).getByText('Open seats').nextSibling).toHaveTextContent('1');
    expect(digits(within(cost).getByText('Monthly cost of filled seats').nextSibling)).toMatch(/^200000(00)?$/);
    expect(digits(within(cost).getByText('Monthly cost when open seats fill').nextSibling)).toMatch(/^260000(00)?$/);
    expect(screen.queryByText('Monthly cost by employment')).not.toBeInTheDocument();
    expect(api.to(`GET ${SEATS}`)[0]!.query.get('f.structure')).toBe('t1');
  });

  it('splits the cost by employment type and leaves optional seats out', async () => {
    const seat = (id: string, values: Record<string, unknown>) => record({ title: id, structure: 't1', status: 'vacant', ...values }, { id });
    mockApi(routes([
      seat('a', { employmentType: 'contract', monthlyCost: 10000 }), seat('b', { employmentType: 'full-time', monthlyCost: 50000 }),
      seat('c', { employmentType: 'full-time', monthlyCost: 40000 }), seat('d', {}), seat('e', { employmentType: 'intern', status: 'optional', monthlyCost: 9000 }),
    ]));
    open();
    const rows = within(await screen.findByRole('list', { name: 'Monthly cost by employment' })).getAllByRole('listitem');
    expect(rows.map((r) => r.firstChild?.textContent)).toEqual(['Full-time · 2 seats', 'Contract · 1 seat', 'Not set · 1 seat']);
    expect(digits(rows[0]!.lastChild)).toMatch(/^90000(00)?$/);
  });

  it('adds a seat under another with exactly the form’s values, opens it and takes it back', async () => {
    const created = record({ title: 'SDR', structure: 't1', parent: 's1', kind: 'role', status: 'vacant', incomingName: 'Nia Roy' }, { id: 's3' });
    const api = mockApi({
      ...routes(), [`POST ${SEATS}`]: created, [`POST ${REMOVE('s3')}`]: { removed: ['s3'], moved: [] },
      [`GET ${SEAT('s3')}`]: { ...created, deletedAt: '2026-01-01T00:00:00Z' }, [`POST ${SEAT('s3')}/restore`]: created,
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Add under Head of sales' }));
    await press(dialog(), 'Add seat');
    expect(within(dialog()).getByText('Give the seat a title.')).toBeInTheDocument();
    await userEvent.type(within(dialog()).getByLabelText(/Title/), 'SDR');
    await userEvent.type(within(dialog()).getByLabelText('Monthly cost'), '-5');
    await press(dialog(), 'Add seat');
    expect(within(dialog()).getByText('Enter an amount of 0 or more.')).toBeInTheDocument();
    expect(api.to(`POST ${SEATS}`)).toHaveLength(0);
    await type(within(dialog()).getByLabelText('Monthly cost'), '45000');
    await userEvent.type(within(dialog()).getByLabelText('Department'), 'Sales');
    await userEvent.type(within(dialog()).getByLabelText('Who is joining'), 'Nia Roy');
    api.set(`GET ${SEATS}`, page([head, rep, created]));
    await press(dialog(), 'Add seat');
    expect(await screen.findByText('Role · Nia Roy is joining')).toBeInTheDocument();
    expect(api.to(`POST ${SEATS}`)[0]!.body).toEqual({
      values: {
        title: 'SDR', kind: 'role', person: null, incomingName: 'Nia Roy', department: 'Sales', employmentType: null, status: 'vacant', monthlyCost: 45000,
        sortOrder: null, responsibilities: null, notes: null, structure: 't1', parent: 's1',
      },
    });
    expect(await screen.findByRole('region', { name: 'Seat' })).toBeInTheDocument();
    expect(valueOf('Who is joining')).toBe('Nia Roy');
    expect(valueOf('Reports to')).toBe('Head of sales');

    await userEvent.click(screen.getByRole('button', { name: 'Undo: Add SDR' }));
    await waitFor(() => expect(api.to(`POST ${REMOVE('s3')}`)[0]!.body).toEqual({ withTeam: false }));
    await userEvent.click(await screen.findByRole('button', { name: 'Redo: Add SDR' }));
    await waitFor(() => expect(api.to(`POST ${SEAT('s3')}/restore`)).toHaveLength(1));
  }, SLOW);

  it('edits every field of a seat that had no kind or status, and puts only those back', async () => {
    const plain = record({ title: 'Helper', structure: 't1', incomingName: 'Nia Roy' }, { id: 's4', version: 5 });
    const values = {
      title: 'Helper', structure: 't1', kind: 'role', person: 'e1', incomingName: null, department: null, employmentType: 'intern', status: 'filled',
      monthlyCost: null, sortOrder: 3, responsibilities: 'Answers tickets', notes: 'Pilot',
    };
    const saved = after(plain, values);
    const api = mockApi({ ...routes([plain]), [`PUT ${SEAT('s4')}`]: saved, [`GET ${SEAT('s4')}`]: { ...saved, version: 9, values: { ...values, department: 'Ops' } } });
    open();
    await userEvent.click(await screen.findByText('Helper'));
    expect(valueOf('Kind')).toBe('—');
    expect(valueOf('Employment')).toBe('—');
    await press(panel(), 'Edit seat');
    await pick(within(dialog()).getByLabelText('Status'), 'Filled');
    await press(dialog(), 'Save');
    expect(within(dialog()).getByText('Choose who fills this seat')).toBeInTheDocument();
    await userEvent.click(within(dialog()).getByRole('combobox', { name: 'Person' }));
    expect(screen.queryByRole('option', { name: /Old Hand/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: /^Asha Rao/ }));
    expect(within(dialog()).queryByLabelText('Who is joining')).not.toBeInTheDocument();
    await pick(within(dialog()).getByLabelText('Employment'), 'Intern');
    await userEvent.type(within(dialog()).getByLabelText('Order'), '3');
    await userEvent.type(within(dialog()).getByLabelText('Responsibilities'), 'Answers tickets');
    await userEvent.type(within(dialog()).getByLabelText('Notes', { selector: 'input, textarea' }), 'Pilot');
    await press(dialog(), 'Save');
    await waitFor(() => expect(api.to(`PUT ${SEAT('s4')}`)).toHaveLength(1));
    expect(api.to(`PUT ${SEAT('s4')}`)[0]!.body).toEqual({ version: 5, values });

    // Someone set the department since; the undo leaves that alone.
    await userEvent.click(await screen.findByRole('button', { name: 'Undo: Edit Helper' }));
    await waitFor(() => expect(api.to(`PUT ${SEAT('s4')}`)).toHaveLength(2));
    expect(api.to(`PUT ${SEAT('s4')}`)[1]!.body).toEqual({
      version: 9,
      values: {
        title: 'Helper', structure: 't1', kind: null, person: null, incomingName: 'Nia Roy', department: 'Ops', employmentType: null, status: null,
        monthlyCost: null, sortOrder: null, responsibilities: null, notes: null,
      },
    });
    await userEvent.click(await screen.findByRole('button', { name: 'Redo: Edit Helper' }));
    await waitFor(() => expect(api.to(`PUT ${SEAT('s4')}`)).toHaveLength(3));
    expect(api.to(`PUT ${SEAT('s4')}`)[2]!.body).toEqual({ version: 9, values: { ...values, department: 'Ops' } });
  }, SLOW);

  it('lets an AI agent fill a seat without a person', async () => {
    const api = mockApi({ ...routes(), [`PUT ${SEAT('s2')}`]: rep });
    open('/o/acme?structure=t1&seat=s2');
    expect(await screen.findByRole('region', { name: 'Seat' })).toBeInTheDocument();
    await press(panel(), 'Edit seat');
    await pick(within(dialog()).getByLabelText('Kind'), 'AI agent');
    await pick(within(dialog()).getByLabelText('Status'), 'Filled');
    await press(dialog(), 'Save');
    await waitFor(() => expect(api.to(`PUT ${SEAT('s2')}`)[0]?.body).toMatchObject({ values: { kind: 'ai-agent', status: 'filled', person: null } }));
  }, SLOW);

  it('shows a seat’s details, links to the person and closes the panel', async () => {
    const filled = record({
      title: 'Ops lead', structure: 't1', kind: 'role', person: 'e9', status: 'filled', department: 'Ops', employmentType: 'contract',
      responsibilities: 'Runs the floor', notes: 'Hired via agency',
    }, { id: 's5' });
    mockApi(routes([head, filled]));
    open();
    expect(await screen.findByText('Role')).toBeInTheDocument();
    await userEvent.click(item('Ops lead'));
    expect(valueOf('Person')).toBe('—');
    expect(valueOf('Reports to')).toBe('—');
    expect(valueOf('Department')).toBe('Ops');
    expect(valueOf('Employment')).toBe('Contract');
    expect(valueOf('Monthly cost')).toBe('—');
    expect(within(panel()).getByText('Runs the floor')).toBeInTheDocument();
    expect(within(panel()).getByText('Hired via agency')).toBeInTheDocument();
    await userEvent.click(item('Head of sales'));
    expect(within(panel()).getByRole('link', { name: 'Asha Rao' })).toHaveAttribute('href', '/o/acme/people?employee=e1');
    await press(panel(), 'Close');
    expect(screen.queryByRole('region', { name: 'Seat' })).not.toBeInTheDocument();
  });

  it('removes a seat with nothing under it', async () => {
    const api = mockApi({ ...routes(), [`POST ${REMOVE('s2')}`]: { removed: ['s2'], moved: [] } });
    open();
    await userEvent.click(await screen.findByText('Account executive'));
    await press(panel(), 'Remove seat');
    expect(within(dialog()).queryByRole('radiogroup')).not.toBeInTheDocument();
    await press(dialog(), 'Cancel');
    await closed();
    expect(api.to(`POST ${REMOVE('s2')}`)).toHaveLength(0);
    await press(panel(), 'Remove seat');
    await press(dialog(), 'Remove');
    await closed();
    expect(api.to(`POST ${REMOVE('s2')}`)[0]!.body).toEqual({ withTeam: false });
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Seat' })).not.toBeInTheDocument());
  });

  it('asks what happens to the seats under the one that goes, and brings everything back', async () => {
    const gone = { deletedAt: '2026-01-01T00:00:00Z' };
    const junior = record({ title: 'Junior AE', structure: 't1', parent: 's2', kind: 'role', status: 'vacant' }, { id: 's3' });
    const api = mockApi({
      ...routes([head, rep, junior]), [`POST ${REMOVE('s2')}`]: { removed: ['s2'], moved: ['s3'] },
      [`GET ${SEAT('s2')}`]: { ...rep, ...gone }, [`POST ${SEAT('s2')}/restore`]: rep, [`GET ${SEAT('s3')}`]: after(junior, { parent: 's1' }), [`PUT ${SEAT('s3')}`]: junior,
    });
    open();
    await userEvent.click(await screen.findByText('Account executive'));
    await press(panel(), 'Remove seat');
    expect(within(dialog()).getByRole('radio', { name: 'Remove the seat under it too' })).not.toBeChecked();
    expect(within(dialog()).getByRole('radio', { name: 'Move the 1 seat under it to Head of sales' })).toBeChecked();
    await press(dialog(), 'Remove');
    const undo = async () => userEvent.click(await screen.findByRole('button', { name: 'Undo: Remove Account executive' }));
    await closed();
    await undo();
    await waitFor(() => expect(api.to(`PUT ${SEAT('s3')}`)[0]?.body).toMatchObject({ values: { parent: 's2' } }));
    expect(api.to(`POST ${SEAT('s2')}/restore`)).toHaveLength(1);
    await userEvent.click(await screen.findByRole('button', { name: 'Redo: Remove Account executive' }));
    await waitFor(() => expect(api.to(`POST ${REMOVE('s2')}`)).toHaveLength(2));
    // It is back already, as after a step that stopped half way: nothing to restore.
    api.set(`GET ${SEAT('s2')}`, rep);
    await undo();
    await waitFor(() => expect(api.to(`PUT ${SEAT('s3')}`)).toHaveLength(2));
    expect(api.to(`POST ${SEAT('s2')}/restore`)).toHaveLength(1);
  }, SLOW);

  it('removes a whole branch when asked to, and shows why it could not', async () => {
    const junior = record({ title: 'Junior AE', structure: 't1', parent: 's2', kind: 'role', status: 'vacant' }, { id: 's3' });
    const coach = record({ title: 'Coach', structure: 't1', parent: 's1', kind: 'role', status: 'vacant' }, { id: 's6' });
    const api = mockApi({ ...routes([head, rep, junior, coach]), [`POST ${REMOVE('s1')}`]: { status: 409, body: { error: 'Someone changed this seat' } } });
    open();
    await userEvent.click(await screen.findByText('Head of sales'));
    await press(panel(), 'Remove seat');
    expect(within(dialog()).getByRole('radio', { name: 'Move the 2 seats under it to the top' })).toBeChecked();
    await userEvent.click(within(dialog()).getByRole('radio', { name: 'Remove all 3 seats under it too' }));
    await press(dialog(), 'Remove');
    expect(await within(dialog()).findByText('Someone changed this seat')).toBeInTheDocument();
    expect(api.to(`POST ${REMOVE('s1')}`)[0]!.body).toEqual({ withTeam: true });
  });

  it('moves a seat to the top by dragging it, and shows a failed move until dismissed', async () => {
    const api = mockApi({ ...routes(), [`PUT ${SEAT('s2')}`]: after(rep, { parent: null }) });
    open();
    await screen.findByText('Account executive');
    const top = screen.getByText('Drop a card here to move it to the top.').parentElement!;
    const drag = () => {
      const dt = transfer();
      fireEvent.dragStart(card('Account executive'), { dataTransfer: dt });
      fireEvent.drop(top, { dataTransfer: dt });
    };
    drag();
    expect(await screen.findByRole('button', { name: 'Undo: Move Account executive' })).toBeEnabled();
    expect(api.to(`PUT ${SEAT('s2')}`)[0]!.body).toMatchObject({ version: 2, values: { parent: null } });

    api.set(`PUT ${SEAT('s2')}`, { status: 409, body: { error: 'Someone moved this seat' } });
    drag();
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Someone moved this seat');
    await press(alert, 'Close');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows every seat of a large team', async () => {
    const many = Array.from({ length: 103 }, (_, i) => record({ title: `Seat ${i}`, structure: 't1', status: 'vacant' }, { id: `m${i}` }));
    const api = mockApi({
      ...routes(),
      [`GET ${SEATS}`]: (call: { query: URLSearchParams }) => ({ ...page(call.query.get('page') === '2' ? many.slice(100) : many.slice(0, 100)), total: 103 }),
    });
    open();
    expect(await screen.findByText('Seat 102')).toBeInTheDocument();
    expect(api.to(`GET ${SEATS}`)).toHaveLength(2);
  }, SLOW);
});

describe('Teams of the org chart', () => {
  it('opens the first team when none is current, and switches to another', async () => {
    const old = record({ name: 'Old team', active: false }, { id: 't2' });
    const older = record({ name: 'Older team', active: false, description: 'Before the merger' }, { id: 't3' });
    const api = mockApi(routes([], [old, older]));
    open();
    expect(await screen.findByText('No seats yet. Add the first one.')).toBeInTheDocument();
    expect(api.to(`GET ${SEATS}`)[0]!.query.get('f.structure')).toBe('t2');
    expect(screen.queryByText('Before the merger')).not.toBeInTheDocument();
    await pick(screen.getByLabelText('Team structure'), 'Older team (not current)');
    expect(await screen.findByText('Before the merger')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${SEATS}`).at(-1)!.query.get('f.structure')).toBe('t3'));
  });

  it('creates the first team, and opens it', async () => {
    const created = record({ name: 'Tech', description: 'Builders', active: true }, { id: 't2' });
    const api = mockApi({ ...routes([], []), [`POST ${TEAMS}`]: created });
    open();
    expect(await screen.findByText('No team structures yet. Create one to start the org chart.')).toBeInTheDocument();
    await userEvent.click(item('New team structure'));
    await press(dialog(), 'Cancel');
    await closed();
    await userEvent.click(item('New team structure'));
    await press(dialog(), 'Create');
    expect(within(dialog()).getByText('Give the team a name.')).toBeInTheDocument();
    await userEvent.type(within(dialog()).getByLabelText(/Name/), 'Tech');
    await userEvent.type(within(dialog()).getByLabelText('Description'), 'Builders');
    api.set(`GET ${TEAMS}`, page([team, created]));
    await press(dialog(), 'Create');
    await waitFor(() => expect(api.to(`GET ${SEATS}`).at(-1)?.query.get('f.structure')).toBe('t2'));
    expect(screen.getByText('Builders', { selector: 'p' })).toBeInTheDocument();
    expect(api.to(`POST ${TEAMS}`)[0]!.body).toEqual({ values: { name: 'Tech', active: true, description: 'Builders' } });
  });

  it('edits a team and removes it with its seats', async () => {
    const api = mockApi({ ...routes(), [`PUT ${TEAMS}/t1`]: team, [`DELETE ${HR}/org/teams/t1`]: { seats: 2 } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit team' }));
    await type(within(dialog()).getByLabelText(/Name/), 'Field sales');
    await userEvent.clear(within(dialog()).getByLabelText('Description'));
    await userEvent.click(within(dialog()).getByRole('checkbox'));
    await press(dialog(), 'Save');
    await closed();
    expect(api.to(`PUT ${TEAMS}/t1`)[0]!.body).toEqual({ version: 2, values: { name: 'Field sales', description: null, active: false } });

    await userEvent.click(item('Remove team'));
    await press(dialog(), 'Cancel');
    await closed();
    await userEvent.click(item('Remove team'));
    api.set(`GET ${TEAMS}`, page([]));
    await press(dialog(), 'Remove team');
    expect(await screen.findByText(/No team structures yet/)).toBeInTheDocument();
    expect(api.to(`DELETE ${HR}/org/teams/t1`)).toHaveLength(1);
  });

  it('lists every team with its seats and cost, and opens one', async () => {
    const row = { description: null, active: true, seats: 2, filled: 1, open: 1, optional: 0, filledCost: 1000, openCost: 500, byEmployment: [] };
    const api = mockApi({
      ...routes([head, rep], [team, record({ name: 'Old team', active: false }, { id: 't2' })]),
      [`GET ${HR}/org/teams`]: { teams: [{ ...row, id: 't1', name: 'Sales team' }, { ...row, id: 't2', name: 'Old team', active: false, description: 'Before the merger', optional: 3 }] },
    });
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'All teams' }));
    const table = within(await screen.findByRole('table', { name: 'Teams' }));
    const total = within(table.getByRole('row', { name: /^All teams/ })).getAllByRole('cell').map((c) => digits(c));
    expect(total.slice(1, 5)).toEqual(['4', '2', '2', '3']);
    expect(total[6]).toMatch(/^3000(00)?$/);
    expect(table.getByText('Not current')).toBeInTheDocument();
    await userEvent.click(table.getByText('Old team'));
    await waitFor(() => expect(api.to(`GET ${SEATS}`).at(-1)!.query.get('f.structure')).toBe('t2'));
    expect(screen.getByRole('tab', { name: 'Chart' })).toHaveAttribute('aria-selected', 'true');
  });

  it('shows the error when teams cannot load', async () => {
    mockApi({ [`GET ${TEAMS}`]: { status: 500, body: { error: 'Structures are unavailable' } } });
    open();
    expect(await screen.findByText('Structures are unavailable')).toBeInTheDocument();
  });

  it('is not for members', () => {
    const api = mockApi({});
    renderPage(<OrgChart title="Org chart" />, member);
    expect(screen.getByText(/Only HR managers can open this/)).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});
