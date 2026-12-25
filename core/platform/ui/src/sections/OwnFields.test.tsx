import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition } from '../test/fixtures.ts';
import { mockApi, renderPage } from '../testing.tsx';
import type { OwnFields } from '../types.ts';
import { ListsSection } from './ListsSection.tsx';

const OWN = '/api/o/acme/own-fields';
const deals: OwnFields = {
  module: 'deals', name: 'Deals', version: 2, updatedAt: null, updatedBy: null,
  fields: [
    { key: 'ownContract', label: 'Contract', type: 'text', list: true, used: 2 },
    { key: 'ownSize', label: 'Size', type: 'select', radio: true, options: [{ value: 'small', label: 'Small' }, { value: 'large', label: 'Large' }], used: 1 },
    { key: 'ownOld', label: 'Old', type: 'date', hidden: true, used: 0 },
  ],
};
const contacts: OwnFields = { module: 'contacts', name: 'Contacts', version: 0, updatedAt: null, updatedBy: null, fields: [] };
const allowed = { ...definition, modules: definition.modules.map((module) => ({ ...module, ownFields: true })) };
const page = (routes: Record<string, unknown>, reload = vi.fn()) => {
  const api = mockApi({ 'GET /api/o/acme/lists': { items: [] }, ...routes });
  renderPage(<ListsSection title="Lists" />, { reload, definition: allowed });
  return { api, reload };
};
const edit = async (name: string) => {
  await userEvent.click(await screen.findByRole('button', { name: `Edit the fields of ${name}` }));
  return within(await screen.findByRole('dialog', { name: `Your fields for ${name.toLowerCase()}` }));
};

