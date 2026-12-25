import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState, type ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { PortalContext } from '../context.ts';
import type { FormValue } from '../fields.ts';
import { definition, jsonResponse, record, session } from '../test/fixtures.ts';
import type { Field, FileValue, Module, PortalDefinition, RefLink } from '../types.ts';
import { FieldInput } from './FieldInput.tsx';
import { FieldValue } from './FieldValue.tsx';
import { FileChips, FileThumb } from './FileChips.tsx';
import { FileInput } from './FileInput.tsx';
import { RefPicker } from './RefPicker.tsx';
import { SourceChip, sourceName } from './SourceChip.tsx';

const teams: Module = {
  id: 'teams', name: 'Teams', singular: 'Team', description: 'Teams.', titleField: 'name',
  defaultSort: { field: 'name', dir: 'asc' },
  fields: [{ key: 'name', label: 'Name', type: 'text', required: true, list: true, search: true }],
};
const linked: PortalDefinition = { ...definition, modules: [...definition.modules, teams] };
const acme = session.orgs[0]!;
const inOrg = (node: ReactNode) => <PortalContext.Provider value={{ definition: linked, session, org: acme }}>{node}</PortalContext.Provider>;

function Controlled({ field, initial, onValue, error }: Readonly<{ field: Field; initial: FormValue; onValue: (value: FormValue) => void; error?: string }>) {
  const [value, setValue] = useState<FormValue>(initial);
  return <FieldInput field={field} value={value} error={error} onChange={(next) => { setValue(next); onValue(next); }} />;
}

