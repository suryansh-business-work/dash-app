import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { onJobStarted } from '../engine/happened.ts';
import { definition, deals } from '../test/fixtures.ts';
import { answer, click, mockApi, pick, refused, renderPage, sessionAs, type ApiCall } from '../testing.tsx';
import type { Module } from '../types.ts';
import { ImportButton, matchColumns } from './ImportList.tsx';

const people: Module = {
  id: 'people', name: 'People', singular: 'Person', description: 'People.', titleField: 'name', defaultSort: { field: 'name', dir: 'asc' }, owner: 'keeper',
  unique: [['name', 'email'], ['email']],
  fields: [
    { key: 'name', label: 'Full name', type: 'text', required: true },
    { key: 'email', label: 'Email', type: 'email', required: true },
    { key: 'mobile', label: 'Phone', type: 'phone' },
    { key: 'keeper', label: 'Kept by', type: 'email', required: true },
    { key: 'stage', label: 'Stage', type: 'select', required: true, defaultValue: 'new', options: [{ value: 'new', label: 'New' }] },
    { key: 'photo', label: 'Photo', type: 'file' },
  ],
};
const inspect = 'POST /api/o/acme/sheets/inspect';
const sent = 'POST /api/o/acme/m/people/import';
const sheet = { headers: ['Full Name', 'Mail', '', 'Remarks'], rows: [['Mia', 'mia@acme.com', 'x', '']], total: 1200, truncated: false };
const same = 'A person is the same when it has the same';
const file = new File(['x'], 'people.csv');
const choose = (files: File[] = [file]) => fireEvent.change(screen.getByLabelText('File to import'), { target: { files } });
const how = (call: ApiCall) => JSON.parse((call.body as FormData).get('how') as string) as unknown;

describe('matchColumns', () => {
  it('matches a header by label, key or a usual name, each field once', () => {
    expect(matchColumns(['MOBILE NUMBER', 'phone', 'e-mail address', 'full_name', 'Full name', ''], people.fields)).toEqual({ 1: 'mobile', 2: 'email', 3: 'name' });
  });
});

describe('ImportButton', () => {
  it('reads a file, matches its columns and starts the import', async () => {
    const started = vi.fn();
    const stop = onJobStarted(started);
    const api = mockApi({ [inspect]: sheet, [sent]: refused('Try again later.', 503) });
    renderPage(<ImportButton module={people} />);
    await click('Import');
    const dialog = screen.getByRole('dialog', { name: 'Import people' });
    expect(within(dialog).getByRole('link', { name: 'Download a sample file' })).toHaveAttribute('href', '/api/o/acme/m/people/import-sample');
    expect(within(dialog).getByRole('button', { name: 'Import' })).toBeDisabled();
    choose([]);
    expect(api.calls).toHaveLength(0);
    choose();
    expect(await screen.findByText('people.csv, 1,200 rows')).toBeInTheDocument();
    expect(api.to(inspect)[0]!.query.get('rows')).toBe('3');
    expect(screen.getByRole('combobox', { name: 'What Full Name fills' })).toHaveTextContent('Full name');
    expect(screen.getByRole('combobox', { name: 'What Mail fills' })).toHaveTextContent('Email');
    expect(screen.getByRole('combobox', { name: same })).toHaveTextContent('Email');

    await pick('What Column 3 fills', 'Phone');
    await pick('What Mail fills', 'Leave this column out');
    expect(screen.getByText('Match a column to Email first.')).toBeInTheDocument();
    expect(screen.queryByLabelText('What to do with the rows')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Import 1,200 rows' })).toBeDisabled();
    await pick('What Mail fills', 'Email (needed)');
    await pick(same, 'Nothing: every row is a new one');
    expect(screen.queryByLabelText('What to do with the rows')).not.toBeInTheDocument();
    await pick(same, 'Email');
    await pick('What to do with the rows', 'Only change what is here');
    await answer('Import 1,200 rows');
    expect(await screen.findByText('Try again later.')).toBeInTheDocument();
    api.set(sent, { id: 'j1' });
    await answer('Import 1,200 rows');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(started).toHaveBeenCalledWith({ id: 'j1' });
    expect(how(api.to(sent)[1]!)).toEqual({ mode: 'update', by: 'email', columns: { 0: 'name', 1: 'email', 2: 'mobile' } });
    expect((api.to(sent)[1]!.body as FormData).get('file')).toBeInstanceOf(File);
    stop();
  });

  it('makes a new record of every row when nothing tells them apart', async () => {
    const api = mockApi({ [inspect]: { ...sheet, headers: ['Full name'], rows: [] }, 'POST /api/o/acme/m/notes/import': { id: 'j2' } });
    renderPage(<ImportButton module={{ ...people, id: 'notes', unique: undefined, fields: people.fields.slice(0, 1) }} />);
    await click('Import');
    choose();
    await answer(await screen.findByRole('button', { name: 'Import 1,200 rows' }).then((b) => b.textContent!));
    await waitFor(() => expect(api.to('POST /api/o/acme/m/notes/import')).toHaveLength(1));
    expect(how(api.to('POST /api/o/acme/m/notes/import')[0]!)).toEqual({ mode: 'create', by: '', columns: { 0: 'name' } });
  });

  it('says what is wrong with a file', async () => {
    const api = mockApi({ [inspect]: { status: 422, body: { error: 'Check it.', fields: { file: 'This file is empty.' } } } });
    renderPage(<ImportButton module={people} />);
    await click('Import');
    choose();
    expect(await screen.findByText('This file is empty.')).toBeInTheDocument();
    api.set(inspect, { ...sheet, total: 0 });
    choose();
    expect(await screen.findByText('The file has no rows to import.')).toBeInTheDocument();
    api.set(inspect, { ...sheet, total: 50_000, truncated: true });
    choose();
    expect(await screen.findByText('Import at most 50,000 rows at once. Split the file.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Import 50,000 rows' })).toBeDisabled();
    await answer('Cancel');
    await click('Yes, close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('is not there for a list only the portal changes, or for somebody who only reads', () => {
    renderPage(<ImportButton module={{ ...deals, writes: 'extension' }} />);
    const reader = sessionAs('crm', 'member');
    reader.orgs[0]!.limits = { readOnly: true, pages: null };
    renderPage(<ImportButton module={deals} />, { definition, session: reader });
    expect(screen.queryByRole('button', { name: 'Import' })).not.toBeInTheDocument();
  });
});
