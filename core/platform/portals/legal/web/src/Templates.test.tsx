import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useLocation } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { definition, LEGAL, lease, M, member, nda, owner, page } from './fixtures.ts';
import { Templates, variablesOf } from './Templates.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), RichTextEditor: (await import('./testkit.tsx')).PlainEditor }));

const offer = record(
  { title: 'Offer letter', makes: 'document', documentType: 'Offer Letter', category: 'employment', contractType: 'other', description: 'For every new joiner', content: '<p>Dear {{Name}}, welcome to {{organization}} on {{today}}.</p>', active: true, used: 2 },
  { id: 't1', version: 4 },
);
const rent = record({ title: 'Rent', makes: 'contract', content: 'Nothing to fill in.', active: true }, { id: 't2', version: 1 });
const Where = () => {
  const { pathname, search } = useLocation();
  return <output>{pathname + search}</output>;
};
const open = (path = '/o/acme/templates', session = member) => renderPage(<><Templates title="Templates" /><Where /></>, { definition, session, path });
const last = () => screen.getAllByRole('dialog').at(-1)!;

describe('Templates', () => {
  it('finds each variable once, without the ones that fill themselves', () => {
    expect(variablesOf('<p>{{ Name }} and {{name}}, {{Date<strong> of birth</strong>}}, {{Today}}, {{organization}}</p>')).toEqual(['Name', 'Date of birth']);
    expect(variablesOf('')).toEqual([]);
  });

  it('writes a template for a document, then for a contract', async () => {
    const api = mockApi({ [`GET ${M}/templates`]: page([]), [`POST ${LEGAL}/templates`]: offer });
    open();
    expect(await screen.findByText('No templates yet. Write the wording once and fill in the names each time.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New template' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New template' }));
    fireEvent.change(within(last()).getByLabelText('Name'), { target: { value: 'Offer letter' } });
    fireEvent.change(within(last()).getByLabelText('Document type'), { target: { value: 'Offer Letter' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Document category/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Employment and HR' }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Makes a/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Contract' }));
    expect(within(last()).queryByLabelText('Document type')).not.toBeInTheDocument();
    await userEvent.click(within(last()).getByRole('combobox', { name: /Contract type/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Lease' }));
    fireEvent.change(within(last()).getByLabelText('Wording'), { target: { value: '<p>Dear {{Name}}</p>' } });
    await userEvent.click(within(last()).getByLabelText('In use'));
    await userEvent.click(within(last()).getByRole('button', { name: 'Create template' }));
    expect(await screen.findByRole('heading', { name: 'Offer letter' })).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/templates`)[0]?.body).toEqual({
      title: 'Offer letter', makes: 'contract', documentType: 'Offer Letter', category: 'employment', contractType: 'lease', description: '', content: '<p>Dear {{Name}}</p>', active: false,
    });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('makes a document with a value for each variable and opens it', async () => {
    const api = mockApi({
      [`GET ${M}/templates`]: page([offer]),
      [`POST ${LEGAL}/templates/t1/use`]: { makes: 'document', record: nda },
    });
    open();
    await userEvent.click(await screen.findByText('Offer letter'));
    expect(screen.getByText('For every new joiner')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Use it' }));
    expect(within(last()).queryByLabelText('Counterparty')).not.toBeInTheDocument();
    await userEvent.click(within(last()).getByRole('button', { name: 'Create' }));
    expect(await within(last()).findByText('Fill in Name')).toBeInTheDocument();
    fireEvent.change(within(last()).getByLabelText('Name'), { target: { value: 'Asha' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('/o/acme/documents?open=d1')).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/templates/t1/use`)[0]?.body).toEqual({ title: 'Offer letter', counterparty: '', values: { Name: 'Asha' } });
  });

  it('makes a contract from the template in the address', async () => {
    const api = mockApi({ [`GET ${M}/templates`]: page([rent]), [`GET ${M}/templates/t2`]: rent, [`POST ${LEGAL}/templates/t2/use`]: { makes: 'contract', record: lease } });
    open('/o/acme/templates?open=t2');
    await userEvent.click(await screen.findByRole('button', { name: 'Use it' }));
    expect(within(last()).getByText('This template asks for nothing else.')).toBeInTheDocument();
    fireEvent.change(within(last()).getByLabelText('Counterparty'), { target: { value: 'Landlord LLP' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('/o/acme/contracts?open=c1')).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/templates/t2/use`)[0]?.body).toEqual({ title: 'Rent', counterparty: 'Landlord LLP', values: {} });
  });

  it('edits a template, and an owner deletes it after a warning', async () => {
    const off = record({ ...offer.values, active: false }, { id: 't1', version: 5 });
    const api = mockApi({ [`GET ${M}/templates`]: page([offer]), [`PUT ${LEGAL}/templates/t1`]: off, [`DELETE ${LEGAL}/delete/templates/t1`]: { status: 204 } });
    open('/o/acme/templates', owner);
    await userEvent.click(await screen.findByText('Offer letter'));
    for (const [button, dialog] of [['Edit', 'Edit template'], ['Use it', 'New document from “Offer letter”'], ['Delete', 'Delete template?']] as const) {
      await userEvent.click(screen.getByRole('button', { name: button }));
      expect(within(last()).getByText(dialog)).toBeInTheDocument();
      await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    }
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('This template is not in use.')).toBeInTheDocument();
    expect(api.to(`PUT ${LEGAL}/templates/t1`)[0]?.body).toMatchObject({ title: 'Offer letter', version: 4 });
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    expect(screen.getByRole('button', { name: 'Use it' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${LEGAL}/delete/templates/t1`)[0]?.query.get('version')).toBe('5');
  });

  it('says when the template in the address is gone', async () => {
    mockApi({ [`GET ${M}/templates`]: page([]), [`GET ${M}/templates/t9`]: { status: 404, body: { error: 'This template was deleted' } } });
    open('/o/acme/templates?open=t9');
    expect(await screen.findByText('This template was deleted')).toBeInTheDocument();
  });
});
