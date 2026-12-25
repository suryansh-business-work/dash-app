import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { mockApi, record, renderPage } from '../testing.tsx';
import { definition } from '../test/fixtures.ts';
import type { Module } from '../types.ts';
import { ModuleSection } from './ModuleSection.tsx';
import { RecordDialog } from '../records/RecordDialog.tsx';

const deals = definition.modules[0]!;
const locked: Module = { ...deals, writes: 'extension' };
const page = { items: [record({ name: 'Acme', stage: 'new' })], total: 1, page: 1, pageSize: 25 };

describe('ModuleSection for a module written by its extension', () => {
  it('shows records read-only: no New, no Delete, no Save', async () => {
    mockApi({ 'GET /api/o/acme/m/deals': page });
    renderPage(<ModuleSection module={locked} title="Deals" />);
    await userEvent.click(await screen.findByText('Acme'));
    expect(screen.queryByRole('button', { name: /New deal/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete deal' })).not.toBeInTheDocument();
    expect(await screen.findByText(/change only through this portal/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
  });

  it('creates through the extension route when one is given', async () => {
    const api = mockApi({
      'GET /api/o/acme/m/deals': page,
      'POST /api/o/acme/deals/new': { status: 201, body: record({ name: 'Fresh', stage: 'new' }, { id: 'r2' }) },
    });
    renderPage(<ModuleSection module={locked} title="Deals" createUrl="/api/o/acme/deals/new" />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: 'New deal' }));
    await user.type(screen.getByRole('textbox', { name: /^Name/ }), 'Fresh');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved “Fresh”.')).toBeInTheDocument();
    expect(api.to('POST /api/o/acme/deals/new')).toHaveLength(1);
    expect(api.to('POST /api/o/acme/m/deals')).toHaveLength(0);
  });
});

describe('ModuleSection of a portal with pages of its own', () => {
  it('opens the page of a record instead of its form', async () => {
    mockApi({ 'GET /api/o/acme/m/deals': page });
    const onOpen = vi.fn();
    renderPage(<ModuleSection module={deals} title="Deals" onOpen={onOpen} />);
    await userEvent.click(await screen.findByText('Acme'));
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ values: expect.objectContaining({ name: 'Acme' }) }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});

describe('RecordDialog', () => {
  it('starts a new record with what the page knows', async () => {
    const api = mockApi({ 'POST /api/o/acme/m/deals': record({ name: 'Known' }) });
    renderPage(<RecordDialog org="acme" module={deals} record={null} apps={[]} start={{ values: { name: 'Known' }, refs: {} }} onSaved={vi.fn()} onClose={vi.fn()} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    expect(api.to('POST /api/o/acme/m/deals')[0]?.body).toMatchObject({ values: { name: 'Known' } });
  });
});
