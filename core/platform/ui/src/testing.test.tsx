import Autocomplete from '@mui/material/Autocomplete';
import TextField from '@mui/material/TextField';
import { screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { request } from './api.ts';
import { useConfirm } from './feedback/confirm.tsx';
import { Picker, useDesk } from './kit/desk.tsx';
import { definition } from './test/fixtures.ts';
import { answer, checkForm, click, find, here, late, list, mockApi, opener, pick, rec, refused, type } from './testing.tsx';
import { y } from './yup.ts';

const api = '/api/o/acme';

function Desk({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('desk');
  const confirm = useConfirm();
  const [note, setNote] = useState('');
  const [stage, setStage] = useState('');
  const [who, setWho] = useState<string | null>(null);
  const save = async () => {
    await confirm({ title: 'Send it?', confirmLabel: 'Send' });
    await request(`${api}/notes`, { method: 'POST', body: { note, stage, who } }).then(() => desk.go('/sent'), (e: Error) => setNote(e.message));
  };
  return (
    <>
      <h1>{title} {String(desk.boss)}</h1>
      <input aria-label="Note" value={note} onChange={(e) => setNote(e.target.value)} />
      <Picker label="Stage" value={stage} options={[{ value: 'won', label: 'Won' }]} onChange={setStage} />
      <Autocomplete options={['Ida Rao', 'Ravi']} value={who} onChange={(_, v) => setWho(v)} renderInput={(params) => <TextField {...params} label="Who" />} />
      <button type="button" onClick={() => void save()}>Save</button>
    </>
  );
}

const open = opener(definition, { [`GET ${api}/m/deals`]: list(rec('d1', { name: 'Big deal' })) });

describe('the helpers of portal tests', () => {
  it('open a page, fill it, answer its question and say where it went', async () => {
    const slow = late({ ok: true });
    const { api: calls } = open(Desk, 'desk', { [`POST ${api}/notes`]: slow.route });
    expect(screen.getByRole('heading')).toHaveTextContent('Page true');
    type('Note', 'Hello');
    await pick('Stage', 'Won');
    await find('Who', 'Ida Rao');
    await click('Save');
    await answer('Send');
    await waitFor(() => expect(calls.to(`POST ${api}/notes`)[0]?.body).toEqual({ note: 'Hello', stage: 'won', who: 'Ida Rao' }));
    expect(here()).toBe('/desk');
    slow.come();
    await waitFor(() => expect(here()).toBe('/desk/sent'));
    await expect(request(`${api}/m/deals`)).resolves.toMatchObject({ total: 1, items: [{ id: 'd1', refs: {} }] });
  });

  it('refuse as the server does, for a member', async () => {
    open(Desk, 'desk?tab=2', { [`POST ${api}/notes`]: refused('Already sent') }, 'member');
    expect(screen.getByRole('heading')).toHaveTextContent('Page false');
    expect(here()).toBe('/desk?tab=2');
    await click('Save');
    await answer('Send');
    await waitFor(() => expect(screen.getByLabelText('Note')).toHaveValue('Already sent'));
  });

  it('make records, answers and the messages of a form', async () => {
    expect(rec('c1', { name: 'Ida' }, { owner: 'Ravi' }).refs).toEqual({ owner: { id: 'owner1', title: 'Ravi', deleted: false } });
    mockApi({ 'GET /raw': new Response('{"a":1}', { headers: { 'content-type': 'application/json' } }), 'GET /none': { status: 200 } });
    await expect(request('/raw')).resolves.toEqual({ a: 1 });
    await expect(request('/none')).resolves.toBeNull();
    await expect(request('/other')).rejects.toThrow('No mock for GET /other');
    const schema = y.object({ rows: y.array(y.object({ name: y.string().required('Give a name') })).required() });
    expect(checkForm(schema, { rows: [{ name: '' }] }).errors).toEqual({ 'rows.0.name': 'Give a name' });
    expect(checkForm(schema, { rows: [{ name: 'A' }] }).value).toEqual({ rows: [{ name: 'A' }] });
  });
});
