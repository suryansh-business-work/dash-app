import { dates, formatDate } from '@dashapp/platform-ui';
import { checkForm, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, asha, HR, M, member, page, ravi } from '../fixtures.ts';
import { caseSchema, lastDayText, moveSchema, startSchema, type Exit } from './api.ts';
import { Exits } from './Exits.tsx';

const exit = (over: Partial<Exit> = {}): Exit => ({
  id: 'x1', employeeId: 'e1', employee: 'asha@acme.com', employeeName: 'Asha Rao', stage: 'resigned', open: true, exitType: 'resignation', resignedOn: '2026-12-01', lastDay: null, daysLeft: null,
  reason: 'A new city', knowledgeTransferDone: false, documentsIssued: false, interviewNotes: '', settlement: null, log: [{ stage: 'resigned', at: '2026-12-01T10:00:00Z', by: 'hr@acme.com', note: 'By phone' }],
  version: 1, held: [], checklist: null, ...over,
});
const notice = exit({ id: 'x2', employeeId: 'e2', employeeName: 'Ravi Kumar', stage: 'notice', lastDay: '2026-12-31', daysLeft: 12, held: [{ id: 'd1', title: 'Laptop' }], checklist: { id: 'c1', done: 1, total: 4 } });
const gone = exit({ id: 'x3', employeeId: 'e3', employeeName: 'Nia Old', stage: 'exited', open: false, lastDay: '2026-10-31', settlement: 1500 });
const stayed = exit({ id: 'x4', employeeName: 'Max Stay', stage: 'withdrawn', open: false });
const meera = record({ name: 'Meera Shah', email: 'meera@acme.com', status: 'active', manager: 'e1' }, { id: 'e5' });
const routes = { [`GET ${HR}/exits`]: { exits: [exit(), notice, gone, stayed] }, [`GET ${M('employees')}`]: page([asha, ravi, meera]) };
const open = (path = '/o/acme/exits') => renderPage(<Exits title="Exits" />, { ...admin, path });
const dialog = (name: string | RegExp) => within(screen.getByRole('dialog', { name }));

