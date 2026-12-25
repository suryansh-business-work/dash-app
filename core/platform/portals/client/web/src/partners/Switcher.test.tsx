import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import type { Seat } from './api.ts';
import { Switcher, ToPartners } from './Switcher.tsx';

const rao: Seat = { org: 'acme', orgName: 'Acme', partner: 'rao', name: 'Rao Foods' };
const p9: Seat = { org: 'globex', orgName: 'Globex', partner: 'p9', name: 'Rao' };
const at = 'GET /api/partner';
const open = (where = '') => render(<MemoryRouter initialEntries={[`/partner/acme/rao${where}`]}><Switcher here="/partner/acme/rao" /></MemoryRouter>);

describe('the switch', () => {
  it('leads to every partner on the same tab, and to the organizations of a member', async () => {
    const api = mockApi({ [at]: { email: 'g@rao.test', partners: [rao, p9], member: [{ slug: 'zed', name: 'Zed' }] } });
    const first = open('?selectedtab=money');
    await userEvent.click(await screen.findByRole('button', { name: 'Switch' }));
    expect(screen.getByRole('menuitem', { name: 'Acme · Rao Foods' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('menuitem', { name: 'Zed' })).toHaveAttribute('href', '/o/zed/dashboard');
    const other = screen.getByRole('menuitem', { name: 'Globex · Rao' });
    expect(other).toHaveAttribute('href', '/partner/globex/p9?selectedtab=money');
    await userEvent.click(other);
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    first.unmount();
    api.set(at, { email: 'g@rao.test', partners: [rao, p9], member: [] });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch' }));
    expect(screen.getByRole('menuitem', { name: 'Globex · Rao' })).toHaveAttribute('href', '/partner/globex/p9');
    expect(screen.queryByText('You are a member of')).toBeNull();
  });

  it('is not there with one place only', async () => {
    const api = mockApi({ [at]: { email: 'g@rao.test', partners: [rao], member: [] } });
    open();
    await waitFor(() => expect(api.to(at)).toHaveLength(1));
    expect(screen.queryByRole('button', { name: 'Switch' })).toBeNull();
  });

  it('shows members the way to their partner pages', async () => {
    const api = mockApi({ [at]: { email: 'g@rao.test', partners: [], member: [] } });
    const first = renderPage(<ToPartners />);
    await waitFor(() => expect(api.to(at)).toHaveLength(1));
    expect(screen.queryByRole('link')).toBeNull();
    first.unmount();
    api.set(at, { email: 'g@rao.test', partners: [rao], member: [] });
    renderPage(<ToPartners />);
    expect(await screen.findByRole('link', { name: 'Your partner pages' })).toHaveAttribute('href', '/partner');
  });
});
