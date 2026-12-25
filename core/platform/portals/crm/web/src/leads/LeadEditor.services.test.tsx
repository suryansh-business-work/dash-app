import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, stages, everyGroup } from '../fixtures.ts';
import type { FormMeta, LeadValues } from './api.ts';
import { LeadsPage } from './LeadsPage.tsx';

vi.setConfig({ testTimeout: 30_000 });

const meta = (over: Partial<FormMeta> = {}): FormMeta => ({
  lead: null,
  stages: stages.map((s) => ({ ...s, allowed: true })),
  stagesByType: {},
  groups: everyGroup, fields: [],
  options: {
    leadTypes: [{ value: 'business', label: 'Business' }], priorities: [{ value: 'medium', label: 'Medium' }],
    sources: [], platforms: [], lostReasons: [], collaborationTypes: [], communityTypes: [], meetupFrequencies: [],
  },
  cities: [],
  canManage: true,
  ...over,
});

describe('Lead form, category list and services picker', () => {
  it('picks a category from the managed list and adds a catalogue service, keeping the ones already there', async () => {
    const lead = record({
      name: 'Blue Cafe', leadType: 'business', category: 'Cafe', pipelineStage: 'new', priority: 'medium',
      profile: JSON.stringify({ services: [{ service: 'Workshops', customName: '', description: 'Weekend pottery' }] }),
    }, { id: 'l1', version: 2 });
    const api = mockApi({
      [`GET ${CRM}/leads/l1/form`]: meta({ lead, categories: ['Cafe', 'Bar'] }),
      [`POST ${CRM}/leads/duplicates`]: { items: [] },
      [`GET ${CRM}/leads/service-titles`]: { titles: ['Workshops', 'Live music'] },
      [`PUT ${CRM}/leads/l1/form`]: { lead: { ...lead, version: 3 } },
      [`GET ${CRM}/leads/l1/view`]: { status: 500, body: { error: 'View is down' } },
      [`GET ${CRM}/calls/active`]: { call: null },
      'GET /api/o/acme/staff': { items: [] },
    });
    renderPage(<LeadsPage title="Leads" />, { session: member, definition, path: '/o/acme/leads/l1/edit' });
    expect(await screen.findByDisplayValue('Blue Cafe')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Expand all' }));

    await userEvent.click(screen.getByRole('combobox', { name: /Category/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Bar' }));
    expect(screen.getByRole('combobox', { name: /Category/ })).toHaveValue('Bar');
    await waitFor(() => expect(api.to(`GET ${CRM}/leads/service-titles`).some((c) => c.query.get('category') === 'Bar')).toBe(true));

    const services = screen.getByRole('combobox', { name: 'Services offered' });
    await userEvent.click(services);
    await userEvent.click(await screen.findByRole('option', { name: 'Live music' }));

    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/leads/l1/form`)).toHaveLength(1));
    const sent = (api.to(`PUT ${CRM}/leads/l1/form`)[0]!.body as { values: LeadValues }).values;
    expect(sent.category).toBe('Bar');
    expect(sent.profile.services).toEqual([
      { service: 'Workshops', customName: '', description: 'Weekend pottery' },
      { service: 'Live music', customName: '', description: '' },
    ]);
  });

  it('offers the areas of the city typed, and a cleared category is required again', async () => {
    const api = mockApi({
      [`GET ${CRM}/leads/meta`]: meta({ categories: ['Cafe', 'Bar'], cities: ['Lucknow'], areas: { Lucknow: ['Gomti Nagar', 'Aliganj'] } }),
      [`POST ${CRM}/leads/duplicates`]: { items: [] },
      [`GET ${CRM}/leads/service-titles`]: { titles: [] },
      'GET /api/o/acme/staff': { items: [] },
    });
    renderPage(<LeadsPage title="Leads" />, { session: member, definition, path: '/o/acme/leads/new' });
    expect(await screen.findByRole('heading', { name: 'New lead' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Expand all' }));
    expect(screen.queryByText(/An area from the location list/)).not.toBeInTheDocument();

    fireEvent.change(screen.getByRole('combobox', { name: 'City' }), { target: { value: 'lucknow ' } });
    expect(await screen.findByText(/An area from the location list/)).toBeInTheDocument();
    const area = screen.getByRole('combobox', { name: 'Area' });
    fireEvent.change(area, { target: { value: 'Gom' } });
    fireEvent.click(await screen.findByRole('option', { name: 'Gomti Nagar' }));
    expect(area).toHaveValue('Gomti Nagar');
    // The address looked up starts from both, and the place picked becomes the map link.
    api.set(`POST ${CRM}/places/find`, { items: [{ name: 'Gomti Nagar, Lucknow', lat: 26.85, lng: 81 }], provider: 'HERE' });
    await userEvent.click(screen.getByRole('button', { name: 'Find address' }));
    expect(await screen.findByRole('textbox', { name: 'Address' })).toHaveValue('Gomti Nagar, lucknow');
    await userEvent.click(screen.getByRole('button', { name: 'Find' }));
    await userEvent.click(await screen.findByRole('button', { name: /Gomti Nagar, Lucknow/ }));
    await waitFor(() => expect(screen.getByLabelText('Map link')).toHaveValue('https://www.google.com/maps?q=26.85,81'));

    const category = screen.getByRole('combobox', { name: /Category/ });
    await userEvent.click(category);
    await userEvent.click(await screen.findByRole('option', { name: 'Cafe' }));
    expect(category).toHaveValue('Cafe');
    const root = category.closest('.MuiAutocomplete-root') as HTMLElement;
    await userEvent.click(category);
    fireEvent.click(within(root).getByRole('button', { name: 'Clear' }));
    expect(category).toHaveValue('');
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findAllByText('Category is required')).not.toHaveLength(0);
    expect(api.to(`POST ${CRM}/leads`)).toHaveLength(0);
  });
});
