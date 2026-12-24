import { ColorModeProvider } from '@dashapp/platform-ui';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { SduiScreen, type Fetcher } from './render.tsx';
import type { Json } from './schema.ts';
import { screenOf, show } from './test/show.tsx';

describe('SduiScreen', () => {
  it('renders layout, display nodes and tabs that switch panels', async () => {
    const root = {
      type: 'column', children: [
        { type: 'text', text: 'Welcome back, Asha', style: 'title' },
        { type: 'grid', min: 200, children: [{ type: 'kpi', label: 'Outstanding', value: '₹59,000', hint: '1 unpaid invoice', tone: 'warning' }] },
        { type: 'banner', text: 'One invoice is overdue.', tone: 'warning' },
        { type: 'keyValue', items: [{ label: 'Status', value: 'In progress' }] },
        { type: 'progress', value: 0.5, label: '50% complete' },
        { type: 'badge', text: 'Paid', tone: 'success' },
        { type: 'funnel', steps: [{ label: 'Leads', value: 10, note: null }, { label: 'Won', value: 2, note: '20%' }] },
        { type: 'timeline', items: [{ title: 'Design', subtitle: 'Done', done: true }] },
        { type: 'mystery' },
        { type: 'tabs', bind: 'tab', tabs: [{ id: 'a', label: 'Alpha' }, { id: 'b', label: 'Beta' }] },
        { type: 'text', text: 'Panel A', visibleWhen: { signal: 'tab', op: 'eq', value: 'a' } },
        { type: 'text', text: 'Panel B', visibleWhen: { signal: 'tab', op: 'eq', value: 'b' } },
      ],
    };
    show('dashboard', { '/api/o/acme/client/screens/dashboard': screenOf(root, { tab: 'a' }) });
    expect(await screen.findByRole('heading', { name: 'Welcome back, Asha' })).toBeInTheDocument();
    expect(screen.getByText('₹59,000')).toBeInTheDocument();
    expect(screen.getByText('One invoice is overdue.')).toBeInTheDocument();
    expect(screen.getByText('In progress')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: '50% complete' })).toBeInTheDocument();
    expect(screen.getByText('Design')).toBeInTheDocument();
    expect(screen.getByText('Panel A')).toBeInTheDocument();
    expect(screen.queryByText('Panel B')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Beta' }));
    expect(screen.getByText('Panel B')).toBeInTheDocument();
    expect(screen.queryByText('Panel A')).not.toBeInTheDocument();
  });

  it('submits a form, shows field errors, then navigates to the route the server answers', async () => {
    let calls = 0;
    const root = {
      type: 'card', children: [
        { type: 'textField', bind: 'f.name', label: 'Name', errors: 'f.errors', field: 'name' },
        { type: 'button', label: 'Create', variant: 'primary', busy: 'f.busy', enabledWhen: { signal: 'f.name', op: 'notEmpty' }, onClick: [
          { type: 'request', method: 'POST', url: '/api/o/acme/client/projects', body: { name: '$signal:f.name' }, busy: 'f.busy', errors: 'f.errors', onSuccess: [{ type: 'navigate', route: '$event.route' }] },
        ] },
      ],
    };
    const { navigate, fetcher } = show('project/new', {
      '/api/o/acme/client/screens/project/new': screenOf(root, { 'f.name': '', 'f.busy': false, 'f.errors': {} }),
      'POST /api/o/acme/client/projects': () => (++calls === 1 ? { ok: false, status: 422, data: { error: 'Check', fields: { name: 'Pick another name.' } } } : { data: { id: 'p9', route: 'project/p9' } }),
    });
    const button = await screen.findByRole('button', { name: 'Create' });
    expect(button).toBeDisabled();
    await userEvent.type(screen.getByLabelText('Name'), 'Site');
    expect(button).toBeEnabled();
    await userEvent.click(button);
    expect(await screen.findByText('Pick another name.')).toBeInTheDocument();
    await userEvent.click(button);
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('project/p9'));
    expect(fetcher).toHaveBeenCalledWith('POST', '/api/o/acme/client/projects', { name: 'Site' });
  });

  it('lists a source with its filter, opens an item and loads more', async () => {
    const page = (p: number, status: string) => ({
      items: [{ id: `${status}${p}`, title: `Item ${status || 'all'} ${p}`, image: p === 1 ? '/api/files/mug' : 'ftp://x/mug', subtitle: 'Sub', badge: { text: 'Open', tone: 'info' }, trailing: '₹1', onClick: [{ type: 'navigate', route: `x/${p}` }] }],
      total: 2, page: p, pageSize: 1,
    });
    const root = { type: 'list', id: 'l', source: { url: '/api/o/acme/client/lists/tickets', params: { status: '$signal:st' } }, pageSize: 1, empty: 'None', refreshOn: ['ticket.*'],
      filters: [{ bind: 'st', label: 'Status', options: [{ value: '', label: 'All' }, { value: 'open', label: 'Open' }] }] };
    const navigate = vi.fn();
    const fetcher = vi.fn<Fetcher>(async (_m, url) => {
      if (url.startsWith('/s/')) return { ok: true, status: 200, data: screenOf(root, { st: '' }) };
      const q = new URL(url, 'http://x').searchParams;
      return { ok: true, status: 200, data: page(Number(q.get('page')), q.get('status') ?? '') };
    });
    render(<ColorModeProvider initial="light"><SduiScreen screensUrl="/s" route="support" fetcher={fetcher} navigate={navigate} /></ColorModeProvider>);
    expect(await screen.findByText('Item all 1')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /Load more/ }));
    expect(await screen.findByText('Item all 2')).toBeInTheDocument();
    const pictures = document.querySelectorAll('li img');
    expect(pictures).toHaveLength(1);
    expect(pictures[0]).toHaveAttribute('src', '/api/files/mug');
    fireEvent.error(pictures[0]!);
    expect(document.querySelector('li img')).toBeNull();
    await userEvent.click(screen.getByText('Item all 2'));
    expect(navigate).toHaveBeenCalledWith('x/2');
    const filters = screen.getAllByRole('combobox');
    await userEvent.click(filters[filters.length - 1]!);
    await userEvent.click(await screen.findByRole('option', { name: 'Open' }));
    expect(await screen.findByText('Item open 1')).toBeInTheDocument();
  });

  it('shows a chat and sends a message', async () => {
    const messages: unknown[] = [{ id: 'm1', body: 'Hello from the team', authorName: 'Team', role: 'team', mine: false, at: '2026-12-01T10:00:00Z' }];
    const root = { type: 'chat', source: { url: '/api/t/messages' }, send: { url: '/api/t/messages', bind: 'msg', busy: 'msg.busy' }, refreshOn: ['ticket.message'], placeholder: 'Write a message' };
    const { fetcher } = show('ticket/t', {
      '/api/o/acme/client/screens/ticket/t': screenOf(root, { msg: '', 'msg.busy': false }),
      'GET /api/t/messages': () => ({ data: { messages, canSend: true } }),
      'POST /api/t/messages': (_m: string, body: Json | undefined) => {
        messages.push({ id: 'm2', body: (body as { body: string }).body, authorName: 'Asha', role: 'client', mine: true, at: '2026-12-01T10:01:00Z' });
        return { data: { ok: true } };
      },
    });
    expect(await screen.findByText('Hello from the team')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: 'Message' }), 'Thanks!');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Thanks!')).toBeInTheDocument();
    expect(fetcher).toHaveBeenCalledWith('POST', '/api/t/messages', { body: 'Thanks!' });
    expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('');
  });

  it('asks before a confirm action and shows load errors with a retry', async () => {
    const root = { type: 'button', label: 'Cancel invoice', variant: 'danger', onClick: [{ type: 'confirm', title: 'Cancel this invoice?', confirmLabel: 'Yes, cancel', then: [{ type: 'request', method: 'POST', url: '/api/cancel', onSuccess: [{ type: 'toast', text: 'Cancelled', tone: 'success' }] }] }] };
    const { fetcher } = show('invoice/i', { '/api/o/acme/client/screens/invoice/i': screenOf(root), 'POST /api/cancel': { ok: true } });
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel invoice' }));
    expect(await screen.findByText('Cancel this invoice?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Yes, cancel' }));
    expect(await screen.findByText('Cancelled')).toBeInTheDocument();
    expect(fetcher).toHaveBeenCalledWith('POST', '/api/cancel', undefined);

    show('nowhere', {});
    expect(await screen.findByText(/No GET/)).toBeInTheDocument();
  });
});
