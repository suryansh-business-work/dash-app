import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { mockApi, record, renderPage } from '../testing.tsx';
import { clock, dayAfter, dayOf, moment, Picker, RecordChoice, refTitle, Rows, send, useDesk, useOptions, useRecords } from './desk.tsx';

const api = '/api/o/acme';

function Look() {
  const desk = useDesk('orders');
  return (
    <>
      <p>{`${desk.org} ${String(desk.boss)} ${desk.parts.join('+')} ${desk.query.get('tab')}`}</p>
      <p>{desk.api('orders/o1', { day: 'x', none: '' })}</p>
      <button type="button" onClick={() => desk.go('/o2')}>Next</button>
      <button type="button" onClick={() => desk.open('orders')}>All</button>
      <button type="button" onClick={() => desk.open('orders', '/o3')}>Third</button>
    </>
  );
}

function Choose({ onChange }: Readonly<{ onChange: (v: string) => void }>) {
  const options = useOptions('companies', 'name', { stage: 'new' });
  return <><Picker label="Company" value="" options={options} onChange={onChange} none="Every company" /><Picker label="One" value="" options={[]} onChange={onChange} /></>;
}

const Newest = () => <>{useRecords('companies').items.map((r) => <p key={r.id}>{`${r.id} ${refTitle(r, 'owner')}`}</p>)}</>;

describe('a portal’s own pages', () => {
  it('show the newest records, with what they link to', async () => {
    const calls = mockApi({ [`GET ${api}/m/companies`]: { items: [{ ...record, id: 'c1', refs: { owner: { id: 'u1', title: 'Ida', deleted: false } } }, { ...record, id: 'c2', refs: undefined }], total: 2, page: 1, pageSize: 100 } });
    renderPage(<><Newest /><RecordChoice module="companies" field="stage" value="won" tones={{ won: 'good' }} /><RecordChoice module="companies" value="open" tones={{}} /></>);
    expect(await screen.findByText('c1 Ida')).toBeInTheDocument();
    expect(screen.getByText('c2')).toBeInTheDocument();
    expect(screen.getByText('open')).toBeInTheDocument();
    expect(calls.to(`GET ${api}/m/companies`)[0]!.query.get('sort')).toContain('createdAt');
  });

  it('write moments and days', () => {
    const at = new Date(2026, 11, 31, 9, 5);
    expect(clock(at.toISOString())).toBe('09:05');
    expect(dayOf(at)).toBe('2026-12-31');
    expect(dayAfter('2026-12-31', 1)).toBe('2027-01-01');
    expect(moment(at.toISOString())).toContain('2026');
  });

  it('know their address and go to others', async () => {
    renderPage(<Look />, { path: '/o/acme/orders/o1?tab=pay' });
    expect(screen.getByText('acme true o1 pay')).toBeInTheDocument();
    expect(screen.getByText(/^\/api\/o\/acme\/\w+\/orders\/o1\?day=x$/)).toBeInTheDocument();
    for (const [button, part] of [['Next', 'o2'], ['Third', 'o3'], ['All', '']]) {
      fireEvent.click(screen.getByRole('button', { name: button }));
      expect(await screen.findByText(`acme true ${part} null`, { normalizer: (s) => s })).toBeInTheDocument();
    }
  });

  it('offer records to choose from', async () => {
    const calls = mockApi({ [`GET ${api}/m/companies`]: { items: [{ ...record, id: 'c1', values: { name: 'Northwind' } }], total: 1, page: 1, pageSize: 100 }, [`POST ${api}/x`]: { ok: true } });
    const onChange = vi.fn();
    renderPage(<Choose onChange={onChange} />);
    await waitFor(() => expect(calls.to(`GET ${api}/m/companies`)[0]!.query.get('f.stage')).toBe('new'));
    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Company' }));
    const list = within(await screen.findByRole('listbox'));
    expect(list.getByRole('option', { name: 'Every company' })).toBeInTheDocument();
    fireEvent.click(await list.findByRole('option', { name: 'Northwind' }));
    expect(onChange).toHaveBeenCalledWith('c1');
    await expect(send('POST', `${api}/x`)).resolves.toEqual({ ok: true });
    expect(calls.to(`POST ${api}/x`)[0]!.body).toEqual({});
  });

  it('list rows that open, or say there are none', () => {
    const onOpen = vi.fn();
    const columns = [{ label: 'Name', cell: (r: string) => r }, { label: 'Length', cell: (r: string) => r.length, end: true }];
    const { rerender } = renderPage(<Rows label="Names" columns={columns} rows={['Ida']} empty="Nobody." id={(r) => r} onOpen={onOpen} />);
    fireEvent.click(screen.getByText('Ida'));
    expect(onOpen).toHaveBeenCalledWith('Ida');
    rerender(<Rows label="Names" columns={columns} rows={['Moe']} empty="Nobody." id={(r) => r} />);
    fireEvent.click(screen.getByText('Moe'));
    expect(onOpen).toHaveBeenCalledTimes(1);
    rerender(<Rows label="Names" columns={columns} rows={[]} empty="Nobody." id={(r) => r} />);
    expect(screen.getByText('Nobody.')).toBeInTheDocument();
  });
});
