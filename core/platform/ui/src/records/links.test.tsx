import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState, type ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { PortalContext } from '../context.ts';
import type { FormValue } from '../fields.ts';
import { displayValue } from '../format.ts';
import { definition, jsonResponse, record, session } from '../test/fixtures.ts';
import { checkField } from '../test/checkField.ts';
import type { Field, FileValue, Module, PortalDefinition, RefLink } from '../types.ts';
import { FieldInput } from './FieldInput.tsx';
import { FieldValue } from './FieldValue.tsx';

const teams: Module = {
  id: 'teams', name: 'Teams', singular: 'Team', description: 'Teams.', titleField: 'name',
  defaultSort: { field: 'name', dir: 'asc' },
  fields: [{ key: 'name', label: 'Name', type: 'text', required: true, list: true, search: true }],
};
const team: Field = { key: 'team', label: 'Team', type: 'ref', module: 'teams', required: true, filter: true };
const proof: Field = { key: 'proof', label: 'Proof', type: 'file', accept: ['image/*', 'application/pdf'], maxSizeMb: 1 };
const documents: Field = { key: 'documents', label: 'Documents', type: 'file', multiple: true };
const linked: PortalDefinition = { ...definition, modules: [...definition.modules, teams] };
const acme = session.orgs[0]!;

const wrap = (node: ReactNode) => (
  <PortalContext.Provider value={{ definition: linked, session, org: acme }}>{node}</PortalContext.Provider>
);

/** A FieldInput holding its own value, reporting each change. */
function Controlled({ field, initial, onValue, link }: Readonly<{ field: Field; initial: FormValue; onValue: (value: FormValue) => void; link?: RefLink }>) {
  const [value, setValue] = useState<FormValue>(initial);
  return (
    <FieldInput
      field={field} value={value} org="acme" module="deals" link={link}
      onChange={(next) => {
        setValue(next);
        onValue(next);
      }}
    />
  );
}

