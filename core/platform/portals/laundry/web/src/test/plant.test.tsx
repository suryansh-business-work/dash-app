import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Load } from '../api.ts';
import { Batches, batchSchema } from '../plant/Batches.tsx';
import { Machines, statusSchema } from '../plant/Machines.tsx';
import { Production } from '../plant/Production.tsx';
import { Quality, reportSchema, settleSchema } from '../plant/Quality.tsx';
import { ScanStation, scanSchema } from '../plant/ScanStation.tsx';
import { Stock, stockSchema } from '../plant/Stock.tsx';
import { API, click, dialog, here, item, list, M, open, pick, press, record, refused, scan, tagPage, type } from './fixtures.tsx';

const load = (change: Partial<Load> = {}): Load => ({
  stages: [{ stage: 'washing', pieces: 3, kg: 1.5, express: 1 }],
  machines: [{ stage: 'washing', pieces: 3, kg: 1.5, machines: 2, working: 1, hours: 0.5 }, { stage: 'ironing', pieces: 0, kg: 0, machines: 0, working: 0, hours: null }],
  overdue: [{ id: 'o1', number: 'AND1024', dueAt: '2026-12-20T10:00:00Z', customer: 'Ida Moe' }], dueByTomorrow: 40, dailyCapacity: 10, overCapacity: true, ...change,
});

describe('production', () => {
  it('shows the load, a stage’s queue, and opens a piece or a late order', async () => {
    const { api } = open(Production, 'production', {
      [`GET ${API}/load`]: load(), [`GET ${API}/queue/washing`]: { total: 2, items: [{ ...item('i1', { express: true }).values, id: 'i1' }, { ...item('i2').values, id: 'i2' }] },
    });
    expect(await screen.findByText('More is due by tomorrow than the plant can do in two days.')).toBeInTheDocument();
    expect(screen.getByText('No machine')).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('table', { name: 'Waiting per stage' })).getByText('Washing'));
    const queue = await screen.findByRole('table', { name: 'Queue at Washing' });
    expect(within(queue).getAllByText('Express')).toHaveLength(2);
    fireEvent.click(within(queue).getByText('AND1024-01'));
    expect(here()).toBe('/scan?tag=AND1024-01');
    await pick('Branch', 'Andheri');
    await waitFor(() => expect(api.to(`GET ${API}/load`).at(-1)!.query.get('branch')).toBe('b1'));
  });

  it('opens a late order, and says when nothing waits', async () => {
    open(Production, 'production', { [`GET ${API}/load`]: load({ stages: [{ stage: 'stain', pieces: 0, kg: 0, express: 0 }], overCapacity: false }), [`GET ${API}/queue/stain`]: { total: 0, items: [] } });
    fireEvent.click(await screen.findByText('Stain treatment'));
    expect(await screen.findByText('Nothing waits here.')).toBeInTheDocument();
    expect(screen.queryByText(/More is due/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByText('AND1024'));
    expect(here()).toBe('/orders/o1');
  });
});

describe('the scan station', () => {
  it('needs an act', () => {
    expect(checkForm(scanSchema, { act: '' }).errors).toEqual({ act: 'Choose what happened.' });
  });

  it('finds a scanned piece and moves it on', async () => {
    const { api } = open(ScanStation, 'scan', { [`GET ${API}/tag/AND1024-01`]: tagPage(), [`POST ${API}/scan`]: { item: item('i1', { stage: 'drying' }), from: 'washing', to: 'drying', order: null } });
    scan('Tag', ' and1024-01 ');
    expect(await screen.findByRole('heading', { name: 'AND1024-01' })).toBeInTheDocument();
    expect(await screen.findByText('Shirt')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'History' })).getByText('Received')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Problems' })).getByText('Collar')).toBeInTheDocument();
    type('Note', 'Cotton 40');
    click('Save');
    await waitFor(() => expect(api.to(`POST ${API}/scan`)[0]!.body).toEqual({ tag: 'AND1024-01', act: 'done', stage: 'washing', note: 'Cotton 40' }));
    expect(await screen.findByText('AND1024-01 moved from Washing to Drying.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/tag/AND1024-01`)).toHaveLength(2);
  });

  it('holds a piece, says why a move was refused, and opens its order', async () => {
    const { api } = open(ScanStation, 'scan?tag=AND1024-01', {
      [`GET ${API}/tag/AND1024-01`]: tagPage({ express: true }, { history: [], issues: [] }), [`POST ${API}/scan`]: refused('This piece is on hold; resume it first.', { tag: 'Resume it first.' }),
    });
    expect(await screen.findByText('No moves yet.')).toBeInTheDocument();
    expect(screen.getByText('No problem reported.')).toBeInTheDocument();
    click('Hold', 'radio');
    click('Save');
    expect(await screen.findByText(/This piece is on hold; resume it first\./)).toBeInTheDocument();
    expect(api.to(`POST ${API}/scan`)[0]!.body).toMatchObject({ act: 'hold', stage: '' });
    click('Open the order');
    expect(here()).toBe('/orders/o1');
  });

  it('ignores an empty scan', () => {
    const { api } = open(ScanStation, 'scan');
    fireEvent.keyDown(screen.getByLabelText('Tag'), { key: 'a' });
    click('Find');
    expect(api.calls.filter((c) => c.path.includes('/tag/'))).toHaveLength(0);
  });
});

