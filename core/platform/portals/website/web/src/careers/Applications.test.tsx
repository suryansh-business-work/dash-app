import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { admin, API, job, M, page, R, settings } from '../fixtures.ts';
import { Applications } from './Applications.tsx';

vi.setConfig({ testTimeout: 30_000 });

const asha = record({
  name: 'Asha Rao', email: 'asha@mail.com', phone: '+919876543210', job: 'j1', role: 'Engineer', status: 'new', resumeUrl: 'https://cv.example.com/asha.pdf', coverNote: 'Keen to join.', experience: '4 years', noticePeriod: 'One month', expectedPay: '12 lakh',
}, { id: 'a1', version: 1, refs: { job: { id: 'j1', title: 'Backend Engineer', deleted: false } } });
const ravi = record({ name: 'Ravi', email: 'ravi@mail.com', role: 'Designer', status: 'hired', resume: { id: 'f1', name: 'ravi.pdf', mime: 'application/pdf', size: 10 } }, { id: 'a2' });
const LIST = `GET ${M('applications')}`;
const TOTALS = `GET ${API}/careers/applications/totals`;
const jobs = { rows: [{ job, status: 'open', imageUrl: null, applications: 1, applicants: 1, newApplications: 1, hrEmail: '' }], settings, careersUrl: null };
const base = (...all: (typeof asha)[]) => ({
  [LIST]: page(all), [TOTALS]: { applications: 2, applicants: 1, byStatus: { new: 1, hired: 1 } }, [`GET ${API}/careers/jobs`]: jobs,
  ...Object.fromEntries(all.map((a) => [`GET ${R('applications', a.id)}`, a])),
});
const open = (path = '/o/acme') => renderPage(<Applications title="Applications" />, { ...admin, path });
const row = async (name: string) => (await screen.findByText(name)).closest('tr')!;
const choose = async (box: HTMLElement, option: string) => {
  await userEvent.click(box);
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('Applications', () => {
  it('lists applications with their job and status under the totals', async () => {
    mockApi(base(asha, ravi));
    open();
    const first = await row('Asha Rao');
    expect(within(first).getByText('Backend Engineer')).toBeInTheDocument();
    expect(within(first).getByText('New')).toBeInTheDocument();
    expect(within(await row('Ravi')).getByText('Designer')).toBeInTheDocument();
    expect(await screen.findByText('From 1 person')).toBeInTheDocument();
  });

  it('filters by job and status, starting with the job in the address', async () => {
    const api = mockApi({ ...base(), [TOTALS]: { applications: 2, applicants: 2, byStatus: {} } });
    open('/o/acme?job=j1');
    expect(await screen.findByText('Nothing matches these filters.')).toBeInTheDocument();
    expect(await screen.findByText('From 2 people')).toBeInTheDocument();
    expect(api.to(LIST).at(-1)!.query.get('f.job')).toBe('j1');
    expect(api.to(TOTALS)[0]!.query.get('job')).toBe('j1');
    const pick = screen.getByRole('combobox', { name: 'Job' });
    await vi.waitFor(() => expect(pick).toHaveTextContent('Backend Engineer'));
    await choose(pick, 'Every job');
    expect(await screen.findByText('No applications yet.')).toBeInTheDocument();
    await choose(screen.getByRole('combobox', { name: 'Status' }), 'Shortlisted');
    await vi.waitFor(() => expect(api.to(LIST).at(-1)!.query.get('f.status')).toBe('shortlisted'));
  });

  it('moves one on and tells the applicant in HR’s words', async () => {
    const path = `POST ${API}/careers/applications/a1/status`;
    const api = mockApi({ ...base(asha), [path]: { status: 422, body: { error: 'Check the form', fields: { message: 'Too long' } } } });
    open();
    await userEvent.click(await screen.findByText('Asha Rao'));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByRole('link', { name: 'Open the resume' })).toHaveAttribute('href', 'https://cv.example.com/asha.pdf');
    expect(within(dialog).getByText('Keen to join.')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Save status' })).toBeDisabled();
    expect(within(dialog).queryByRole('switch')).not.toBeInTheDocument();
    await choose(within(dialog).getByRole('combobox', { name: 'Status' }), 'Shortlisted');
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Tell Asha Rao by email' }));
    fireEvent.change(within(dialog).getByLabelText('Your words'), { target: { value: ' See you on Monday. ' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save status' }));
    expect(await within(dialog).findByText('Too long')).toBeInTheDocument();
    api.set(path, asha);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save status' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(path)[1]!.body).toEqual({ status: 'shortlisted', tell: true, message: 'See you on Monday.', version: 1 });
    await vi.waitFor(() => expect(api.to(TOTALS)).toHaveLength(2));
  });

  it('deletes one from its window and several from the list', async () => {
    const api = mockApi({ ...base(asha, ravi), [`DELETE ${API}/careers/applications/a1`]: { status: 204 }, [`DELETE ${API}/careers/applications/a2`]: { status: 204 } });
    open('/o/acme?application=a1');
    const ask = async (answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
      const box = (await screen.findByText('Delete this application?')).closest('[role="dialog"]') as HTMLElement;
      await userEvent.click(within(box).getByRole('button', { name: answer }));
      await vi.waitFor(() => expect(screen.queryByText('Delete this application?')).not.toBeInTheDocument());
    };
    await ask('Cancel');
    expect(api.to(`DELETE ${API}/careers/applications/a1`)).toHaveLength(0);
    await ask('Delete');
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    for (const [names, question] of [[['Ravi'], 'Delete 1 application? The resumes are deleted too.'], [['Ravi', 'Asha Rao'], 'Delete 2 applications? The resumes are deleted too.']] as const) {
      for (const name of names) await userEvent.click(await screen.findByRole('checkbox', { name: `Select ${name}` }));
      await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
      const box = (await screen.findByText(question)).closest('[role="dialog"]') as HTMLElement;
      const before = api.to(LIST).length;
      await userEvent.click(within(box).getByRole('button', { name: names.length === 1 ? 'Cancel' : /^Delete/ }));
      if (names.length === 1) await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Ravi' }, { timeout: 5000 }));
      else await vi.waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(before));
    }
    expect(api.to(`DELETE ${API}/careers/applications/a2`)).toHaveLength(1);
  });

  it('links an uploaded resume', async () => {
    mockApi(base(ravi));
    open('/o/acme?application=a2');
    expect(await screen.findByRole('link', { name: 'ravi.pdf' })).toHaveAttribute('href', '/api/o/acme/files/f1');
  });

  it('shows the error when the list cannot load', async () => {
    mockApi({ ...base(), [LIST]: { status: 500, body: { error: 'Applications are unavailable' } } });
    open();
    expect(await screen.findByText('Applications are unavailable')).toBeInTheDocument();
  });

  it('shows an unknown status as it is, and closes an application unchanged', async () => {
    const odd = record({ name: 'Lee', email: 'lee@mail.com', role: 'Designer', status: 'withdrawn' }, { id: 'a3' });
    mockApi(base(odd));
    open();
    const first = await row('Lee');
    expect(within(first).getByText('withdrawn')).toBeInTheDocument();
    await userEvent.click(within(first).getByText('Lee'));
    const dialog = screen.getByRole('dialog');
    await vi.waitFor(() => expect(within(dialog).getAllByText('—')).toHaveLength(6));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('starts an application without a status as new', async () => {
    const fresh = record({ name: 'Mo', email: 'mo@mail.com', role: 'Designer' }, { id: 'a4' });
    mockApi(base(fresh));
    open('/o/acme?application=a4');
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByRole('combobox', { name: 'Status' })).toHaveTextContent('New');
    expect(within(dialog).getByRole('button', { name: 'Save status' })).toBeEnabled();
  });
});