/** A stand-in for XMLHttpRequest that the test answers by hand. */
class FakeXhr {
  static last: FakeXhr | null = null;
  url = '';
  headers: Record<string, string> = {};
  body: FormData | null = null;
  status = 0;
  responseText = '';
  upload: { onprogress: ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  constructor() {
    FakeXhr.last = this;
  }
  open(_method: string, url: string) {
    this.url = url;
  }
  setRequestHeader(name: string, value: string) {
    this.headers[name] = value;
  }
  send(body: FormData) {
    this.body = body;
  }
  abort() {
    this.onabort?.();
  }
  progress(loaded: number, total: number) {
    this.upload.onprogress?.({ lengthComputable: true, loaded, total });
  }
  respond(status: number, body: unknown) {
    this.status = status;
    this.responseText = JSON.stringify(body);
    this.onload?.();
  }
}

const pdf = (name = 'proof.pdf', size = 2048) => new File([new Uint8Array(size)], name, { type: 'application/pdf' });

describe('ref fields', () => {
  it('searches the linked module and stores the chosen record id', async () => {
    const urls: string[] = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      urls.push(url);
      const q = new URL(url, 'http://x').searchParams.get('q') ?? '';
      const all = [record({ name: 'Sales' }, { id: 't1' }), record({ name: 'Ops' }, { id: 't2' })];
      const items = all.filter((r) => String(r.values.name).toLowerCase().includes(q.toLowerCase()));
      return jsonResponse({ items, total: items.length, page: 1, pageSize: 10 });
    }));
    const onValue = vi.fn();
    render(wrap(<Controlled field={team} initial="" onValue={onValue} />));

    const input = screen.getByRole('combobox', { name: /Team/ });
    await userEvent.click(input);
    expect(await screen.findByRole('option', { name: 'Sales' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Ops' })).toBeInTheDocument();
    expect(urls[0]).toMatch(/^\/api\/o\/acme\/m\/teams\?/);
    expect(urls[0]).toContain('pageSize=10');

    await userEvent.type(input, 'op');
    await waitFor(() => expect(urls.some((url) => url.includes('q=op'))).toBe(true));
    await waitFor(() => expect(screen.queryByRole('option', { name: 'Sales' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('option', { name: 'Ops' }));
    expect(onValue).toHaveBeenLastCalledWith('t2');
    expect(input).toHaveValue('Ops');
  });

  it('makes a missing record from its title when the field allows it', async () => {
    const calls: string[] = [];
    let refuse = true;
    vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
      if (init?.method !== 'POST') return jsonResponse({ items: [record({ name: 'Ops' }, { id: 't2' })], total: 1, page: 1, pageSize: 10 });
      calls.push(String(init.body));
      return refuse ? jsonResponse({ error: 'No room for a team.' }, 409) : jsonResponse(record({ name: 'Design' }, { id: 't9' }), 201);
    }));
    const onValue = vi.fn();
    render(wrap(<Controlled field={{ ...team, addNew: true }} initial="" onValue={onValue} />));
    const input = screen.getByRole('combobox', { name: /Team/ });
    await userEvent.type(input, 'ops');
    expect(await screen.findByRole('option', { name: 'Ops' })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('option', { name: /Add/ })).not.toBeInTheDocument());
    await userEvent.clear(input);
    await userEvent.type(input, 'Design');
    await userEvent.click(await screen.findByRole('option', { name: 'Add “Design”' }));
    expect(await screen.findByText('No room for a team.')).toBeInTheDocument();
    refuse = false;
    await userEvent.clear(input);
    await userEvent.type(input, 'Design');
    await userEvent.click(await screen.findByRole('option', { name: 'Add “Design”' }));
    await waitFor(() => expect(onValue).toHaveBeenLastCalledWith('t9'));
    expect(input).toHaveValue('Design');
    expect(calls).toHaveLength(2);
    expect(calls[1]).toBe('{"values":{"name":"Design"}}');
  });

  it('shows the linked title of the current value and can be cleared', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse({ items: [], total: 0, page: 1, pageSize: 10 })));
    const onValue = vi.fn();
    const { container } = render(wrap(<Controlled field={{ ...team, required: false }} initial="t1" link={{ id: 't1', title: 'Sales', deleted: false }} onValue={onValue} />));
    const input = screen.getByRole('combobox', { name: /Team/ });
    expect(input).toHaveValue('Sales');
    fireEvent.click(container.querySelector('button[aria-label="Clear"]')!);
    expect(onValue).toHaveBeenLastCalledWith('');
  });

  it('shows the title as a chip, marks deleted links and falls back to the id', () => {
    const { rerender } = render(wrap(<FieldValue field={team} value="t1" link={{ id: 't1', title: 'Sales', deleted: false }} />));
    expect(screen.getByText('Sales')).toBeInTheDocument();
    rerender(wrap(<FieldValue field={team} value="t1" link={{ id: 't1', title: 'Sales', deleted: true }} />));
    expect(screen.getByText('Sales (deleted)')).toBeInTheDocument();
    rerender(wrap(<FieldValue field={team} value="t9" />));
    expect(screen.getByText('t9')).toBeInTheDocument();
  });

  it('checks ref values in forms', () => {
    expect(checkField(team, '')).toMatchObject({ error: 'Team is required' });
    expect(checkField(team, ' t1 ')).toEqual({ value: 't1' });
  });
});

