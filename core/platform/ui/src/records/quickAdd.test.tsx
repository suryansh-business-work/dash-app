import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState, type ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { PortalContext } from '../context.ts';
import { Form } from '../forms/Form.tsx';
import { FormSelect } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { y } from '../yup.ts';
import { Picker, useOptions } from '../kit/desk.tsx';
import { recordsChanged } from '../engine/happened.ts';
import { definition, jsonResponse, record, session } from '../test/fixtures.ts';
import type { Field, Module, PortalDefinition, Session } from '../types.ts';
import { RecordDialog } from './RecordDialog.tsx';
import { RefPicker } from './RefPicker.tsx';

const link: Field = { key: 'crmRecord', label: 'CRM record', type: 'url', fromCrm: true };
const buyers: Module = {
  id: 'buyers', name: 'Buyers', singular: 'Buyer', description: 'Buyers.', titleField: 'name', defaultSort: { field: 'name', dir: 'asc' },
  fields: [
    { key: 'name', label: 'Name', type: 'text', required: true },
    { key: 'phone', label: 'Phone', type: 'phone' },
    { key: 'email', label: 'Email', type: 'email' },
    { key: 'city', label: 'City', type: 'text' },
    link,
  ],
};
const sales: PortalDefinition = { ...definition, modules: [...definition.modules, buyers] };
const crm = { id: 'crm', name: 'CRM', group: 'Sales', summary: 'CRM', url: 'https://crm.example.com/' };
const withCrm: Session = { ...session, apps: [crm] };
const org = session.orgs[0]!;
const buyer: Field = { key: 'buyer', label: 'Buyer', type: 'ref', module: 'buyers' };

const page = <T,>(items: T[]) => ({ items, total: items.length, page: 1, pageSize: 10 });
const hit = (id: string, title: string, facts: string[], module = 'contacts') => ({ module, moduleName: 'Contacts', singular: 'Contact', id, title, facts, matches: [], score: 1, updatedAt: '', section: null, via: null });
const answer = (records: unknown[]) => ({ portal: { id: 'crm', name: 'CRM' }, query: '', pages: [], records, modules: [], truncated: false });

/** A CRM that knows `people`, and a buyers list that stores what it is sent. */
function server(people: unknown[] | number = [], sent: unknown[] = []) {
  const urls: string[] = [];
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    urls.push(url);
    if (url.startsWith('https://crm.example.com')) return typeof people === 'number' ? jsonResponse({ error: 'no' }, people) : jsonResponse(answer(people));
    if (init?.method === 'POST') {
      const { values } = JSON.parse(String(init.body)) as { values: Record<string, unknown> };
      sent.push(values);
      return jsonResponse(record(values, { id: 'b9' }));
    }
    return jsonResponse(page([]));
  }));
  return urls;
}

function Chooser({ session: signedIn = withCrm, definition: portal = sales, field = buyer }: Readonly<{ session?: Session; definition?: PortalDefinition; field?: Field }>) {
  const [value, setValue] = useState('');
  return (
    <PortalContext.Provider value={{ definition: portal, session: signedIn, org }}>
      <RefPicker field={field} value={value} onChange={setValue} label="Buyer" help="" />
      <output>{value}</output>
    </PortalContext.Provider>
  );
}

const open = () => userEvent.click(screen.getByRole('combobox', { name: 'Buyer' }));
const addNew = async () => userEvent.click(await screen.findByRole('option', { name: /\+ Add new buyer/ }));

