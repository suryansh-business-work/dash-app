/** How someone works, and their photo, bio and links, on the profile and in the directory. */
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Profile } from '../api.ts';
import { admin, asha, details, directory, HR, M, page, ravi, settings } from '../fixtures.ts';
import { setup } from '../setup/fixtures.ts';
import type { Details } from './details.ts';
import { People } from './People.tsx';

const full: Details = {
  ...details, position: 'p1', team: 't1', names: { position: 'Senior engineer', team: 'Core', grade: '', shift: '' }, workTime: 'part', workFrom: 'hybrid', workNote: 'Tuesdays in the office',
  hoursPerDay: 6, workDays: ['mon', 'wed'], country: 'gb', city: 'Leeds', bio: 'Builds things', links: [{ label: 'Portfolio', url: 'https://asha.example' }], photo: 7, version: 7,
};
const profile = (d: Details): Profile => ({
  employee: asha, history: [], compensation: [], current: null, balances: null, adjustments: [], leave: [], targets: [], lines: [], manager: null, reports: [], seats: [], details: d,
});
const routes = (d: Details) => ({
  [`GET ${HR}/employees/e1/profile`]: profile(d), [`GET ${HR}/settings`]: { settings }, [`GET ${HR}/setup`]: setup(), [`GET ${M('employees')}`]: page([asha, ravi]),
});
const DETAILS = `PUT ${HR}/employees/e1/details`;
const open = (path = '/o/acme/people?employee=e1') => renderPage(<People title="People" />, { ...admin, path });
const action = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));
const dialog = () => within(screen.getByRole('dialog'));
const pictures = (make: () => Promise<unknown>) => {
  vi.stubGlobal('createImageBitmap', make);
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ drawImage: () => undefined } as never);
  vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockReturnValue('data:image/jpeg;base64,AAAA');
};

describe('Work arrangement', () => {
  it('stands on the job tab', async () => {
    mockApi(routes(full));
    open('/o/acme/people?employee=e1&selectedtab=job');
    expect(await screen.findByText('Senior engineer')).toBeInTheDocument();
    expect(screen.getByText('Office and remote · Tuesdays in the office')).toBeInTheDocument();
    expect(screen.getByText('Monday, Wednesday')).toBeInTheDocument();
    expect(screen.getByText('Leeds, United Kingdom')).toBeInTheDocument();
  });

  it('is changed with the entries of the company setup', async () => {
    const api = mockApi({ ...routes(details), [DETAILS]: full });
    open('/o/acme/people?employee=e1&selectedtab=job');
    expect(await screen.findAllByText('As the company')).toHaveLength(3);
    await action('Work arrangement');
    await userEvent.click(await screen.findByRole('combobox', { name: 'Team' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Core' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Hours and days' }));
    await userEvent.type(dialog().getByRole('spinbutton', { name: 'Hours a day' }), '30');
    await userEvent.click(dialog().getByRole('checkbox', { name: 'Monday' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use 0.25 to 24 hours')).toBeInTheDocument();
    await userEvent.clear(dialog().getByRole('spinbutton', { name: 'Hours a day' }));
    await userEvent.type(dialog().getByRole('spinbutton', { name: 'Hours a day' }), '7.5');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(DETAILS)[0]!.body).toEqual({
      position: '', team: 't1', grade: '', shift: '', workTime: '', workFrom: '', workNote: '', hoursPerDay: 7.5, workDays: ['mon'], country: '', region: '', city: '', version: 0,
    });
    expect(api.to(`GET ${HR}/employees/e1/profile`)).toHaveLength(2);
  }, 30_000);

  it('starts from what is set, and says when the setup cannot be read', async () => {
    const api = mockApi({ ...routes(full), [`GET ${HR}/setup`]: { status: 500, body: { error: 'The setup is unavailable' } } });
    open();
    await action('Work arrangement');
    expect(await screen.findByText('The setup is unavailable')).toBeInTheDocument();
    api.set(`GET ${HR}/setup`, setup());
    await action('Try again');
    expect(await screen.findByRole('combobox', { name: 'Position' })).toHaveValue('Senior engineer');
    await userEvent.click(dialog().getByRole('button', { name: 'Hours and days' }));
    expect(dialog().getByRole('spinbutton', { name: 'Hours a day' })).toHaveValue(6);
  });
});

describe('Photo, bio and links', () => {
  afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

  it('show on the profile and change there', async () => {
    const api = mockApi({ ...routes(full), [DETAILS]: full });
    pictures(async () => ({ width: 400, height: 300 }));
    open();
    expect(await screen.findByText('Builds things')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Portfolio' })).toHaveAttribute('href', 'https://asha.example');
    await action('Photo and bio');
    const clicked = vi.spyOn(HTMLInputElement.prototype, 'click');
    await userEvent.click(dialog().getByRole('button', { name: 'Change photo' }));
    expect(clicked).toHaveBeenCalled();
    await userEvent.upload(screen.getByLabelText('Photo'), new File(['x'], 'me.png', { type: 'image/png' }));
    await waitFor(() => expect(HTMLCanvasElement.prototype.toDataURL).toHaveBeenCalled());
    await userEvent.click(dialog().getByRole('button', { name: 'Add a link' }));
    const second = () => within(dialog().getByRole('group', { name: 'Link 2' }));
    await userEvent.type(second().getByRole('textbox', { name: /^Name/ }), 'Code');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Paste the link.')).toBeInTheDocument();
    await userEvent.type(second().getByRole('textbox', { name: /^Address/ }), 'https://code.example');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(DETAILS)[0]?.body).toEqual({
      bio: 'Builds things', links: [{ label: 'Portfolio', url: 'https://asha.example' }, { label: 'Code', url: 'https://code.example' }], photo: 'data:image/jpeg;base64,AAAA', version: 7,
    }));
  }, 30_000);

  it('refuse a file that is no picture, and take a photo away', async () => {
    const api = mockApi({ ...routes({ ...full, bio: '' }), [DETAILS]: full });
    pictures(() => Promise.reject(new Error('no picture')));
    open();
    await action('Photo and bio');
    await userEvent.upload(screen.getByLabelText('Photo'), new File(['x'], 'me.png', { type: 'image/png' }));
    expect(await screen.findByText(/This file is not a picture/)).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Take it away' }));
    expect(dialog().getByRole('button', { name: 'Add a photo' })).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(DETAILS)[0]?.body).toMatchObject({ photo: '' }));
  });
});

describe('Team in the directory', () => {
  it('is a column and a filter', async () => {
    const list = directory([asha], { teams: ['Core', 'Field'] });
    list.items[0]!.team = 'Core';
    const api = mockApi({ [`GET ${HR}/employees`]: list });
    open('/o/acme/people');
    expect(await screen.findByRole('cell', { name: 'Core' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Team' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Field' }));
    await waitFor(() => expect(api.to(`GET ${HR}/employees`).at(-1)!.query.get('team')).toBe('Field'));
  });
});