class FakeXhr {
  static all: FakeXhr[] = [];
  url = '';
  status = 0;
  responseText = '';
  upload: { onprogress: ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  constructor() { FakeXhr.all.push(this); }
  open(_method: string, url: string) { this.url = url; }
  setRequestHeader() {}
  send() {}
  abort() { this.onabort?.(); }
  respond(status: number, body: unknown) {
    this.status = status;
    this.responseText = JSON.stringify(body);
    this.onload?.();
  }
}
const lastXhr = () => FakeXhr.all[FakeXhr.all.length - 1]!;
const pdf = (name = 'a.pdf') => new File([new Uint8Array(16)], name, { type: 'application/pdf' });
const stored = (id: string, name = `${id}.pdf`): FileValue => ({ id, name, mime: 'application/pdf', size: 16 });

describe('FieldInput', () => {
  it('labels optional fields, shows help and errors, and reports typing', async () => {
    const onValue = vi.fn();
    const { rerender } = render(<Controlled field={{ key: 'note', label: 'Note', type: 'text', help: 'A short note' }} initial="" onValue={onValue} />);
    const box = screen.getByRole('textbox', { name: 'Note (optional)' });
    expect(box).toHaveAttribute('maxlength', '500');
    expect(screen.getByText('A short note')).toBeInTheDocument();
    await userEvent.type(box, 'hi');
    expect(onValue).toHaveBeenLastCalledWith('hi');
    rerender(<Controlled field={{ key: 'note', label: 'Note', type: 'text', required: true }} initial="" error="Note is required" onValue={onValue} />);
    expect(screen.getByRole('textbox', { name: /^Note/ })).toHaveAttribute('aria-required', 'true');
    expect(screen.getByText('Note is required')).toBeInTheDocument();
  });

  it('shows a non-text value as an empty box', () => {
    render(<FieldInput field={{ key: 'name', label: 'Name', type: 'text' }} value={['x']} onChange={vi.fn()} />);
    expect(screen.getByRole('textbox')).toHaveValue('');
  });

  it('uses the browser inputs for each type', () => {
    const types = [
      { key: 'e', label: 'E', type: 'email' as const, attr: ['type', 'email'] },
      { key: 'p', label: 'P', type: 'phone' as const, attr: ['type', 'tel'] },
      { key: 'u', label: 'U', type: 'url' as const, attr: ['type', 'url'] },
      { key: 'd', label: 'D', type: 'date' as const, attr: ['type', 'date'] },
      { key: 't', label: 'T', type: 'datetime' as const, attr: ['type', 'datetime-local'] },
      { key: 'n', label: 'N', type: 'number' as const, attr: ['inputmode', 'decimal'] },
    ];
    for (const { attr, ...field } of types) {
      const { container, unmount } = render(<FieldInput field={field} value="" onChange={vi.fn()} />);
      expect(container.querySelector('input')).toHaveAttribute(attr[0]!, attr[1]);
      unmount();
    }
    const { container } = render(<FieldInput field={{ key: 'l', label: 'Long', type: 'longtext' }} value="x" onChange={vi.fn()} />);
    expect(container.querySelector('textarea')).toHaveAttribute('maxlength', '10000');
  });

  it('shows the currency symbol, the code when the code is unknown', () => {
    const symbol = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'EUR' }).formatToParts(0).find((p) => p.type === 'currency')!.value;
    const inr = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'INR' }).formatToParts(0).find((p) => p.type === 'currency')!.value;
    const { rerender } = render(<FieldInput field={{ key: 'v', label: 'Value', type: 'currency', currency: 'EUR' }} value="5" onChange={vi.fn()} />);
    expect(screen.getByText(symbol)).toBeInTheDocument();
    rerender(<FieldInput field={{ key: 'v', label: 'Value', type: 'currency' }} value="5" onChange={vi.fn()} />);
    expect(screen.getByText(inr)).toBeInTheDocument();
    rerender(<FieldInput field={{ key: 'v', label: 'Value', type: 'currency', currency: 'nope!' }} value="5" onChange={vi.fn()} />);
    expect(screen.getByText('nope!')).toBeInTheDocument();
  });

  it('offers None for an optional select and only the options for a required one', async () => {
    const onValue = vi.fn();
    const options = [{ value: 'a', label: 'Alpha' }];
    const { unmount } = render(<Controlled field={{ key: 's', label: 'Kind', type: 'select', options }} initial="a" onValue={onValue} />);
    await userEvent.click(screen.getByRole('combobox', { name: 'Kind (optional)' }));
    await userEvent.click(screen.getByRole('option', { name: 'None' }));
    expect(onValue).toHaveBeenLastCalledWith('');
    unmount();
    render(<FieldInput field={{ key: 's', label: 'Kind', type: 'select', required: true }} value="" onChange={vi.fn()} />);
    await userEvent.click(screen.getByRole('combobox', { name: /^Kind/ }));
    expect(screen.queryByRole('option')).not.toBeInTheDocument();
  });

  it('shows a choice as buttons, with None while it may stay empty', async () => {
    const size: Field = { key: 'size', label: 'Size', type: 'select', radio: true, help: 'Of the shop', options: [{ value: 's', label: 'Small' }, { value: 'l', label: 'Large' }] };
    const onValue = vi.fn();
    const { rerender } = render(<Controlled field={size} initial="" onValue={onValue} />);
    expect(screen.getByRole('radiogroup', { name: 'Size (optional)' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'None' })).toBeChecked();
    expect(screen.getByText('Of the shop')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('radio', { name: 'Large' }));
    expect(onValue).toHaveBeenLastCalledWith('l');
    rerender(<Controlled field={{ ...size, required: true, help: undefined }} initial="" onValue={onValue} />);
    expect(screen.queryByRole('radio', { name: 'None' })).not.toBeInTheDocument();
  });

  it('switches booleans and shows their help or error', async () => {
    const onValue = vi.fn();
    const { rerender } = render(<Controlled field={{ key: 'hot', label: 'Hot', type: 'boolean' }} initial={false} onValue={onValue} />);
    expect(screen.queryByText(/./, { selector: 'p' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: 'Hot' }));
    expect(onValue).toHaveBeenLastCalledWith(true);
    expect(screen.getByRole('switch')).toBeChecked();
    rerender(<Controlled field={{ key: 'hot', label: 'Hot', type: 'boolean', help: 'Mark it' }} initial={false} error="Wrong" onValue={onValue} />);
    expect(screen.getByText('Wrong')).toBeInTheDocument();
  });

  it('picks from a multiselect and shows option labels', async () => {
    const onValue = vi.fn();
    const field: Field = { key: 'm', label: 'Regions', type: 'multiselect', options: [{ value: 'in', label: 'India' }, { value: 'us', label: 'USA' }] };
    render(<Controlled field={field} initial={['in', 7 as unknown as string]} onValue={onValue} />);
    expect(screen.getByText('India')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Regions (optional)' }));
    await userEvent.click(screen.getByRole('option', { name: 'USA' }));
    expect(onValue).toHaveBeenLastCalledWith(['in', 'us']);
  });

  it('adds free tags and tells how', async () => {
    const onValue = vi.fn();
    render(<Controlled field={{ key: 'tags', label: 'Tags', type: 'tags' }} initial="" onValue={onValue} />);
    expect(screen.getByText('Type and press Enter to add')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('combobox', { name: 'Tags (optional)' }), 'vip{Enter}');
    expect(onValue).toHaveBeenLastCalledWith(['vip']);
  });

  it('lists nothing for a multiselect without options and shows its help', async () => {
    render(<FieldInput field={{ key: 'm', label: 'Regions', type: 'multiselect', help: 'Pick some' }} value={[]} onChange={vi.fn()} />);
    expect(screen.getByText('Pick some')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox'));
    expect(screen.queryByRole('option')).not.toBeInTheDocument();
  });
});

