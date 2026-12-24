import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import { MediaTab } from './MediaTab.tsx';
import { calendarPath, deleteSurvey, saveSurvey, sendImage, surveysPath, type MediaGroup, type MediaItem, type SurveyInput } from './tabsApi.ts';

vi.setConfig({ testTimeout: 30_000 });
afterEach(() => vi.unstubAllGlobals());

const L = `${CRM}/leads/l1`;

/** An XMLHttpRequest stand-in whose answer each test sets. */
class FakeXhr {
  static sent: string[] = [];
  static answer: { status: number; text: string; computable?: boolean; fail?: boolean } = { status: 200, text: '{}' };
  status = 0;
  responseText = '';
  upload: { onprogress: ((e: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  private url = '';
  open(_m: string, url: string) { this.url = url; }
  setRequestHeader() {}
  send() {
    FakeXhr.sent.push(this.url);
    const a = FakeXhr.answer;
    this.upload.onprogress?.({ lengthComputable: a.computable ?? true, loaded: 1, total: 4 });
    this.status = a.status;
    this.responseText = a.text;
    setTimeout(() => (a.fail ? this.onerror?.() : this.onload?.()), 0);
  }
}

const file = (name = 'logo.png') => new File(['x'], name, { type: 'image/png' });

describe('sendImage', () => {
  const send = async (answer: typeof FakeXhr.answer) => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    FakeXhr.answer = answer;
    const progress: number[] = [];
    try {
      return { value: await sendImage('/up', file(), (f) => progress.push(f)), progress };
    } catch (e) {
      return { error: (e as Error).message, progress };
    }
  };

  it('reports progress and returns the saved item', async () => {
    expect(await send({ status: 201, text: '{"id":"m9"}' })).toEqual({ value: { id: 'm9' }, progress: [0.25, 1] });
    expect(await send({ status: 200, text: '', computable: false })).toEqual({ value: null, progress: [1] });
    expect(await send({ status: 200, text: 'not json' })).toMatchObject({ value: null });
  });

  it('explains a refused or failed upload', async () => {
    expect((await send({ status: 422, text: '{"fields":{"file":"Use PNG or JPEG."}}' })).error).toBe('Use PNG or JPEG.');
    expect((await send({ status: 400, text: '{"error":"Bad image."}' })).error).toBe('Bad image.');
    expect((await send({ status: 400, text: '{"message":"Too wide."}' })).error).toBe('Too wide.');
    expect((await send({ status: 413, text: '' })).error).toBe('This file is too large.');
    expect((await send({ status: 500, text: 'oops' })).error).toBe('The upload failed.');
    expect((await send({ status: 0, text: '', fail: true })).error).toBe('The upload failed. Check your connection and try again.');
  });
});

describe('survey and calendar calls', () => {
  it('builds the calendar path and saves or deletes a survey', async () => {
    expect(calendarPath('acme', { from: '2026-12-01', status: '' })).toBe(`${CRM}/calendar?from=2026-12-01`);
    expect(surveysPath('acme')).toBe(`${CRM}/surveys`);
    const api = mockApi({ [`POST ${CRM}/surveys`]: { id: 's1' }, [`PUT ${CRM}/surveys/s1`]: { id: 's1' }, [`DELETE ${CRM}/surveys/s1`]: { ok: true } });
    const input: SurveyInput = { title: 'Fit', description: '', category: '', subCategory: '', active: true, cover: '', progress: false, thanksTitle: '', thanksButton: '', thanksLink: '', questions: [] };
    await saveSurvey('acme', input);
    await saveSurvey('acme', input, 's1');
    await deleteSurvey('acme', 's1');
    expect(api.calls.map((c) => `${c.method} ${c.path}`)).toEqual([`POST ${CRM}/surveys`, `PUT ${CRM}/surveys/s1`, `DELETE ${CRM}/surveys/s1`]);
    expect(api.calls[0]!.body).toEqual(input);
  });
});

const item = (id: string, name: string, group: string): MediaItem => ({
  id, group, name, url: `/api/o/acme/files/${id}`, file: { id: `f-${id}`, name: `${id}.png`, mime: 'image/png', size: 1024 }, createdBy: 'sam@acme.com', createdAt: '2026-12-01T10:00:00Z',
});

describe('Logos & Images moves and replaces', () => {
  const groups = (): MediaGroup[] => [
    { id: 'logo', label: 'Logos', max: 10, items: [item('m1', 'Main logo', 'logo'), item('m2', 'Shop front', 'image'), item('m3', 'Odd one', 'misc')] },
    { id: 'shop', label: 'Shop', max: 5, items: [] },
  ];

  async function move(name: string, folder: string | null) {
    await userEvent.click(screen.getByRole('button', { name: `${name} actions` }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Move to folder' }));
    const dialog = await screen.findByRole('dialog', { name: `Move ${name}` });
    if (folder) await pick('Folder', folder, dialog);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: `Move ${name}` })).not.toBeInTheDocument());
  }

  it('moves an image to another group only when the group changes, and replaces a file', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    FakeXhr.sent = [];
    FakeXhr.answer = { status: 200, text: '{}' };
    const api = mockApi({
      [`GET ${L}/media`]: { groups: groups() },
      [`PUT ${L}/media/m1`]: {},
      [`PUT ${L}/media/m3`]: {},
    });
    renderPage(<MediaTab leadId="l1" />, { session: member, definition });
    const logos = await screen.findByRole('region', { name: 'Logos' });
    expect(within(logos).getByText('(3 of 10)')).toBeInTheDocument();

    await move('Main logo', 'Shop');
    expect(api.to(`PUT ${L}/media/m1`).map((c) => c.body)).toEqual([{ group: 'shop' }]);
    await move('Main logo', 'Logos');
    await move('Main logo', 'No folder');
    expect(api.to(`PUT ${L}/media/m1`)).toHaveLength(1);
    await move('Odd one', null);
    expect(api.to(`PUT ${L}/media/m3`).map((c) => c.body)).toEqual([{ group: 'misc' }]);

    await userEvent.click(screen.getByRole('button', { name: 'Shop front actions' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Preview' }));
    expect(await screen.findByText(/ · Images$/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close preview' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const loads = api.to(`GET ${L}/media`).length;
    await userEvent.click(screen.getByRole('button', { name: 'Main logo actions' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Replace' }));
    fireEvent.change(within(logos).getByTestId('image-replace'), { target: { files: [file('new.png')] } });
    await waitFor(() => expect(FakeXhr.sent).toEqual(['/api/o/acme/media/leads/l1/m1/replace']));
    await waitFor(() => expect(api.to(`GET ${L}/media`).length).toBeGreaterThan(loads));
  });
});
