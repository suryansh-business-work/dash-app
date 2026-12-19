import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SubtitleTrack } from './api.ts';
import { agent, API, definition, M, page, rows, T } from './fixtures.ts';
import { Learnings } from './Learnings.tsx';
import { clockOf, msOf } from './schemas.ts';
import { languageName, Subtitles } from './Subtitles.tsx';

const SUBS = `${API}/learnings/l1/subtitles`;
const track = (over: Partial<SubtitleTrack> = {}): SubtitleTrack => ({
  id: 's1', version: 3, language: 'en', madeBy: 'person', checked: true, videoChanged: false, updatedAt: '2026-12-10T10:00:00Z',
  cues: [{ start: 0, end: 1500, text: 'Open the app' }, { start: 1500, end: 4000, text: 'Press Save' }], ...over,
});
const render = (items: SubtitleTrack[], canListen = false) => {
  const onChanged = vi.fn();
  renderPage(<Subtitles learning="l1" tracks={{ items, canListen }} onChanged={onChanged} />, { session: agent, definition });
  return onChanged;
};
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const pickLanguage = async (dialog: HTMLElement, label: string, name: string) => {
  await userEvent.click(within(dialog).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name }));
};

describe('Times', () => {
  it('reads and writes minutes and seconds', () => {
    expect([msOf('1:05.5'), msOf('0:00'), msOf('1:00:01,25'), msOf('65'), msOf('1:75'), msOf('')]).toEqual([65_500, 0, 3_601_250, null, null, null]);
    expect([clockOf(0), clockOf(65_500), clockOf(3_601_250), clockOf(600_000)]).toEqual(['0:00', '1:05.5', '1:00:01.25', '10:00']);
  });
});

describe('Languages', () => {
  it('have a name, and an odd code stands for itself', () => {
    expect(languageName('fr')).toBe('French');
    expect(languageName('Not a code!')).toBe('Not a code!');
  });
});