describe('FieldValue', () => {
  const text: Field = { key: 't', label: 'T', type: 'text' };

  it('shows a dash for empty values', () => {
    for (const value of [null, undefined, '', []]) {
      const { container, unmount } = render(<FieldValue field={text} value={value} />);
      expect(container).toHaveTextContent('—');
      unmount();
    }
    const { container } = render(<FieldValue field={{ key: 'r', label: 'R', type: 'ref' }} value={5} />);
    expect(container).toHaveTextContent('—');
  });

  it('shows ref ids when the link names another record or has no title', () => {
    const ref: Field = { key: 'r', label: 'R', type: 'ref' };
    const { rerender } = render(<FieldValue field={ref} value="t1" link={{ id: 't2', title: 'Other', deleted: true }} />);
    expect(screen.getByText('t1')).toBeInTheDocument();
    rerender(<FieldValue field={ref} value="t1" link={{ id: 't1', title: null, deleted: false }} />);
    expect(screen.getByText('t1')).toBeInTheDocument();
  });

  it('shows lists as chips, multiselects by label', () => {
    const { rerender } = render(<FieldValue field={{ key: 'm', label: 'M', type: 'multiselect', options: [{ value: 'in', label: 'India' }] }} value={['in', 'xx']} />);
    expect(screen.getByText('India')).toBeInTheDocument();
    expect(screen.getByText('xx')).toBeInTheDocument();
    rerender(<FieldValue field={{ key: 'g', label: 'G', type: 'tags', options: [{ value: 'in', label: 'India' }] }} value={['in']} />);
    expect(screen.getByText('in')).toBeInTheDocument();
  });

  it('shows numbers, selects, links and long text', () => {
    const { rerender, container } = render(<FieldValue field={{ key: 'n', label: 'N', type: 'number' }} value={7} />);
    expect(container).toHaveTextContent('7');
    rerender(<FieldValue field={{ key: 's', label: 'S', type: 'select', options: [{ value: 'won', label: 'Won' }] }} value="won" />);
    expect(screen.getByText('Won')).toBeInTheDocument();
    rerender(<FieldValue field={{ key: 'e', label: 'E', type: 'email' }} value="a@b.co" />);
    expect(screen.getByRole('link', { name: 'a@b.co' })).toHaveAttribute('href', 'mailto:a@b.co');
    rerender(<FieldValue field={{ key: 'p', label: 'P', type: 'phone' }} value="+91 98765-43210" />);
    expect(screen.getByRole('link', { name: '+91 98765-43210' })).toHaveAttribute('href', 'tel:+919876543210');
    rerender(<FieldValue field={{ key: 'u', label: 'U', type: 'url' }} value="https://dashapp.cloud/docs" />);
    const link = screen.getByRole('link', { name: 'dashapp.cloud/docs' });
    expect(link).toHaveAttribute('target', '_blank');
    const outer = vi.fn();
    render(<div onClick={outer}><FieldValue field={{ key: 'e', label: 'E', type: 'email' }} value="x@y.co" /></div>);
    fireEvent.click(screen.getByRole('link', { name: 'x@y.co' }));
    expect(outer).not.toHaveBeenCalled();
    rerender(<FieldValue field={{ key: 'l', label: 'L', type: 'longtext' }} value={'a'.repeat(100)} />);
    expect(screen.getByText(`${'a'.repeat(80)}…`)).toHaveAttribute('title', 'a'.repeat(100));
    rerender(<FieldValue field={{ key: 'l', label: 'L', type: 'longtext' }} value="short" />);
    expect(screen.getByText('short')).toBeInTheDocument();
    rerender(<FieldValue field={text} value={true} />);
    expect(screen.getByText('Yes')).toBeInTheDocument();
  });

  it('shows files without an organization as plain chips, and a dash for no files', () => {
    const files: Field = { key: 'f', label: 'F', type: 'file', multiple: true };
    const { container, rerender } = render(<FieldValue field={files} value={[stored('f1')]} />);
    expect(screen.getByText('f1.pdf')).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    rerender(<FieldValue field={files} value={[{ bogus: true }]} />);
    expect(container).toHaveTextContent('—');
  });
});