describe('batches', () => {
  it('needs a stage, a machine for a load, and pieces', () => {
    expect(checkForm(batchSchema, { kind: 'load', stage: '', machine: '', tags: [] }).errors).toEqual({ stage: 'Choose the stage.', machine: 'Choose the machine.', tags: 'Scan at least one piece.' });
    expect(checkForm(batchSchema, { kind: 'pack', stage: 'packing', machine: '', tags: ['A'] }).errors).toEqual({});
  });

  it('starts a load on a ready machine and finishes a running one', async () => {
    const running = record('l1', { number: 'L1001', kind: 'load', stage: 'washing', pieces: 2, weightKg: 1, status: 'running', startedAt: '2026-12-22T09:00:00Z' }, { machine: 'Washer 1' });
    const { api } = open(Batches, 'batches', {
      [`GET ${M}/machines`]: list(record('m1', { name: 'Washer 1', kind: 'washer', status: 'ready' }), record('m2', { name: 'Press 1', kind: 'press', status: 'ready' })),
      [`GET ${M}/batches`]: list(running), [`POST ${API}/batches`]: record('l2', { number: 'L1002' }),
      [`POST ${API}/batches/l1/finish`]: { batch: running, moved: 2, used: [{ name: 'Detergent', qty: 0.1, unit: 'kg', left: 4.9 }] },
    });
    await pick(/^Machine/, 'Washer 1');
    scan('Scan a piece', 'and1024-01');
    scan('Scan a piece', 'AND1024-01');
    scan('Scan a piece', 'AND1024-02');
    click('Take AND1024-02 out');
    type('Programme', 'Cotton 40');
    click('Start');
    await waitFor(() => expect(api.to(`POST ${API}/batches`)[0]!.body).toEqual({ kind: 'load', stage: 'washing', machine: 'm1', tags: ['AND1024-01'], program: 'Cotton 40' }));
    expect(await screen.findByText('Batch L1002 started.')).toBeInTheDocument();
    expect(screen.getByText('Nothing scanned yet.')).toBeInTheDocument();
    await press('Finish');
    expect(await screen.findByText('2 pieces moved on. Detergent: 0.1 kg used, 4.9 left.')).toBeInTheDocument();
    fireEvent.click(within(screen.getByText(/pieces moved on/).closest('.MuiAlert-root') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/pieces moved on/)).not.toBeInTheDocument();
  });

  it('packs without a machine, says when no machine fits, and shows why a start was refused', async () => {
    const { api } = open(Batches, 'batches', {
      [`GET ${M}/machines`]: list(record('m1', { name: 'Washer 1', kind: 'washer' })), [`GET ${M}/batches`]: list(), [`POST ${API}/batches`]: refused('No.', { tags: 'AND1024-01 is Washing, not Packing.' }),
      [`POST ${API}/batches/x/finish`]: refused('This batch is not running.'),
    });
    expect(await screen.findByText('Nothing is running.')).toBeInTheDocument();
    await pick(/^Stage/, 'Ironing');
    expect(screen.getByText('No ready machine does this stage.')).toBeInTheDocument();
    click('Packing', 'radio');
    expect(screen.queryByRole('combobox', { name: /^Machine/ })).not.toBeInTheDocument();
    click('Start');
    expect(await screen.findByText('Scan at least one piece.')).toBeInTheDocument();
    scan('Scan a piece', 'AND1024-01');
    click('Start');
    expect(await screen.findByText('AND1024-01 is Washing, not Packing.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/batches`)[0]!.body).toMatchObject({ kind: 'pack', stage: 'packing', machine: '' });
    click('A machine load', 'radio');
    expect(await screen.findByRole('combobox', { name: /^Machine/ })).toBeInTheDocument();
  });

  it('says when finishing fails', async () => {
    open(Batches, 'batches', {
      [`GET ${M}/machines`]: list(), [`GET ${M}/batches`]: list(record('l1', { number: 'L1001', stage: 'washing', status: 'running' })), [`POST ${API}/batches/l1/finish`]: { status: 409, body: { error: 'This batch is not running.' } },
    });
    await press('Finish');
    expect(await screen.findByText('This batch is not running.')).toBeInTheDocument();
  });
});

describe('quality', () => {
  it('checks a report and a settlement', () => {
    expect(checkForm(reportSchema, { tag: '', kind: '', severity: 'minor' }).errors).toEqual({ tag: 'Scan or type the tag.', kind: 'Choose what is wrong.' });
    expect(checkForm(settleSchema, { status: '', compensation: '-1' }).errors).toMatchObject({ status: 'Choose the outcome.', compensation: 'Amounts cannot be negative' });
  });

  const issues = list(
    record('x1', { title: 'AND1024-01 missing', kind: 'missing', status: 'open', worker: 'ravi@acme.com', compensation: 0 }),
    record('x2', { title: 'AND1024-02 damaged', kind: 'damaged', status: 'claim' }),
    record('x3', { title: 'AND1024-03 shrunk', kind: 'shrunk', status: 'settled', compensation: 300 }),
  );

  it('reports a problem with a piece', async () => {
    const { api } = open(Quality, 'quality', { [`GET ${M}/issues`]: issues, [`POST ${API}/issues`]: { issue: record('x4', {}), item: item('i1', { stage: 'hold' }) } });
    type(/^Tag/, ' and1024-01');
    await pick(/^What is wrong/, 'Damaged');
    await pick(/^How bad/, 'Major');
    type('Notes', 'Torn sleeve');
    click('Report');
    await waitFor(() => expect(api.to(`POST ${API}/issues`)[0]!.body).toEqual({ tag: 'AND1024-01', kind: 'damaged', severity: 'major', notes: 'Torn sleeve' }));
    expect(await screen.findByText('Reported. AND1024-01 is now On hold.')).toBeInTheDocument();
  });

  it('lets an owner settle an open problem', async () => {
    const { api } = open(Quality, 'quality', { [`GET ${M}/issues`]: issues, [`POST ${API}/issues/x1/settle`]: record('x1', {}) });
    const rows = await screen.findAllByRole('button', { name: 'Settle' });
    expect(rows).toHaveLength(2);
    fireEvent.click(rows[0]!);
    const d = await dialog();
    expect(d.getByText('ravi@acme.com')).toBeInTheDocument();
    fireEvent.mouseDown(d.getByRole('combobox', { name: /^Outcome/ }));
    fireEvent.click(await within(await screen.findByRole('listbox')).findByRole('option', { name: 'The piece was found' }));
    fireEvent.click(d.getByRole('button', { name: 'Settle' }));
    await waitFor(() => expect(api.to(`POST ${API}/issues/x1/settle`)[0]!.body).toEqual({ status: 'found', compensation: 0, deduction: 0, notes: '' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('offers no found piece for damage, and lets the dialog close', async () => {
    const { api } = open(Quality, 'quality', { [`GET ${M}/issues`]: issues, [`POST ${API}/issues/x2/settle`]: record('x2', {}) });
    fireEvent.click((await screen.findAllByRole('button', { name: 'Settle' }))[1]!);
    const d = await dialog();
    expect(d.getByText('Nobody is responsible.')).toBeInTheDocument();
    fireEvent.mouseDown(d.getByRole('combobox', { name: /^Outcome/ }));
    expect(within(await screen.findByRole('listbox')).queryByRole('option', { name: 'The piece was found' })).not.toBeInTheDocument();
    fireEvent.keyDown(await screen.findByRole('listbox'), { key: 'Escape' });
    fireEvent.change(d.getByLabelText('Paid to the customer'), { target: { value: '250' } });
    fireEvent.click(d.getByRole('button', { name: 'Settle' }));
    await waitFor(() => expect(api.to(`POST ${API}/issues/x2/settle`)[0]!.body).toMatchObject({ status: 'settled', compensation: 250 }));
  });

  it('shows members no settle button', async () => {
    open(Quality, 'quality', { [`GET ${M}/issues`]: issues }, 'member');
    expect(await screen.findByText('AND1024-01 missing')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Settle' })).not.toBeInTheDocument();
  });

  it('closes the settle dialog with Cancel', async () => {
    open(Quality, 'quality', { [`GET ${M}/issues`]: issues });
    fireEvent.click((await screen.findAllByRole('button', { name: 'Settle' }))[0]!);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('machines', () => {
  it('needs a reason for a breakdown', () => {
    expect(checkForm(statusSchema, { status: 'down', note: '' }).errors).toEqual({ note: 'Say what is wrong.' });
    expect(checkForm(statusSchema, { status: 'x' }).errors).toEqual({ status: 'Choose the state.' });
  });

  it('reports a machine down, and lists them all', async () => {
    const { api } = open(Machines, 'machines', {
      [`GET ${M}/machines`]: list(record('m1', { name: 'Washer 1', kind: 'washer', status: 'running', cycles: 12, nextService: '2027-01-10' }, { branch: 'Andheri' }), record('m2', { name: 'Press 1', kind: 'press', status: 'down' })),
      [`POST ${API}/machines/m1/status`]: record('m1', {}),
    });
    fireEvent.click((await screen.findAllByRole('button', { name: 'Change state' }))[0]!);
    const d = await dialog();
    expect(d.getByRole('radio', { name: 'Ready' })).toBeChecked();
    fireEvent.click(d.getByRole('radio', { name: 'Broken down' }));
    fireEvent.change(d.getByLabelText('Note'), { target: { value: 'Drum stuck' } });
    fireEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${API}/machines/m1/status`)[0]!.body).toEqual({ status: 'down', note: 'Drum stuck' }));
    expect(await screen.findByText('Washer 1 is saved.')).toBeInTheDocument();
    fireEvent.click((await screen.findAllByRole('button', { name: 'Change state' }))[1]!);
    expect((await dialog()).getByRole('radio', { name: 'Broken down' })).toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('All machines', 'tab');
    expect(await screen.findByRole('heading', { name: 'All machines' })).toBeInTheDocument();
  });
});

describe('stock', () => {
  it('checks the amount', () => {
    expect(checkForm(stockSchema, { kind: 'in', qty: '' }).errors).toEqual({ qty: 'Enter how much.' });
    expect(checkForm(stockSchema, { kind: 'in', qty: '-1' }).errors).toEqual({ qty: 'Use 0 or more.' });
  });

  const stock = list(
    record('k1', { name: 'Detergent', unit: 'kg', stock: 2, reorderAt: 5 }, { branch: 'Andheri' }),
    record('k2', { name: 'Hangers', unit: 'pcs', stock: 300, reorderAt: 50 }),
    record('k3', { name: 'Covers', unit: 'pcs' }),
  );

  it('takes stock in and shows what is low', async () => {
    const { api } = open(Stock, 'stock', { [`GET ${M}/consumables`]: stock, [`POST ${API}/consumables/k1/stock`]: record('k1', { stock: 12 }) });
    expect(await screen.findAllByText('Order more')).toHaveLength(2);
    expect(screen.getByText('Enough')).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Change stock' })[0]!);
    const d = await dialog();
    expect(d.getByRole('radio', { name: 'Counted' })).toBeInTheDocument();
    fireEvent.change(d.getByLabelText(/^How much/), { target: { value: '10' } });
    fireEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${API}/consumables/k1/stock`)[0]!.body).toEqual({ kind: 'in', qty: 10, note: '' }));
    expect(await screen.findByText('Detergent: 12 Kilos in stock.')).toBeInTheDocument();
  });

  it('lets a member take stock out but not count it', async () => {
    open(Stock, 'stock', { [`GET ${M}/consumables`]: stock }, 'member');
    fireEvent.click((await screen.findAllByRole('button', { name: 'Change stock' }))[2]!);
    const d = await dialog();
    expect(d.queryByRole('radio', { name: 'Counted' })).not.toBeInTheDocument();
    fireEvent.click(d.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