describe('file fields', () => {
  const stored: FileValue = { id: 'f1', name: 'proof.pdf', mime: 'application/pdf', size: 2048 };

  it('uploads a chosen file with progress and stores what the server answers', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const onValue = vi.fn();
    render(wrap(<Controlled field={proof} initial={[]} onValue={onValue} />));

    const input = screen.getByLabelText('Upload Proof') as HTMLInputElement;
    expect(input).toHaveAttribute('accept', 'image/*,application/pdf');
    expect(input.multiple).toBe(false);
    fireEvent.change(input, { target: { files: [pdf()] } });

    const xhr = FakeXhr.last!;
    expect(xhr.url).toBe('/api/o/acme/files?module=deals&field=proof');
    expect(xhr.headers['x-portal-request']).toBe('1');
    expect((xhr.body?.get('file') as File).name).toBe('proof.pdf');
    act(() => xhr.progress(512, 1024));
    expect(screen.getByRole('progressbar', { name: 'Uploading Proof' })).toHaveAttribute('aria-valuenow', '50');

    await act(async () => xhr.respond(201, stored));
    expect(onValue).toHaveBeenLastCalledWith([stored]);
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: /proof\.pdf/ })).toHaveAttribute('href', '/api/o/acme/files/f1');
    expect(screen.getByRole('button', { name: 'Replace' })).toBeInTheDocument();
  });

  it('shows the server error when an upload is refused', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const onValue = vi.fn();
    render(wrap(<Controlled field={proof} initial={[]} onValue={onValue} />));
    fireEvent.change(screen.getByLabelText('Upload Proof'), { target: { files: [pdf()] } });
    await act(async () => FakeXhr.last!.respond(422, { error: 'Check the highlighted fields.', fields: { file: 'Proof does not take text/plain files.' } }));
    expect(screen.getByText('proof.pdf: Proof does not take text/plain files.')).toBeInTheDocument();
    expect(onValue).not.toHaveBeenCalled();
  });

  it('refuses files that are too large or of the wrong type before uploading', () => {
    const XhrSpy = vi.fn();
    vi.stubGlobal('XMLHttpRequest', XhrSpy);
    render(wrap(<Controlled field={proof} initial={[]} onValue={vi.fn()} />));
    const input = screen.getByLabelText('Upload Proof');
    fireEvent.change(input, { target: { files: [pdf('big.pdf', 2 * 1024 * 1024)] } });
    expect(screen.getByText('big.pdf is larger than 1 MB.')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [new File(['a,b'], 'sheet.csv', { type: 'text/csv' })] } });
    expect(screen.getByText('Proof does not take files like sheet.csv.')).toBeInTheDocument();
    expect(XhrSpy).not.toHaveBeenCalled();
  });

  it('adds to and removes from a multiple file field', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const onValue = vi.fn();
    const first: FileValue = { id: 'f0', name: 'a.png', mime: 'image/png', size: 10 };
    render(wrap(<Controlled field={documents} initial={[first]} onValue={onValue} />));
    expect((screen.getByLabelText('Upload Documents') as HTMLInputElement).multiple).toBe(true);
    fireEvent.change(screen.getByLabelText('Upload Documents'), { target: { files: [pdf()] } });
    await act(async () => FakeXhr.last!.respond(201, stored));
    expect(onValue).toHaveBeenLastCalledWith([first, stored]);
    expect(FakeXhr.last!.url).toBe('/api/o/acme/files?module=deals&field=documents');

    const chip = screen.getByRole('link', { name: /a\.png/ });
    fireEvent.keyUp(chip, { key: 'Delete' });
    expect(onValue).toHaveBeenLastCalledWith([stored]);
  });

  it('shows files as chips with image thumbnails and download links', () => {
    const files: FileValue[] = [{ id: 'img', name: 'logo.png', mime: 'image/png', size: 2048 }, stored];
    const { container } = render(wrap(<FieldValue field={documents} value={files} />));
    expect(screen.getByRole('link', { name: 'logo.png (2 KB)' })).toHaveAttribute('href', '/api/o/acme/files/img');
    expect(screen.getByRole('link', { name: /proof\.pdf/ })).toHaveAttribute('href', '/api/o/acme/files/f1');
    expect(container.querySelector('img')).toHaveAttribute('src', '/api/o/acme/files/img');
    expect(container.querySelectorAll('img')).toHaveLength(1);
  });

  it('checks and formats file values', () => {
    expect(checkField({ ...proof, required: true }, [])).toMatchObject({ error: 'Proof is required' });
    expect(checkField(proof, [stored, stored])).toMatchObject({ error: 'Attach one file' });
    expect(checkField(proof, [stored])).toEqual({ value: stored });
    expect(checkField(documents, [stored, stored])).toEqual({ value: [stored, stored] });
    expect(displayValue(documents, [stored, { ...stored, name: 'b.pdf' }])).toBe('proof.pdf, b.pdf');
  });
});