describe('FileChips', () => {
  it('shows icons for PDFs and other files, and images only inside an organization', () => {
    const doc: FileValue = { id: 'd', name: 'notes.docx', mime: 'application/msword', size: 10 };
    const image: FileValue = { id: 'i', name: 'logo.png', mime: 'image/png', size: 10 };
    const { container } = render(<FileChips files={[doc, image, stored('p')]} org={null} />);
    expect(container.querySelectorAll('img')).toHaveLength(0);
    expect(container.querySelector('[data-testid="InsertDriveFileOutlinedIcon"]')).toBeInTheDocument();
    expect(container.querySelector('[data-testid="PictureAsPdfOutlinedIcon"]')).toBeInTheDocument();
    expect(screen.getAllByRole('button')).toHaveLength(3);
    const thumb = render(<FileThumb file={image} org="acme" size={40} />);
    expect(thumb.container.querySelector('img')).toHaveAttribute('src', '/api/o/acme/files/i');
  });

  it('removes a file with its delete button', async () => {
    const onDelete = vi.fn();
    const outer = vi.fn();
    render(<div onClick={outer}><FileChips files={[stored('p')]} org="acme" onDelete={onDelete} /></div>);
    fireEvent.click(screen.getByRole('link', { name: /p\.pdf/ }));
    expect(outer).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId('CancelIcon'));
    expect(onDelete).toHaveBeenCalledWith(stored('p'));
  });
});

describe('SourceChip', () => {
  it('names the source portal, by name when it is known', () => {
    expect(sourceName('crm.deals:9', session.apps)).toBe('CRM');
    expect(sourceName('billing:1', session.apps)).toBe('billing');
    const { container, rerender } = render(<SourceChip source={null} apps={session.apps} />);
    expect(container).toBeEmptyDOMElement();
    rerender(<SourceChip source="hr.people:2" apps={session.apps} />);
    expect(screen.getByText('from HR').closest('[title]')).toHaveAttribute('title', 'hr.people:2');
  });
});

