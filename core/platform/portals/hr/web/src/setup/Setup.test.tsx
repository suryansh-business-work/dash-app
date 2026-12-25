import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, asha, HR, M, member, page, ravi } from '../fixtures.ts';
import { Company, CountryLeave } from './Company.tsx';
import { setup } from './fixtures.ts';
import { labelIn, LISTS, schemaOf, sources, startOf, TERMS, type Kind } from './lists.ts';

const routes = { [`GET ${HR}/setup`]: setup(), [`GET ${M('employees')}`]: page([asha, ravi]) };
const company = (tab = '') => renderPage(<Company title="Company setup" />, { ...admin, path: `/o/acme/company${tab && `?selectedtab=${tab}`}` });
const dialog = () => within(screen.getByRole('dialog'));
const pick = async (field: RegExp | string, choice: string) => {
  await userEvent.click(dialog().getByRole('combobox', { name: field }));
  await userEvent.click(await screen.findByRole('option', { name: choice }));
};

describe('Company setup', () => {
  it('shows each list with who uses its entries', async () => {
    mockApi(routes);
    company();
    const table = within(await screen.findByRole('table', { name: 'Departments' }));
    expect(table.getByText('Asha Rao')).toBeInTheDocument();
    expect(table.getByText('3')).toBeInTheDocument();
    expect(table.getByText('Off')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /^Positions/ }));
    const positions = within(await screen.findByRole('table', { name: 'Positions' }));
    expect(positions.getByText('Tech')).toBeInTheDocument();
    expect(positions.getByText('Full-time')).toBeInTheDocument();
    expect(positions.getByText(/2,500\.5/)).toBeInTheDocument();
  });

  it('adds an entry, with the choices of the other lists and the server’s answer at its field', async () => {
    const api = mockApi({ ...routes, [`POST ${HR}/setup/position`]: { status: 422, body: { error: 'Check the fields', fields: { name: 'There is already a position with this name' } } } });
    company('position');
    await userEvent.click(await screen.findByRole('button', { name: 'New position' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Name the position.')).toBeInTheDocument();
    expect(screen.getByText('Choose the department.')).toBeInTheDocument();
    await userEvent.type(dialog().getByRole('textbox', { name: /^Name/ }), ' Designer ');
    await userEvent.click(dialog().getByRole('combobox', { name: /^Department/ }));
    expect(screen.queryByRole('option', { name: 'Old desk' })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Tech' }));
    await userEvent.click(dialog().getByRole('button', { name: 'More options' }));
    await userEvent.type(dialog().getByRole('textbox', { name: /Lowest pay/ }), '500');
    await userEvent.type(dialog().getByRole('spinbutton', { name: /Seats planned/ }), '2');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('There is already a position with this name')).toBeInTheDocument();
    expect(api.to(`POST ${HR}/setup/position`)[0]!.body).toEqual({
      name: 'Designer', active: true, values: { department: 'd1', code: '', grade: '', employmentType: '', headcount: 2, minPay: 500, description: '' },
    });
    api.set(`POST ${HR}/setup/position`, {});
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`GET ${HR}/setup`)).toHaveLength(2);
  }, 30_000);

  it('changes an entry of every kind of field', async () => {
    const api = mockApi({ ...routes, [`PUT ${HR}/setup/location/l1`]: {}, [`PUT ${HR}/setup/shift/s1`]: {}, [`PUT ${HR}/setup/employment-type/intern`]: {} });
    company('location');
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Pune' }));
    await userEvent.click(dialog().getByRole('button', { name: 'More options' }));
    expect(dialog().getByRole('combobox', { name: 'Time zone' })).toHaveValue('Asia/Kolkata');
    await pick('Country', 'United States');
    await userEvent.click(dialog().getByRole('switch', { name: 'In use' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${HR}/setup/location/l1`)[0]?.body).toMatchObject({ name: 'Pune', active: false, version: 1, values: { country: 'us', city: 'Pune' } }));
    await userEvent.click(screen.getByRole('tab', { name: /^Shifts/ }));
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Day' }));
    expect(dialog().getByLabelText(/^Starts/)).toHaveValue('09:30');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('tab', { name: /^Employment types/ }));
    expect(screen.queryByRole('button', { name: /^New/ })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Intern' }));
    await userEvent.click(dialog().getByRole('switch', { name: 'Paid in payroll' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${HR}/setup/employment-type/intern`)[0]?.body).toMatchObject({ active: true, values: { payrollEligible: true } }));
  }, 30_000);

  it('removes an entry after a question, or says who still uses it', async () => {
    const api = mockApi({ ...routes, [`DELETE ${HR}/setup/team/t1`]: { status: 409, body: { error: 'Core stays because 2 people have it.' } } });
    company('team');
    await userEvent.click(await screen.findByRole('button', { name: 'Remove Core' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${HR}/setup/team/t1`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Remove Core' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('Core stays because 2 people have it.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    api.set(`DELETE ${HR}/setup/team/t1`, {});
    await userEvent.click(await screen.findByRole('button', { name: 'Remove Core' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('“Core” is removed.', undefined, { timeout: 10_000 })).toBeInTheDocument();
  }, 40_000);

  it('is only for HR', () => {
    mockApi({});
    renderPage(<Company title="Company setup" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});

describe('Leave by country', () => {
  it('names a rule by its country and leave type', async () => {
    const api = mockApi({ ...routes, [`PUT ${HR}/setup/leave-terms/lt1`]: {} });
    renderPage(<CountryLeave title="Leave by country" />, { ...admin, path: '/o/acme/country-leave' });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit India, Casual leave' }));
    await userEvent.clear(dialog().getByRole('spinbutton', { name: /Days a year/ }));
    await userEvent.type(dialog().getByRole('spinbutton', { name: /Days a year/ }), '10.3');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use whole or half days')).toBeInTheDocument();
    await userEvent.type(dialog().getByRole('spinbutton', { name: /Days a year/ }), '{backspace}5');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${HR}/setup/leave-terms/lt1`)[0]?.body).toMatchObject({ name: '', values: { country: 'in', leaveType: 'casual', offered: true, annualQuota: 10.5, carryForwardMax: 0 } }));
  }, 30_000);
});