describe('quick add from an empty list', () => {
  it('offers Add under an empty list, saves the short form and picks the new record', async () => {
    const sent: unknown[] = [];
    server([], sent);
    render(<Chooser />);
    await open();
    expect(await screen.findByText('No buyers yet')).toBeInTheDocument();
    await addNew();
    const dialog = screen.getByRole('dialog', { name: 'New buyer' });
    expect(within(dialog).queryByRole('textbox', { name: /City/ })).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('textbox', { name: /CRM record/ })).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByRole('textbox', { name: /Name/ }), 'Ravi');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await screen.findByDisplayValue('Ravi')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('b9');
    expect(sent).toEqual([expect.objectContaining({ name: 'Ravi', phone: null, crmRecord: null })]);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('starts the form with what was typed, and closes without saving', async () => {
    server();
    render(<Chooser />);
    await userEvent.type(screen.getByRole('combobox', { name: 'Buyer' }), 'Meena');
    expect(await screen.findByText('No buyers match “Meena”')).toBeInTheDocument();
    await addNew();
    expect(screen.getByRole('textbox', { name: /Name/ })).toHaveValue('Meena');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByRole('status')).toBeEmptyDOMElement();
  });

  it('keeps the instant Add of a typed name for fields that have it', async () => {
    server();
    render(<Chooser field={{ ...buyer, addNew: true }} />);
    await userEvent.type(screen.getByRole('combobox', { name: 'Buyer' }), 'Meena');
    expect(await screen.findByRole('option', { name: 'Add “Meena”' })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /\+ Add new/ })).not.toBeInTheDocument();
  });

  it('offers nothing for a module only its portal writes', async () => {
    server();
    render(<Chooser definition={{ ...definition, modules: [...definition.modules, { ...buyers, writes: 'extension' }] }} />);
    await open();
    expect(await screen.findByText('No buyers yet')).toBeInTheDocument();
    expect(screen.queryByRole('option')).not.toBeInTheDocument();
  });
});

describe('picking a buyer from the CRM', () => {
  const start = async () => {
    await open();
    await addNew();
    return screen.getByRole('combobox', { name: 'Pick from CRM' });
  };

  it('fills name, email and phone and keeps the link to the CRM record', async () => {
    const sent: unknown[] = [];
    const urls = server([hit('c1', 'Asha Verma', ['Company: Acme', 'Email: asha@x.in', 'Phone: +91 98765 43210']), hit('l1', 'Ravi', ['Email: ravi@x.in'], 'leads')], sent);
    render(<Chooser />);
    const search = await start();
    await userEvent.click(search);
    expect(screen.getByText('Type a name, email or phone')).toBeInTheDocument();
    await userEvent.type(search, 'as');
    expect(await screen.findByRole('option', { name: /Ravi · ravi@x.in · Contact/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: /Asha Verma · \+91 98765 43210/ }));
    expect(screen.getByRole('textbox', { name: /Name/ })).toHaveValue('Asha Verma');
    await userEvent.click(screen.getByRole('button', { name: 'Add' }));
    await screen.findByDisplayValue('Asha Verma');
    expect(sent).toEqual([expect.objectContaining({ email: 'asha@x.in', phone: '+91 98765 43210', crmRecord: 'https://crm.example.com/o/acme?openRecord=contacts%3Ac1' })]);
    expect(urls.find((u) => u.startsWith('https://crm.example.com/api/o/acme/search?'))).toContain('modules=contacts%2Cleads');
  });

  it('says when nobody matches, or the CRM cannot be asked', async () => {
    server([]);
    const first = render(<Chooser />);
    await userEvent.type(await start(), 'zz');
    expect(await screen.findByText('Nobody in the CRM matches.')).toBeInTheDocument();
    first.unmount();
    for (const status of [403, 500]) {
      server(status);
      const next = render(<Chooser />);
      await userEvent.type(await start(), 'zz');
      expect(await screen.findByText('The CRM could not be searched.')).toBeInTheDocument();
      next.unmount();
    }
  });

  it('is not offered without the CRM', async () => {
    server();
    render(<Chooser session={{ ...session, apps: [] }} />);
    await open();
    await addNew();
    expect(screen.queryByRole('combobox', { name: 'Pick from CRM' })).not.toBeInTheDocument();
  });

  it('is offered in the form of a new record, not of a saved one', () => {
    server();
    const dialog = (saved: boolean) => (
      <PortalContext.Provider value={{ definition: sales, session: withCrm, org }}>
        <RecordDialog org="acme" module={buyers} record={saved ? record({ name: 'A' }) : null} apps={[]} onSaved={vi.fn()} onClose={vi.fn()} />
      </PortalContext.Provider>
    );
    const view = render(dialog(false));
    expect(screen.getByRole('combobox', { name: 'Pick from CRM' })).toBeInTheDocument();
    view.unmount();
    render(dialog(true));
    expect(screen.queryByRole('combobox', { name: 'Pick from CRM' })).not.toBeInTheDocument();
  });
});

