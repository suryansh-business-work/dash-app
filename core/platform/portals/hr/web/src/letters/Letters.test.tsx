import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { admin, asha, HR, M, member, page } from '../fixtures.ts';
import { Letters, type LetterBook } from './Letters.tsx';

const LATE = { timeout: 10_000 };
const book: LetterBook = {
  version: 2, templates: [{ id: 't1', name: 'Experience', kind: 'letter', title: 'Experience letter', text: 'To whom it may concern' }],
  variables: [{ value: 'name', label: 'Full name' }, { value: 'exitDate', label: 'Last working day' }],
};
const T = `${HR}/letter-templates`;
const open = (tab = '') => renderPage(<Letters title="Letters" />, { ...admin, path: `/o/acme/letters${tab && `?selectedtab=${tab}`}` });
const dialog = () => within(screen.getByRole('dialog'));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));

describe('Letters', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('adds, changes and removes templates', async () => {
    const api = mockApi({ [`GET ${HR}/letters`]: book, [`POST ${T}`]: {}, [`PUT ${T}/t1`]: {}, [`DELETE ${T}/t1`]: { status: 409, body: { error: 'Somebody changed it' } } });
    open('templates');
    await userEvent.click(await screen.findByRole('button', { name: 'New template' }));
    await userEvent.type(dialog().getByRole('textbox', { name: /^Name of the template/ }), 'Offer');
    await userEvent.type(dialog().getByRole('textbox', { name: /^Title/ }), 'Your offer');
    await userEvent.type(dialog().getByRole('textbox', { name: /^Text/ }), 'Dear ');
    await userEvent.click(dialog().getByRole('button', { name: 'Full name' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`POST ${T}`)[0]!.body).toMatchObject({ version: 2, name: 'Offer', title: 'Your offer', text: 'Dear {{name}}' });

    await userEvent.click(await screen.findByRole('button', { name: 'Edit Experience' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`PUT ${T}/t1`)[0]!.body).toEqual({ version: 2, name: 'Experience', kind: 'letter', title: 'Experience letter', text: 'To whom it may concern' });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Experience' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();

    await press('Remove Experience');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    await press('Remove Experience');
    await userEvent.click(dialog().getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('Somebody changed it', undefined, LATE)).toBeInTheDocument();
    await closed();
    api.set(`DELETE ${T}/t1`, {});
    await press('Remove Experience');
    await userEvent.click(dialog().getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('“Experience” is removed.', undefined, LATE)).toBeInTheDocument();
  }, 40_000);

  it('fills a letter in, previews it and makes it', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { files.push(b); return 'blob:x'; }, revokeObjectURL: vi.fn() }));
    const letter = { employee: 'e1', kind: 'letter', title: 'Experience letter', text: 'Asha Rao worked here', share: false, email: false };
    const api = mockApi({
      [`GET ${HR}/letters`]: book, [`GET ${M('employees')}`]: page([asha]), [`POST ${HR}/letters/draft`]: { missing: ['exitDate', 'odd'], letter },
      [`POST ${HR}/letters/preview`]: { status: 422, body: { error: 'A variable is not filled in' } }, [`POST ${HR}/letters`]: { document: 'd1', title: 'Experience letter', shared: true, emailedTo: 'asha@acme.com' },
    });
    open();
    const fill = async () => {
      await userEvent.click(await screen.findByRole('combobox', { name: /^Employee/ }));
      await userEvent.click(await screen.findByRole('option', { name: 'Asha Rao (asha@acme.com)' }));
      await userEvent.click(screen.getByRole('combobox', { name: /^Template/ }));
      await userEvent.click(await screen.findByRole('option', { name: 'Experience' }));
      await press('Fill in the letter');
    };
    await fill();
    expect(await screen.findByText('Not on record, so fill it in yourself: Last working day, odd.')).toBeInTheDocument();
    await press('Preview the PDF');
    expect(await screen.findByText('A variable is not filled in', undefined, LATE)).toBeInTheDocument();
    api.set(`POST ${HR}/letters/preview`, () => new Response('oops', { status: 502 }));
    await press('Preview the PDF');
    expect(await screen.findByText('The file could not be made. Try again.', undefined, LATE)).toBeInTheDocument();
    api.set(`POST ${HR}/letters/preview`, () => new Response('%PDF', { status: 200, headers: { 'content-type': 'application/pdf' } }));
    await press('Preview the PDF');
    await waitFor(() => expect(files).toHaveLength(1));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Also send it by email' }));
    await press('Make the letter');
    expect(await screen.findByText(/It is on its way to asha@acme.com/)).toBeInTheDocument();
    expect(api.to(`POST ${HR}/letters`)[0]!.body).toEqual({ ...letter, share: true, email: true });

    // Another one for the same person, kept to HR.
    api.set(`POST ${HR}/letters/draft`, { missing: [], letter });
    api.set(`POST ${HR}/letters`, { document: 'd2', title: 'Experience letter', shared: false, emailedTo: null });
    await press('Fill in the letter');
    await press('Fill in the letter');
    await userEvent.click(await screen.findByRole('button', { name: 'Make the letter' }));
    expect(await screen.findByText(/is with their/)).not.toHaveTextContent('They see it');
  }, 40_000);

  it('is only for HR', () => {
    mockApi({});
    renderPage(<Letters title="Letters" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});