describe('an organization\'s own fields', () => {
  it('shows them for each list, and only in a portal that takes them', async () => {
    page({ [`GET ${OWN}`]: { items: [deals, contacts] } });
    expect(await screen.findByText('Contract')).toBeInTheDocument();
    expect(screen.getByText('Old (hidden)')).toBeInTheDocument();
    expect(screen.getByText('None yet.')).toBeInTheDocument();
  });

  it('offers to try again when they cannot be read', async () => {
    const { api } = page({ [`GET ${OWN}`]: { status: 500, body: { error: 'Down.' } } });
    expect(await screen.findByText('Down.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(api.to(`GET ${OWN}`)).toHaveLength(2));
  });

  it('adds a field with choices, changes the others and reads the session again', async () => {
    const { api, reload } = page({ [`GET ${OWN}`]: { items: [deals] }, [`PUT ${OWN}/deals`]: deals });
    const dialog = await edit('Deals');
    expect(dialog.getByText('Used by 2 records')).toBeInTheDocument();
    expect(dialog.queryByRole('button', { name: 'Remove Contract' })).not.toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Remove Old' }));

    // The kind of a saved field stays; buttons may become a list.
    const contract = within(dialog.getByRole('group', { name: 'Contract' }));
    expect(contract.getByRole('combobox', { name: 'Kind' })).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(contract.getByRole('switch', { name: 'In the table' }));
    await userEvent.click(contract.getByRole('switch', { name: 'Shown' }));
    const size = within(dialog.getByRole('group', { name: 'Size' }));
    await userEvent.click(size.getByRole('combobox', { name: 'Kind' }));
    expect(screen.getAllByRole('option')).toHaveLength(2);
    await userEvent.click(screen.getByRole('option', { name: 'One choice from a list' }));
    expect(size.getByRole('button', { name: 'Remove choice 1' })).toBeDisabled();

    await userEvent.click(dialog.getByRole('button', { name: 'Add a field' }));
    const added = within(dialog.getByRole('group', { name: 'Field 3' }));
    await userEvent.click(added.getByRole('combobox', { name: 'Kind' }));
    await userEvent.click(screen.getByRole('option', { name: 'Several choices' }));
    await userEvent.type(added.getByRole('textbox', { name: 'Choice 1' }), 'Hindi');
    await userEvent.click(added.getByRole('button', { name: 'Add a choice' }));
    await userEvent.type(added.getByRole('textbox', { name: 'Choice 3' }), 'Tamil');
    await userEvent.click(added.getByRole('button', { name: 'Remove choice 2' }));
    await userEvent.type(added.getByRole('textbox', { name: 'Help text (optional)' }), 'As they said');
    await userEvent.type(added.getByRole('textbox', { name: /^Name/ }), 'Speaks');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));

    expect(await screen.findByText('Fields of Deals saved')).toBeInTheDocument();
    expect(reload).toHaveBeenCalledTimes(1);
    expect(api.to(`PUT ${OWN}/deals`)[0]!.body).toEqual({
      version: 2,
      fields: [
        { key: 'ownContract', label: 'Contract', type: 'text', list: false, hidden: true },
        { key: 'ownSize', label: 'Size', type: 'select', radio: false, options: deals.fields[1]!.options },
        { key: '', label: 'Speaks', type: 'multiselect', radio: false, help: 'As they said', options: [{ label: 'Hindi' }, { label: 'Tamil' }] },
      ],
    });
  });

  it('takes several files in a file field, and shows what is wrong beside it', async () => {
    const fields = { 'fields.0.label': 'Another field already has this name.' };
    const { api } = page({ [`GET ${OWN}`]: { items: [contacts] }, [`PUT ${OWN}/contacts`]: { status: 422, body: { error: 'Check the highlighted fields.', fields } } });
    const dialog = await edit('Contacts');
    await userEvent.click(dialog.getByRole('button', { name: 'Add a field' }));
    await userEvent.type(dialog.getByRole('textbox', { name: /^Name/ }), 'Papers');
    await userEvent.click(dialog.getByRole('combobox', { name: 'Kind' }));
    await userEvent.click(screen.getByRole('option', { name: 'File' }));
    await userEvent.click(dialog.getByRole('switch', { name: 'Several files' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Another field already has this name.')).toBeInTheDocument();
    expect(api.to(`PUT ${OWN}/contacts`)[0]!.body).toEqual({ version: 0, fields: [{ key: '', label: 'Papers', type: 'file', radio: false, multiple: true }] });
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says beside the choices what is wrong with them', async () => {
    const fields = { 'fields.1.options': 'Two choices have the same name.' };
    page({ [`GET ${OWN}`]: { items: [deals] }, [`PUT ${OWN}/deals`]: { status: 422, body: { error: 'Check the highlighted fields.', fields } } });
    const dialog = await edit('Deals');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    const choices = within(dialog.getByRole('group', { name: 'Size' })).getByRole('group', { name: 'Choices' });
    expect(await within(choices).findByRole('alert')).toHaveTextContent('Two choices have the same name.');
  });

  it('stands a field that lost its choices, or is of a kind it does not know', async () => {
    const odd = { ...contacts, fields: [{ key: 'ownA', label: 'Bare', type: 'select' as const, used: 0 }, { key: 'ownB', label: 'Stars', type: 'tags' as const, used: 0 }] };
    page({ [`GET ${OWN}`]: { items: [odd] } });
    const dialog = await edit('Contacts');
    const bare = within(dialog.getByRole('group', { name: 'Bare' }));
    expect(bare.queryByRole('textbox', { name: 'Choice 1' })).not.toBeInTheDocument();
    expect(within(dialog.getByRole('group', { name: 'Stars' })).getByRole('combobox', { name: 'Kind' })).not.toHaveTextContent('Text');
    await userEvent.click(bare.getByRole('button', { name: 'Add a choice' }));
    expect(bare.getByRole('textbox', { name: 'Choice 1' })).toHaveValue('');
  });

  it('shows the newer fields when somebody else saved meanwhile', async () => {
    const current = { ...deals, version: 5, fields: [{ ...deals.fields[0]!, label: 'Agreement' }] };
    page({ [`GET ${OWN}`]: { items: [deals] }, [`PUT ${OWN}/deals`]: { status: 409, body: { error: 'Someone else changed this.', current } } });
    const dialog = await edit('Deals');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByRole('group', { name: 'Agreement' })).toBeInTheDocument();
    expect(dialog.queryByRole('group', { name: 'Size' })).not.toBeInTheDocument();
  });
});