describe('Subtitles', () => {
  it('gives the player a track for each language', async () => {
    const learning = record({ title: 'Getting started', topic: 'tp1', language: 'en', videoUrl: 'https://cdn.example.com/start.mp4', status: 'draft' }, { id: 'l1' });
    mockApi({
      [`GET ${M('learning-topics')}`]: page([]), [T('learnings')]: rows([learning]), [`GET ${M('learnings')}/l1`]: learning,
      [`GET ${SUBS}`]: { items: [track(), track({ id: 's2', language: 'pt-BR' })], canListen: false },
    });
    renderPage(<Learnings title="Learnings" />, { session: agent, definition, path: '/?learning=l1' });
    expect(await screen.findByRole('group', { name: 'Subtitles in Brazilian Portuguese' })).toBeInTheDocument();
    const tracks = screen.getByLabelText('Video: Getting started').querySelectorAll('track');
    expect([...tracks].map((t) => t.getAttribute('srclang'))).toEqual(['en', 'pt-BR']);
    expect(tracks[0]).toHaveAttribute('src', `${SUBS}/en/file?v=3`);
  });

  it('says when they cannot be read', async () => {
    const learning = record({ title: 'Start', videoUrl: 'https://cdn.example.com/a.mp4', status: 'draft' }, { id: 'l1' });
    mockApi({ [`GET ${M('learning-topics')}`]: page([]), [T('learnings')]: rows([]), [`GET ${M('learnings')}/l1`]: learning, [`GET ${SUBS}`]: { status: 500, body: { error: 'Subtitles are down' } } });
    renderPage(<Learnings title="Learnings" />, { session: agent, definition, path: '/?learning=l1' });
    expect(await screen.findByText(/Subtitles are down/)).toBeInTheDocument();
  });

  it('shows what still needs a person', () => {
    render([track({ madeBy: 'speech', checked: false, cues: [{ start: 0, end: 9, text: 'Hi' }] }), track({ id: 's2', language: 'fr', madeBy: 'translation', checked: false, videoChanged: true })]);
    const en = screen.getByRole('group', { name: 'Subtitles in English' });
    expect(en).toHaveTextContent('1 line · Written from the video');
    expect(en).toHaveTextContent('The times are a guess.');
    const fr = screen.getByRole('group', { name: 'Subtitles in French' });
    expect(fr).toHaveTextContent('2 lines · Translated by AI');
    expect(fr).toHaveTextContent('The video was changed after these were made.');
    expect(within(fr).getByRole('button', { name: 'Check and change' })).toBeInTheDocument();
  });

  it('uploads a file, in place of the one that is there', async () => {
    const api = mockApi({ [`PUT ${SUBS}/en`]: { items: [] } });
    const changed = render([track()]);
    await press('Upload subtitles');
    const dialog = await screen.findByRole('dialog', { name: 'Upload subtitles' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Choose a language')).toBeInTheDocument();
    expect(within(dialog).getByText('Choose a .vtt or .srt file')).toBeInTheDocument();
    const input = within(dialog).getByLabelText('Subtitle file');
    // A file window closed without a choice changes nothing.
    fireEvent.change(input, { target: { files: [] } });
    await userEvent.upload(input, new File(['x'.repeat(200_001)], 'big.vtt', { type: 'text/vtt' }));
    expect(await within(dialog).findByText('Use a file of at most 200 KB')).toBeInTheDocument();
    await userEvent.upload(input, new File(['WEBVTT'], 'start.vtt', { type: 'text/vtt' }));
    expect(await within(dialog).findByText('start.vtt')).toBeInTheDocument();
    await pickLanguage(dialog, 'Language', 'English');
    expect(await within(dialog).findByText('The subtitles in this language are replaced.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(changed).toHaveBeenCalled());
    expect(api.to(`PUT ${SUBS}/en`)[0]!.body).toEqual({ file: 'WEBVTT', version: 3 });
  });

  it('shows what is wrong in a file', async () => {
    mockApi({ [`PUT ${SUBS}/fr`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { file: 'Line 3: it ends before it starts.' } } } });
    render([]);
    await press('Upload subtitles');
    const dialog = await screen.findByRole('dialog');
    await pickLanguage(dialog, 'Language', 'French');
    await userEvent.upload(within(dialog).getByLabelText('Subtitle file'), new File(['WEBVTT'], 'a.srt'));
    await within(dialog).findByText('a.srt');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect((await within(dialog).findAllByText('Line 3: it ends before it starts.')).length).toBeGreaterThan(0);
  });

  it('changes lines and puts them in order', async () => {
    const api = mockApi({ [`PUT ${SUBS}/en`]: { items: [] } });
    const changed = render([track()]);
    await press('Change');
    const dialog = await screen.findByRole('dialog', { name: 'Subtitles in English' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add a line' }));
    const [, , from] = within(dialog).getAllByLabelText('From');
    expect(from).toHaveValue('0:04');
    const [, , to] = within(dialog).getAllByLabelText('To');
    const [, , said] = within(dialog).getAllByLabelText('What is said');
    await userEvent.clear(to!);
    await userEvent.type(to!, '0:02');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('It ends before it starts')).toBeInTheDocument();
    expect(within(dialog).getByText('Write what is said')).toBeInTheDocument();
    await userEvent.clear(from!);
    await userEvent.type(from!, '0:01');
    await userEvent.type(said!, 'Wait');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(changed).toHaveBeenCalled());
    expect(api.to(`PUT ${SUBS}/en`)[0]!.body).toEqual({
      version: 3,
      cues: [{ start: 0, end: 1500, text: 'Open the app' }, { start: 1000, end: 2000, text: 'Wait' }, { start: 1500, end: 4000, text: 'Press Save' }],
    });
  });

  it('types a first track', async () => {
    const api = mockApi({ [`PUT ${SUBS}/de`]: { items: [] } });
    render([]);
    await press('Type subtitles');
    const dialog = await screen.findByRole('dialog', { name: 'Type subtitles' });
    await pickLanguage(dialog, 'Language', 'German');
    await userEvent.clear(within(dialog).getByLabelText('To'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add a line' }));
    expect(within(dialog).getAllByLabelText('From')[1]).toHaveValue('0:00');
    await userEvent.click(within(dialog).getAllByRole('button', { name: /^Remove/ })[1]!);
    await userEvent.type(within(dialog).getByLabelText('To'), '0:02');
    await userEvent.type(within(dialog).getByLabelText('What is said'), 'Hallo');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${SUBS}/de`)[0]?.body).toEqual({ cues: [{ start: 0, end: 2000, text: 'Hallo' }] }));
  });

  it('closes each form without a change', async () => {
    const changed = render([track()]);
    for (const name of ['Upload subtitles', 'Type subtitles', 'Translate']) {
      await press(name);
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(changed).not.toHaveBeenCalled();
  });

  it('keeps a long track in its file', () => {
    render([track({ cues: Array.from({ length: 201 }, (_, i) => ({ start: i, end: i + 1, text: 'a' })) })]);
    expect(screen.queryByRole('button', { name: 'Change' })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Download' })).toHaveAttribute('download', 'subtitles-en.vtt');
  });

  it('translates to a language nobody checked yet', async () => {
    const api = mockApi({ [`POST ${SUBS}/en/translate`]: { items: [] } });
    const changed = render([track(), track({ id: 's2', language: 'fr' }), track({ id: 's3', language: 'es', checked: false })]);
    await userEvent.click(within(screen.getByRole('group', { name: 'Subtitles in English' })).getByRole('button', { name: 'Translate' }));
    const dialog = await screen.findByRole('dialog', { name: 'Translate from English' });
    await userEvent.click(within(dialog).getByLabelText('To'));
    expect(await screen.findByRole('option', { name: 'Spanish' })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: 'French' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Spanish' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Translate' }));
    await waitFor(() => expect(changed).toHaveBeenCalled());
    expect(api.to(`POST ${SUBS}/en/translate`)[0]!.body).toEqual({ to: 'es' });
  });

  it('writes them from the video, and deletes them', async () => {
    const api = mockApi({ [`POST ${SUBS}/listen`]: { status: 422, body: { error: 'Nothing was said in this video.' } }, [`DELETE ${SUBS}/en`]: { items: [] } });
    const changed = render([track()], true);
    await press('Write them from the video');
    expect(await screen.findByText('Nothing was said in this video.')).toBeInTheDocument();
    expect(changed).not.toHaveBeenCalled();
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${SUBS}/en`)).toHaveLength(0);
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: /delete|confirm/i }));
    await waitFor(() => expect(changed).toHaveBeenCalled());
  });
});