describe('FileInput', () => {
  const single: Field = { key: 'proof', label: 'Proof', type: 'file', required: true };
  const many: Field = { key: 'docs', label: 'Docs', type: 'file', multiple: true };

  it('cannot upload outside an organization', () => {
    const onChange = vi.fn();
    render(<FileInput field={single} files={[]} onChange={onChange} label="Proof" help="" />);
    expect(screen.getByRole('button', { name: 'Upload' })).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Upload Proof'), { target: { files: [pdf()] } });
    expect(onChange).not.toHaveBeenCalled();
  });

  it('opens the file picker and ignores an empty choice', async () => {
    render(inOrg(<FileInput field={single} files={[]} onChange={vi.fn()} label="Proof" help="Attach the receipt" />));
    const input = screen.getByLabelText('Upload Proof') as HTMLInputElement;
    const click = vi.spyOn(input, 'click');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(click).toHaveBeenCalled();
    fireEvent.change(input, { target: { files: null } });
    fireEvent.change(input, { target: { files: [] } });
    expect(screen.getByText('Attach the receipt')).toBeInTheDocument();
    expect(screen.getByText('Up to 10 MB')).toBeInTheDocument();
  });

  it('takes one file at a time for a single field and shows the field error', () => {
    render(<FileInput field={single} files={[]} onChange={vi.fn()} label="Proof" help="" error="Proof is required" org="acme" />);
    expect(screen.getByText('Proof is required')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Upload Proof'), { target: { files: [pdf('a.pdf'), pdf('b.pdf')] } });
    expect(screen.getByText('Choose one file.')).toBeInTheDocument();
  });

  it('caps a multiple field at ten files', () => {
    const nine = Array.from({ length: 9 }, (_, i) => stored(`f${i}`));
    const { rerender } = render(<FileInput field={many} files={nine} onChange={vi.fn()} label="Docs" help="" org="acme" />);
    expect(screen.getByText('Up to 10 MB, 10 files')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Upload Docs'), { target: { files: [pdf('a.pdf'), pdf('b.pdf')] } });
    expect(screen.getByText('Attach at most 10 files.')).toBeInTheDocument();
    rerender(<FileInput field={many} files={[...nine, stored('f9')]} onChange={vi.fn()} label="Docs" help="" org="acme" />);
    expect(screen.getByRole('button', { name: 'Upload' })).toBeDisabled();
  });

  it('uploads files without a type, with no module target, and stops at the first failure', async () => {
    FakeXhr.all = [];
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const onChange = vi.fn();
    render(<FileInput field={many} files={[]} onChange={onChange} label="Docs" help="" org="acme" />);
    const plain = new File(['x'], 'raw', { type: '' });
    fireEvent.change(screen.getByLabelText('Upload Docs'), { target: { files: [plain, pdf('b.pdf'), pdf('c.pdf')] } });
    expect(lastXhr().url).toBe('/api/o/acme/files');
    expect(screen.getByRole('button', { name: 'Upload' })).toBeDisabled();
    await act(async () => lastXhr().respond(201, stored('raw', 'raw')));
    await act(async () => lastXhr().onerror?.());
    expect(screen.getByText('b.pdf: The upload failed. Check your connection and try again.')).toBeInTheDocument();
    expect(FakeXhr.all).toHaveLength(2);
    expect(onChange).toHaveBeenCalledWith([stored('raw', 'raw')]);
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
  });

  it('keeps nothing when the only upload fails', async () => {
    FakeXhr.all = [];
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const onChange = vi.fn();
    render(inOrg(<FileInput field={single} files={[stored('old')]} onChange={onChange} label="Proof" help="" module="deals" />));
    expect(screen.getByRole('button', { name: 'Replace' })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Upload Proof'), { target: { files: [pdf()] } });
    await act(async () => lastXhr().respond(500, { error: 'Disk full' }));
    expect(screen.getByText('a.pdf: Disk full')).toBeInTheDocument();
    expect(onChange).not.toHaveBeenCalled();
  });

  it('removes a file from the list', () => {
    const onChange = vi.fn();
    render(<FileInput field={many} files={[stored('a'), stored('b')]} onChange={onChange} label="Docs" help="" org="acme" />);
    fireEvent.click(within(screen.getByRole('link', { name: /a\.pdf/ })).getByTestId('CancelIcon'));
    expect(onChange).toHaveBeenCalledWith([stored('b')]);
  });
});

describe('RefPicker', () => {
  const team: Field = { key: 'team', label: 'Team', type: 'ref', module: 'teams' };

  function Picker({ initial, link }: Readonly<{ initial: string; link?: RefLink }>) {
    const [value, setValue] = useState(initial);
    return (
      <>
        <RefPicker field={team} value={value} onChange={setValue} label="Team" help="" link={link} />
        <button type="button" onClick={() => setValue('')}>clear</button>
        <button type="button" onClick={() => setValue('t7')}>other</button>
        <output>{value}</output>
      </>
    );
  }

  it('follows values set from outside', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse({ items: [], total: 0, page: 1, pageSize: 10 })));
    render(inOrg(<Picker initial="t1" link={{ id: 't1', title: 'Sales', deleted: false }} />));
    const input = screen.getByRole('combobox', { name: 'Team' });
    expect(input).toHaveValue('Sales');
    await userEvent.click(screen.getByRole('button', { name: 'other' }));
    expect(input).toHaveValue('t7');
    await userEvent.click(screen.getByRole('button', { name: 'clear' }));
    expect(input).toHaveValue('');
  });

  it('says when nothing exists or matches, and shows load errors', async () => {
    let answer: Response | null = null;
    vi.stubGlobal('fetch', vi.fn(async () => answer ?? jsonResponse({ items: [], total: 0, page: 1, pageSize: 10 })));
    render(inOrg(<Picker initial="" />));
    const input = screen.getByRole('combobox', { name: 'Team' });
    await userEvent.click(input);
    expect(await screen.findByText('No teams yet')).toBeInTheDocument();
    await userEvent.type(input, 'zz');
    expect(await screen.findByText('No teams match “zz”')).toBeInTheDocument();
    answer = jsonResponse({ error: 'Search is down' }, 500);
    await userEvent.type(input, 'y');
    expect(await screen.findByText('Search is down')).toBeInTheDocument();
  });

  it('shows a spinner while searching and stores the pick, untitled records by id', async () => {
    let release: (r: Response) => void = () => {};
    vi.stubGlobal('fetch', vi.fn(() => new Promise<Response>((resolve) => { release = resolve; })));
    render(inOrg(<Picker initial="" />));
    await userEvent.click(screen.getByRole('combobox', { name: 'Team' }));
    expect(await screen.findByText('Searching…')).toBeInTheDocument();
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
    await act(async () => release(jsonResponse({ items: [record({ name: '' }, { id: 't3' })], total: 1, page: 1, pageSize: 10 })));
    await userEvent.click(await screen.findByRole('option', { name: 't3' }));
    expect(screen.getByRole('status')).toHaveTextContent('t3');
  });

  it('loads nothing outside a portal and falls back to "records"', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    render(<RefPicker field={team} value="" onChange={vi.fn()} label="Team" help="Pick a team" org="acme" />);
    expect(screen.getByText('Pick a team')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Team' }));
    expect(await screen.findByText('No records yet')).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('searches the given organization', async () => {
    const urls: string[] = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string) => { urls.push(url); return jsonResponse({ items: [], total: 0, page: 1, pageSize: 10 }); }));
    render(inOrg(<RefPicker field={{ ...team, required: true }} value="" onChange={vi.fn()} label="Team" help="Team is required" error="Team is required" org="globex" />));
    await userEvent.click(screen.getByRole('combobox', { name: /Team/ }));
    await waitFor(() => expect(urls[0]).toMatch(/^\/api\/o\/globex\/m\/teams\?/));
    expect(screen.getByText('Team is required')).toBeInTheDocument();
  });
});
