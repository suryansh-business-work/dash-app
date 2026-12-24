import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { AiPage, AiPortal } from './AiConnection.tsx';
import { custom } from './custom.tsx';

const portal = (id: string, more: Partial<AiPortal> = {}): AiPortal => ({ id, name: id.toUpperCase(), summary: '', url: `https://${id}.test/mcp`, closed: null, why: null, toolsOff: 0, ...more });
const page = (portals: AiPortal[], more: Partial<AiPage> = {}): AiPage => ({ portals, readOnly: false, perHour: 600, everyone: true, guide: 'https://mcp.test/guide', desk: 'https://mcp.test/o/acme', ...more });
const at = 'GET /api/o/acme/client/ai';
const open = () => renderPage(<custom.ai title="AI connection" />, { session: sessionAs('client', 'member'), path: '/o/acme/ai' });

describe('the AI connection page', () => {
  it('gives the address of each open portal and says why another is closed', async () => {
    mockApi({ [at]: page([portal('client', { toolsOff: 1 }), portal('crm'), portal('finance', { closed: 'access', why: 'You have no access.' }), portal('hr', { closed: 'role', why: 'Owners only.' }), portal('tech', { closed: 'portal', why: 'Off here.' })], { readOnly: true }) });
    open();
    const can = within(await screen.findByRole('list', { name: 'Portals you can connect' }));
    expect(can.getByText('https://client.test/mcp')).toBeInTheDocument();
    expect(can.getByText('1 tool is switched off here.')).toBeInTheDocument();
    const not = within(screen.getByRole('list', { name: 'Closed for you' }));
    for (const text of ['No access', 'You have no access.', 'Owners and admins only', 'Off in this portal', 'Off here.']) expect(not.getByText(text)).toBeInTheDocument();
    expect(screen.queryByText('https://hr.test/mcp')).toBeNull();
    expect(screen.getByText(/They cannot change anything/)).toBeInTheDocument();
    expect(screen.getByText(/up to 600 times an hour/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Steps for every AI app' })).toHaveAttribute('href', 'https://mcp.test/guide');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Copy the address of CRM' }));
    expect(await screen.findByText('The address is copied.')).toBeInTheDocument();
    expect(await navigator.clipboard.readText()).toBe('https://crm.test/mcp');
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('no'));
    await user.click(screen.getByRole('button', { name: 'Copy the address of CRM' }));
    expect(await screen.findByText(/Could not copy/)).toBeInTheDocument();
  });

  it('says once when AI apps are off, when nothing is open, and when it could not load', async () => {
    const api = mockApi({ [at]: page([portal('client', { closed: 'off', why: 'Acme does not allow AI apps.' }), portal('crm', { closed: 'off', why: 'Acme does not allow AI apps.' })]) });
    const first = open();
    expect(await screen.findByText('Acme does not allow AI apps.')).toBeInTheDocument();
    expect(screen.queryByRole('list')).toBeNull();
    first.unmount();
    api.set(at, page([portal('client', { closed: 'role', why: 'Owners only.' })]));
    const second = open();
    expect(await screen.findByText(/None is open for you/)).toBeInTheDocument();
    expect(screen.queryByText('How to connect')).toBeNull();
    second.unmount();
    api.set(at, page([portal('client')]));
    const third = open();
    expect(await screen.findByText('How to connect')).toBeInTheDocument();
    expect(screen.queryByText('Closed for you')).toBeNull();
    third.unmount();
    api.set(at, { status: 500, body: { error: 'Broken' } });
    open();
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });
});