describe('a list of records on a page of a portal', () => {
  const tables: Module = {
    id: 'tables', name: 'Tables', singular: 'Table', description: 'Tables.', titleField: 'name', defaultSort: { field: 'name', dir: 'asc' },
    fields: [{ key: 'name', label: 'Name', type: 'text', required: true }, { key: 'active', label: 'Active', type: 'boolean' }, { key: 'branch', label: 'Branch', type: 'text' }],
  };
  const dining: PortalDefinition = { ...definition, modules: [...definition.modules, tables] };
  const listed = (sent: unknown[]) => vi.stubGlobal('fetch', vi.fn(async (_: string, init?: RequestInit) => {
    if (init?.method !== 'POST') return jsonResponse(page([]));
    const { values } = JSON.parse(String(init.body)) as { values: Record<string, unknown> };
    sent.push(values);
    return jsonResponse(record(values, { id: 't9' }));
  }));
  const inPortal = (node: ReactNode, portal = dining) => render(<PortalContext.Provider value={{ definition: portal, session, org }}>{node}</PortalContext.Provider>);
  const save = async () => {
    await userEvent.type(screen.getByRole('textbox', { name: /Name/ }), 'T1');
    await userEvent.click(screen.getByRole('button', { name: 'Add' }));
  };

  function OnPage({ filters }: Readonly<{ filters?: Record<string, string> }>) {
    const [value, setValue] = useState('');
    return (
      <>
        <Picker label="Table" value={value} options={useOptions('tables', 'name', filters)} onChange={setValue} />
        <output>{value}</output>
      </>
    );
  }

  function InForm() {
    const form = useSchemaForm(y.object({ table: y.string() }), { defaultValues: { table: '' } });
    const [heard, setHeard] = useState('');
    return (
      <Form form={form} label="Seat">
        <FormSelect name="table" label="Table" options={useOptions('tables')} onChange={setHeard} />
        <output>{`${form.watch('table')} ${heard}`}</output>
      </Form>
    );
  }

  it('adds from an empty picker, with what the list asks of its records, and picks it', async () => {
    const sent: unknown[] = [];
    listed(sent);
    inPortal(<OnPage filters={{ active: 'true', branch: 'b1' }} />);
    await userEvent.click(screen.getByRole('combobox', { name: 'Table' }));
    await userEvent.click(screen.getByRole('option', { name: '+ Add new table' }));
    await save();
    expect(await screen.findByText('t9')).toBeInTheDocument();
    expect(sent).toEqual([{ name: 'T1', active: true, branch: 'b1' }]);
  });

  it('adds from a select of a form and can be left again', async () => {
    listed([]);
    inPortal(<InForm />);
    const offer = async () => {
      await userEvent.click(screen.getByRole('combobox', { name: 'Table' }));
      await userEvent.click(screen.getByRole('option', { name: '+ Add new table' }));
    };
    await offer();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByRole('status')).toHaveTextContent('');
    await offer();
    await save();
    expect(await screen.findByText('t9 t9')).toBeInTheDocument();
  });

  it('offers nothing for a narrowed list, or a module only its portal writes', async () => {
    listed([]);
    const narrowed = inPortal(<OnPage filters={{ status: 'free' }} />);
    await userEvent.click(screen.getByRole('combobox', { name: 'Table' }));
    expect(screen.queryByRole('option')).not.toBeInTheDocument();
    narrowed.unmount();
    inPortal(<OnPage />, { ...definition, modules: [{ ...tables, writes: 'extension' }] });
    await userEvent.click(screen.getByRole('combobox', { name: 'Table' }));
    expect(screen.queryByRole('option')).not.toBeInTheDocument();
  });

  it('reads the choices again when a record of theirs is added', async () => {
    let names = ['Asha'];
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse(page(names.map((name) => record({ name }, { id: name }))))));
    function Names() {
      return <output>{useOptions('buyers').map((o) => o.label).join()}</output>;
    }
    inPortal(<Names />, sales);
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    names = ['Asha', 'Ravi'];
    await act(async () => recordsChanged('buyers'));
    expect(await screen.findByText('Asha,Ravi')).toBeInTheDocument();
  });
});