describe('the rules of a list', () => {
  const list = (kind: Kind) => LISTS.find((l) => l.kind === kind)!;

  it('compares the pay range and the times of a shift', () => {
    const grade = schemaOf(list('grade'));
    expect(checkForm(grade, { ...startOf(list('grade'), null), name: 'G2', minPay: '10', maxPay: '5' }).errors).toEqual({ maxPay: 'The highest pay is below the lowest' });
    expect(checkForm(grade, { ...startOf(list('grade'), null), name: 'G2', minPay: '5', maxPay: '10', level: '' }).value).toMatchObject({ name: 'G2', minPay: 5, maxPay: 10 });
    const shift = { ...startOf(list('shift'), null), name: 'Night', starts: '22:00', ends: '22:00' };
    expect(checkForm(schemaOf(list('shift')), shift).errors).toEqual({ ends: 'A shift cannot end when it starts' });
    expect(checkForm(schemaOf(TERMS), startOf(TERMS, null)).errors).toMatchObject({ country: 'Choose the country.', annualQuota: 'Enter the days a year.' });
  });

  it('offers what is in use, and what the entry already has', () => {
    const left = { ...ravi, id: 'e9', values: { ...ravi.values, status: 'exited' } };
    const employment = { options: [], label: () => '', offered: () => [{ value: 'full-time', label: 'Full-time' }], initial: () => '' };
    const of = sources(setup(), [asha, left], employment as never);
    expect(of('department').map((o) => o.label)).toEqual(['Tech']);
    expect(of('department', 'd2')).toHaveLength(2);
    expect(of('people')).toEqual([{ value: 'e1', label: 'Asha Rao' }]);
    expect(of('people', 'e9')).toHaveLength(2);
    expect(of('employmentTypes')).toHaveLength(1);
    expect(labelIn(of('countries'), 'XX')).toBe('');
  });
});