describe('Exits', () => {
  it('shows who leaves stage by stage, and the past ones in a table', async () => {
    mockApi(routes);
    open();
    const serving = within(await screen.findByRole('region', { name: 'Serving notice' }));
    expect(serving.getByText('Ravi Kumar')).toBeInTheDocument();
    expect(serving.getByText('12 days left')).toBeInTheDocument();
    expect(serving.getByText('1 to give back')).toBeInTheDocument();
    expect(serving.getByText('Checklist 1 of 4')).toBeInTheDocument();
    await userEvent.click(serving.getByRole('button', { name: 'Open the exit of Ravi Kumar' }));
    const drawer = dialog('Ravi Kumar');
    expect(drawer.getByText(/Still to be given back: Laptop/)).toBeInTheDocument();
    expect(drawer.getByRole('link', { name: 'Open checklists' })).toHaveAttribute('href', '/o/acme/checklists');
    expect(drawer.getByRole('button', { name: 'Clearance' })).toBeInTheDocument();
    expect(drawer.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    await userEvent.click(drawer.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('tab', { name: /^Past/ }));
    const past = within(await screen.findByRole('table', { name: 'Past exits' }));
    expect(past.getByText(formatDate('2026-10-31'))).toBeInTheDocument();
    await userEvent.click(past.getByText('Max Stay'));
    expect(await screen.findByRole('dialog', { name: 'Max Stay' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save notes' })).not.toBeInTheDocument();
  }, 30_000);

  it('starts an exit', async () => {
    const api = mockApi({ ...routes, [`GET ${HR}/exits`]: { exits: [] }, [`POST ${HR}/exits`]: exit() });
    open();
    expect(await screen.findByText('Nobody is leaving.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Start an exit' }));
    await userEvent.click(dialog('Start an exit').getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Start an exit' }));
    await userEvent.click(dialog('Start an exit').getByRole('button', { name: 'Start' }));
    expect(await screen.findByText('Choose who wants to leave.')).toBeInTheDocument();
    await userEvent.click(dialog('Start an exit').getByRole('combobox', { name: /Employee/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Asha Rao (asha@acme.com)' }));
    api.set(`GET ${HR}/exits`, { exits: [exit()] });
    await userEvent.click(dialog('Start an exit').getByRole('button', { name: 'Start' }));
    expect(await screen.findByRole('dialog', { name: 'Asha Rao' })).toBeInTheDocument();
    expect(api.to(`POST ${HR}/exits`)[0]!.body).toEqual({ employeeId: 'e1', resignedOn: dates.todayKey(), exitType: 'resignation', reason: '' });
  }, 30_000);

  it('approves with a last working day and someone for the reports', async () => {
    const api = mockApi({ ...routes, [`POST ${HR}/exits/x1/stage`]: exit({ stage: 'approved', lastDay: '2026-12-31', version: 2 }) });
    open('/o/acme/exits?exit=x1');
    await userEvent.click(await screen.findByRole('button', { name: 'Approve' }));
    const form = dialog('Move to “Approved”');
    // The notice period of 30 days from the day they told.
    expect(form.getByLabelText(/^Last working day/)).toHaveValue('2026-12-31');
    await userEvent.click(form.getByRole('button', { name: 'Approve' }));
    expect(await form.findByText('Choose who their reports go to.')).toBeInTheDocument();
    await userEvent.click(form.getByRole('combobox', { name: /Their reports go to/ }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi Kumar/ }));
    await userEvent.click(form.getByRole('button', { name: 'Approve' }));
    expect(await screen.findByText('Asha Rao: Approved.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(api.to(`POST ${HR}/exits/x1/stage`)[0]!.body).toEqual({ stage: 'approved', note: '', exitDate: '2026-12-31', eligibleForRehire: true, handOverTo: 'e2', removeAccess: true });
  }, 30_000);

  it('moves on, and asks why someone stays', async () => {
    const api = mockApi({ ...routes, [`POST ${HR}/exits/x2/stage`]: { status: 409, body: { error: 'Ravi Kumar works until 31 December' } } });
    open('/o/acme/exits?exit=x2');
    await userEvent.click(await screen.findByRole('button', { name: 'Exited' }));
    await userEvent.click(dialog('Move to “Exited”').getByRole('button', { name: 'Move' }));
    expect(await screen.findByText('Ravi Kumar works until 31 December')).toBeInTheDocument();
    await userEvent.click(dialog('Move to “Exited”').getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'They stay' }));
    const stays = await screen.findByRole('dialog', { name: 'Ravi Kumar stays' });
    await userEvent.click(within(stays).getByRole('button', { name: 'Withdraw the exit' }));
    expect(await within(stays).findByText('Say why they stay.')).toBeInTheDocument();
    await userEvent.type(within(stays).getByRole('textbox', { name: /Why they stay/ }), 'A new role');
    api.set(`POST ${HR}/exits/x2/stage`, { ...notice, stage: 'withdrawn', open: false });
    await userEvent.click(within(stays).getByRole('button', { name: 'Withdraw the exit' }));
    expect(await screen.findByText('Ravi Kumar: Withdrawn.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(api.to(`POST ${HR}/exits/x2/stage`)[1]!.body).toEqual({ stage: 'withdrawn', note: 'A new role' });
  }, 40_000);

  it('keeps HR’s notes and the settlement', async () => {
    const api = mockApi({ ...routes, [`PUT ${HR}/exits/x3`]: gone });
    open('/o/acme/exits?exit=x3');
    const amount = await screen.findByRole('textbox', { name: /Final settlement/ });
    expect(amount).toHaveValue('1500');
    await userEvent.clear(amount);
    await userEvent.type(amount, '-250.5');
    await userEvent.click(screen.getByRole('switch', { name: 'Work is handed over' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save notes' }));
    await waitFor(() => expect(api.to(`PUT ${HR}/exits/x3`)[0]?.body).toEqual({ knowledgeTransferDone: true, documentsIssued: false, interviewNotes: '', settlement: -250.5, version: 1 }));
  }, 30_000);

  it('takes the day of the resignation when no notice period is known', async () => {
    mockApi({ ...routes, [`GET ${M('employees')}`]: page([ravi]) });
    open('/o/acme/exits?exit=x1');
    await userEvent.click(await screen.findByRole('button', { name: 'Approve' }));
    const form = dialog('Move to “Approved”');
    const day = form.getByLabelText(/^Last working day/);
    expect(day).toHaveValue('2026-12-01');
    fireEvent.change(day, { target: { value: '' } });
    await userEvent.click(form.getByRole('button', { name: 'Approve' }));
    expect(await screen.findByText('Enter the last working day.')).toBeInTheDocument();
  });

  it('is only for HR', () => {
    mockApi({});
    renderPage(<Exits title="Exits" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});

describe('the rules of an exit', () => {
  it('says how long someone is still here', () => {
    expect(lastDayText(exit())).toBe('No last working day yet');
    expect(lastDayText(exit({ lastDay: '2026-12-01' }))).toBe('Last working day has passed');
    expect(lastDayText(exit({ lastDay: '2026-12-01', daysLeft: 0 }))).toBe('Today is the last working day');
    expect(lastDayText(exit({ lastDay: '2026-12-01', daysLeft: 1 }))).toBe('1 day left');
  });

  it('checks days, reasons and amounts', () => {
    const started = { employeeId: 'e1', exitType: 'resignation', resignedOn: dates.addDays(dates.todayKey(), 2), reason: '' };
    expect(checkForm(startSchema, started).errors).toEqual({ resignedOn: 'This day is still ahead' });
    expect(checkForm(startSchema, { ...started, resignedOn: 'soon' }).errors).toEqual({ resignedOn: 'Enter a date' });
    const approve = moveSchema('approved', exit(), false);
    expect(checkForm(approve, { note: '', exitDate: '2026-11-30', eligibleForRehire: false, handOverTo: '' }).errors).toEqual({ exitDate: 'The last day is before they resigned' });
    expect(checkForm(approve, { note: '', exitDate: '2026-13-30', eligibleForRehire: false, handOverTo: '' }).errors).toEqual({ exitDate: 'Enter a date' });
    const notes = { knowledgeTransferDone: false, documentsIssued: false, interviewNotes: '' };
    expect(checkForm(caseSchema, { ...notes, settlement: '1.234' }).errors).toEqual({ settlement: 'Use at most 2 decimals' });
    expect(checkForm(caseSchema, { ...notes, settlement: '' }).value).toMatchObject({ settlement: null });
  });
});
