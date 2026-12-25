import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { PreferenceSummary } from './api.ts';
import { API, definition, member, owner } from './fixtures.ts';
import { Preferences } from './Preferences.tsx';

const empty: PreferenceSummary = { days: 30, optOuts: 0, cameBack: 0, peopleOptedOut: 0, fullyOptedOut: 0, byCategory: [], bySource: [], log: [] };
const some: PreferenceSummary = {
  ...empty, optOuts: 2, cameBack: 1, peopleOptedOut: 2,
  byCategory: [{ category: 'marketing', label: 'Marketing', optOuts: 2, optIns: 1 }],
  bySource: [{ source: 'link', optOuts: 2, optIns: 1 }],
  log: [{ at: '2026-12-10T10:00:00Z', email: 'asha@example.com', name: 'Asha', category: 'marketing', action: 'opt-out', via: 'link', by: 'asha@example.com', reason: null }],
};

describe('Preferences', () => {
  it('says when nobody changed anything', async () => {
    mockApi({ [`GET ${API}/preferences/summary`]: empty });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: member });
    expect(await screen.findByText('Nobody has changed their mail preferences yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change a preference' })).not.toBeInTheDocument();
  });

  it('shows the error', async () => {
    mockApi({ [`GET ${API}/preferences/summary`]: { status: 500, body: { error: 'Could not load preferences' } } });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: member });
    expect(await screen.findByText('Could not load preferences')).toBeInTheDocument();
  });

  it('shows the figures and the log, and reloads for another range', async () => {
    const api = mockApi({ [`GET ${API}/preferences/summary`]: some });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: member });
    expect(await screen.findByText('Asha (asha@example.com)')).toBeInTheDocument();
    expect(screen.getAllByText('Unsubscribe link').length).toBeGreaterThan(0);
    await userEvent.click(screen.getByLabelText('Range'));
    await userEvent.click(screen.getByRole('option', { name: 'Last 90 days' }));
    await screen.findByText('Asha (asha@example.com)');
    expect(api.to(`GET ${API}/preferences/summary`).at(-1)?.query.get('days')).toBe('90');
  });

  it('checks and saves a change made by the team', async () => {
    const api = mockApi({ [`GET ${API}/preferences/summary`]: empty, [`POST ${API}/preferences/set`]: { changed: 1 } });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Change a preference' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Email'), 'not-an-email');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText(/^Enter a valid email address/)).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Email'));
    await userEvent.type(within(dialog).getByLabelText('Email'), 'asha@example.com');
    await userEvent.type(within(dialog).getByLabelText('Why'), 'Asked on the phone');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('1 contact changed')).toBeInTheDocument();
    expect(api.to(`POST ${API}/preferences/set`)[0]?.body).toEqual({ email: 'asha@example.com', category: 'marketing', enabled: false, reason: 'Asked on the phone' });
  });
});

describe('Preferences, more', () => {
  it('names unknown sources and categories, team changes and reasons', async () => {
    const odd: PreferenceSummary = {
      ...empty,
      bySource: [{ source: 'import', optOuts: 1, optIns: 0 }],
      log: [{ at: '2026-12-11T10:00:00Z', email: 'ravi@example.com', name: '', category: 'kind:billing', label: 'Billing news', action: 'opt-in', via: 'team', by: 'sam@acme.com', reason: 'Asked by phone' },
        { at: '2026-12-12T10:00:00Z', email: 'cy@example.com', name: 'Cy', category: 'support', action: 'opt-out', via: 'api', by: 'crm-sync', reason: null }],
    };
    mockApi({ [`GET ${API}/preferences/summary`]: odd });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: member });
    expect(await screen.findByText('ravi@example.com')).toBeInTheDocument();
    expect(screen.getByText('import')).toBeInTheDocument();
    expect(screen.getByText('Billing news')).toBeInTheDocument();
    expect(screen.getByText('Opt-in')).toBeInTheDocument();
    expect(screen.getByText('By the team')).toBeInTheDocument();
    expect(screen.getByText('sam@acme.com')).toBeInTheDocument();
    expect(screen.getByText('Asked by phone')).toBeInTheDocument();
    expect(screen.getByText('api')).toBeInTheDocument();
    expect(screen.getByText('crm-sync')).toBeInTheDocument();
  });

  it('renders nothing for an empty answer', async () => {
    const api = mockApi({ [`GET ${API}/preferences/summary`]: null });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: owner });
    await waitFor(() => expect(api.calls).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('progressbar')).toBeNull());
    expect(screen.queryByRole('button', { name: 'Change a preference' })).toBeNull();
  });

  it('opts a contact back in for another kind, without a reason, and closes the note', async () => {
    const api = mockApi({ [`GET ${API}/preferences/summary`]: empty, [`POST ${API}/preferences/set`]: { changed: 3 } });
    renderPage(<Preferences title="Mail preferences" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Change a preference' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Change a preference' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Email'), 'asha@example.com');
    await userEvent.click(within(dialog).getByLabelText('Kind of mail'));
    await userEvent.click(await screen.findByRole('option', { name: 'Service updates' }));
    await userEvent.click(within(dialog).getByLabelText('Opt back in'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('3 contacts changed')).toBeInTheDocument();
    expect(api.to(`POST ${API}/preferences/set`)[0]?.body).toEqual({ email: 'asha@example.com', category: 'service', enabled: true });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('3 contacts changed')).toBeNull();
  });
});
