import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { agent, API, definition, lastQuery, M, page, rows, stubEvents, T } from './fixtures.ts';
import { chaptersOf, libraryPath, versionsOf } from './api.ts';
import { Learnings } from './Learnings.tsx';

const topic = record({ label: 'Basics', key: 'basics', active: true }, { id: 'tp1' });
const learning = record(
  { title: 'Getting started', topic: 'tp1', language: 'en', videoUrl: 'https://cdn.example.com/start.mp4', durationSec: 120, status: 'published', sortOrder: 0, views: 12, plays: 9, likes: 3, helpful: 2 },
  { id: 'l1', version: 7 },
);
const ONE = (id: string) => `GET ${M('learnings')}/${id}`;
const render = (path = '/o/acme') => renderPage(<Learnings title="Learnings" />, { definition, session: agent, path });
/** Opens the form of the learning in the address from its preview. */
const edit = async () => {
  await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
  return screen.findByRole('dialog', { name: 'Edit learning' });
};

describe('Learnings', () => {
  it('lists learnings with their topic and counts', async () => {
    mockApi({ [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: rows([learning]), [ONE('l1')]: learning, [`GET ${API}/learnings/l1/subtitles`]: { items: [], canListen: false } });
    render();
    expect(await screen.findByText('Getting started')).toBeInTheDocument();
    expect(screen.getAllByText('Basics').length).toBeGreaterThan(0);
    expect(screen.getByText('12')).toBeInTheDocument();
  });

  it('narrows the table by topic and status', async () => {
    const api = mockApi({ [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: rows([learning]) });
    render();
    await screen.findByText('Getting started');
    await userEvent.click(screen.getByLabelText('Topic'));
    await userEvent.click(await screen.findByRole('option', { name: 'Basics' }));
    await waitFor(() => expect(JSON.stringify(lastQuery(api, 'learnings'))).toContain('"tp1"'));
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(await screen.findByRole('option', { name: 'Draft' }));
    await waitFor(() => expect(JSON.stringify(lastQuery(api, 'learnings'))).toContain('"draft"'));
  });

  it('asks for a topic before the first learning', async () => {
    mockApi({ [`GET ${M('learning-topics')}`]: page([]), [T('learnings')]: rows([]) });
    render();
    expect(await screen.findByText('Add a topic under Learning topics first.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New learning' })).toBeDisabled();
    expect(screen.getByText('No learnings yet.')).toBeInTheDocument();
  });

  it('checks a new learning, then shows what the server refuses', async () => {
    const api = mockApi({
      [`GET ${M('learning-topics')}`]: page([topic]),
      [T('learnings')]: rows([]),
      [`POST ${API}/learnings`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { videoUrl: 'Video format not allowed (allowed: mp4)' } } },
    });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'New learning' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Video link'), 'http://x.test/a.mp4');
    await userEvent.type(within(dialog).getByLabelText('Length (seconds)'), '1000');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add learning' }));
    expect(await within(dialog).findByText('Give the learning a title')).toBeInTheDocument();
    expect(within(dialog).getByText('The video must be an https link')).toBeInTheDocument();
    expect(within(dialog).getByText('Use a whole number of seconds from 0 to 900')).toBeInTheDocument();
    expect(api.to(`POST ${API}/learnings`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Getting started');
    await userEvent.clear(within(dialog).getByLabelText('Video link'));
    await userEvent.type(within(dialog).getByLabelText('Video link'), 'https://cdn.example.com/start.avi');
    await userEvent.clear(within(dialog).getByLabelText('Length (seconds)'));
    await userEvent.type(within(dialog).getByLabelText('Length (seconds)'), '120');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add learning' }));
    expect(await within(dialog).findByText('Video format not allowed (allowed: mp4)')).toBeInTheDocument();
    expect(api.to(`POST ${API}/learnings`)[0]?.body).toEqual({
      title: 'Getting started', description: '', topic: 'tp1', language: 'en', videoUrl: 'https://cdn.example.com/start.avi', videoFile: '', durationSec: 120, status: 'draft', sortOrder: 0, thumbnail: null, audioVersions: [],
      audience: 'everyone', audienceEmails: [], audienceRoles: [], area: '', playlist: '', chapters: [],
    });
  }, 20000);

  it('saves a change with the version it was read at', async () => {
    const api = mockApi({
      [`GET ${M('learning-topics')}`]: page([topic]),
      [T('learnings')]: rows([learning]), [ONE('l1')]: learning, [`GET ${API}/learnings/l1/subtitles`]: { items: [], canListen: false },
      [`PUT ${API}/learnings/l1`]: { learning },
    });
    render('/o/acme?learning=l1');
    const dialog = await edit();
    await userEvent.clear(within(dialog).getByLabelText('Title'));
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Start here');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit learning' })).not.toBeInTheDocument());
    expect(await screen.findByRole('dialog', { name: 'Getting started' })).toBeInTheDocument();
    expect(api.to(`PUT ${API}/learnings/l1`)[0]?.body).toMatchObject({ title: 'Start here', topic: 'tp1', status: 'published', durationSec: 120, version: 7 });
  }, 20000);

  it('shows a learning with an unknown topic and language, no status and no counts, and edits it without topics', async () => {
    const bare = record({ title: 'Loose clip', topic: 'gone', language: 'fr' }, { id: 'l2', version: 1 });
    const api = mockApi({
      [`GET ${M('learning-topics')}`]: page([]),
      [T('learnings')]: rows([bare]), [ONE(bare.id)]: bare,
      [`PUT ${API}/learnings/l2`]: { learning: bare },
    });
    render();
    await userEvent.click(await screen.findByText('Loose clip'));
    const preview = within(await screen.findByRole('dialog', { name: 'Loose clip' }));
    expect(preview.getByText('0 seconds')).toBeInTheDocument();
    expect(preview.getAllByText('—')).toHaveLength(3); // topic, status and other languages
    expect(preview.getByText('fr')).toBeInTheDocument();
    const dialog = await edit();
    expect(within(dialog).getByLabelText('Length (seconds)')).toHaveValue(null);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Description and picture' }));
    expect(within(dialog).getByRole('button', { name: 'Upload' })).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Add the video link or send a video')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Edit learning' })).not.toBeInTheDocument();
    expect(api.to(`PUT ${API}/learnings/l2`)).toHaveLength(0);
  });

  it('defaults an untagged learning to the first topic and English, and keeps its thumbnail', async () => {
    const thumb = { id: 'f1', name: 'start.png', size: 10, mime: 'image/png' };
    const untagged = record({ title: 'Untagged', videoUrl: 'https://cdn.example.com/u.mp4', thumbnail: thumb }, { id: 'l3', version: 2 });
    const api = mockApi({
      [`GET ${M('learning-topics')}`]: page([topic]),
      [T('learnings')]: rows([untagged]), [ONE(untagged.id)]: untagged,
      [`PUT ${API}/learnings/l3`]: { learning: untagged },
    });
    render('/o/acme?learning=l3');
    const dialog = await edit();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Description and picture' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Placement' }));
    expect(within(dialog).getByText('start.png')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Replace' })).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Order'), { target: { value: '' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`PUT ${API}/learnings/l3`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/learnings/l3`)[0]?.body).toMatchObject({ topic: 'tp1', language: 'en', status: 'draft', sortOrder: 0, durationSec: 0, thumbnail: thumb, version: 2 });
  });

  it('shows when the learnings cannot be loaded', async () => {
    mockApi({ [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: { status: 500, body: { error: 'Learnings are down' } } });
    render();
    expect(await screen.findByText('Learnings are down')).toBeInTheDocument();
  });
});

describe('One learning', () => {
  const STATUS = `POST ${API}/learnings/l1/status`;
  const DELETE = `DELETE ${API}/learnings/l1`;
  const full = { ...learning, values: { ...learning.values, description: 'Two minutes to start.', thumbnail: { id: 'f1', name: 'start.png', size: 10, mime: 'image/png' } } };
  const routes = { [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: rows([full]), [ONE('l1')]: full, [`GET ${API}/learnings/l1/subtitles`]: { items: [], canListen: false } };
  const open = async () => {
    render('/o/acme?learning=l1');
    return within(await screen.findByRole('dialog', { name: 'Getting started' }));
  };

  it('plays in the page, and says when its link does not', async () => {
    mockApi(routes);
    const dialog = await open();
    const video = dialog.getByLabelText('Video: Getting started');
    expect(video).toHaveAttribute('src', 'https://cdn.example.com/start.mp4');
    expect(video.getAttribute('poster')).toContain('f1');
    expect(dialog.getByText('Two minutes to start.')).toBeInTheDocument();
    expect(dialog.getByText('120 seconds')).toBeInTheDocument();
    expect(dialog.getByText('Basics')).toBeInTheDocument();
    fireEvent.error(video);
    expect(dialog.getByText(/This video does not play here/)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows the comments it has', async () => {
    const talked = { ...full, values: { ...full.values, comments: 1 } };
    mockApi({ ...routes, [ONE('l1')]: talked, [`GET ${API}/learnings/l1/comments`]: { items: [{ id: 'c1', author: 'Asha', text: 'Clear, thanks', at: '2026-12-10T10:00:00Z' }] } });
    const dialog = await open();
    expect(await dialog.findByText('Clear, thanks')).toBeInTheDocument();
  });

  it('goes back to draft and out again, or says why not', async () => {
    const api = mockApi({ ...routes, [STATUS]: { learning: { ...full, values: { ...full.values, status: 'draft' } } } });
    const dialog = await open();
    await userEvent.click(dialog.getByRole('button', { name: 'Take back to draft' }));
    expect(await dialog.findByRole('button', { name: 'Publish' })).toBeInTheDocument();
    api.set(STATUS, { status: 422, body: { error: 'Add a thumbnail first' } });
    await userEvent.click(dialog.getByRole('button', { name: 'Publish' }));
    expect(await dialog.findByText('Add a thumbnail first')).toBeInTheDocument();
    expect(api.to(STATUS).map((c) => c.body)).toEqual([{ status: 'draft' }, { status: 'published' }]);
    expect(api.to(T('learnings')).length).toBeGreaterThan(1);
  });

  it('gives its link to share', async () => {
    mockApi(routes);
    const dialog = await open();
    const writeText = vi.fn(async () => undefined);
    vi.stubGlobal('navigator', Object.create(navigator, { clipboard: { value: { writeText } } }));
    fireEvent.click(dialog.getByRole('button', { name: 'Copy video link' }));
    expect(await screen.findByText('The video link is copied.')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith('https://cdn.example.com/start.mp4');
    vi.unstubAllGlobals();
  });

  it('is deleted once it is sure', async () => {
    const api = mockApi({ ...routes, [DELETE]: { status: 204 } });
    const dialog = await open();
    const answer = async (button: string) => {
      await userEvent.click(dialog.getByRole('button', { name: 'Delete' }));
      const ask = within(await screen.findByRole('dialog', { name: 'Delete “Getting started”?' }));
      await userEvent.click(ask.getByRole('button', { name: button }));
    };
    await answer('Cancel');
    await screen.findByRole('dialog', { name: 'Getting started' });
    expect(api.to(DELETE)).toHaveLength(0);
    await answer('Delete');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(DELETE)).toHaveLength(1);
  });

  it('shows when it cannot be loaded, and closes', async () => {
    mockApi({ ...routes, [ONE('l1')]: { status: 404, body: { error: 'This learning is gone' } } });
    render('/o/acme?learning=l1');
    const dialog = within(await screen.findByRole('dialog', { name: 'Learning' }));
    expect(await dialog.findByText('This learning is gone')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps the table up to date by itself', async () => {
    const send = stubEvents();
    const api = mockApi({ ...routes, [T('learnings')]: rows([]) });
    render();
    expect(await screen.findByText('No learnings yet.')).toBeInTheDocument();
    api.set(T('learnings'), rows([full]));
    send('record', { module: 'learnings', id: 'l1', action: 'created' });
    expect(await screen.findByText('Getting started')).toBeInTheDocument();
    vi.unstubAllGlobals();
  });
});

describe('Other languages', () => {
  const at = `${API}/learnings/video`;
  const heard = { ...learning, values: { ...learning.values, audioVersions: JSON.stringify([
    { language: 'hi', url: 'https://cdn.example.com/hi.mp3', file: null, mime: null, durationSec: 121, kind: 'audio' },
    { language: 'other', url: '', file: 'k2', mime: 'video/mp4', durationSec: 120, kind: 'video' },
  ]) } };
  const routes = {
    [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: rows([heard]), [ONE('l1')]: heard, [`GET ${API}/learnings/l1/subtitles`]: { items: [], canListen: false },
    [`PUT ${API}/learnings/l1`]: { learning: heard }, [`POST ${API}/learnings`]: { learning: heard },
    [`POST ${at}`]: { upload: 'u1', partBytes: 8 }, [`POST ${at}/u1/0`]: {},
    [`POST ${at}/u1/done`]: { video: { id: 'u1', name: 'hindi.mp4', mime: 'video/mp4', size: 8 }, durationSec: 119, width: null, height: null, vertical: null },
  };

  it('reads only a list of them', () => {
    expect(versionsOf('not json')).toEqual([]);
    expect(versionsOf('{}')).toEqual([]);
    expect(versionsOf(null)).toEqual([]);
  });

  it('lists them and switches the player between them', async () => {
    mockApi(routes);
    render('/o/acme?learning=l1');
    const dialog = within(await screen.findByRole('dialog', { name: 'Getting started' }));
    expect(dialog.getByText('Hindi (sound), Other (video)')).toBeInTheDocument();
    const video = dialog.getByLabelText('Video: Getting started');
    await userEvent.click(dialog.getByRole('button', { name: 'Other' }));
    expect(video).toHaveAttribute('src', `${API}/learnings/l1/video/other`);
    await userEvent.click(dialog.getByRole('button', { name: 'Hindi' }));
    expect(video).toHaveAttribute('src', 'https://cdn.example.com/start.mp4');
    expect(dialog.getByLabelText('Sound: Hindi')).toHaveAttribute('src', 'https://cdn.example.com/hi.mp3');
  });

  it('are changed in the form, with a link or a sent video', async () => {
    const api = mockApi(routes);
    render('/o/acme?learning=l1');
    const dialog = within(await edit());
    await userEvent.click(dialog.getByRole('button', { name: 'Chapters and languages' }));
    const rows = () => dialog.getByRole('group', { name: 'Other languages' });
    expect(within(rows()).getByText(/Video from your device: 120 seconds/)).toBeInTheDocument();
    expect(within(rows()).getByDisplayValue('https://cdn.example.com/hi.mp3')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Add a language' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Pick a language')).toBeInTheDocument();
    expect(dialog.getByText('Add the link or send a video')).toBeInTheDocument();
    await userEvent.upload(dialog.getByLabelText('Video file for language 3'), new File(['abcdefgh'], 'hindi.mp4', { type: 'video/mp4' }));
    expect(await dialog.findByText(/hindi\.mp4: 119 seconds/)).toBeInTheDocument();
    // Only the languages other than the video's own are offered.
    const pickers = dialog.getAllByLabelText('Spoken in');
    await userEvent.click(pickers[2]!);
    expect(screen.queryByRole('option', { name: 'English' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Hindi' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`PUT ${API}/learnings/l1`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/learnings/l1`)[0]?.body).toMatchObject({ audioVersions: [
      { language: 'hi', url: 'https://cdn.example.com/hi.mp3', file: '', durationSec: 121 },
      { language: 'other', url: '', file: 'k2', durationSec: 120 },
      { language: 'hi', url: '', file: 'u1', durationSec: 119 },
    ] });
  }, 30000);

  it('may not be the video\'s own language, and shows what the server refuses', async () => {
    const api = mockApi({ ...routes, [`PUT ${API}/learnings/l1`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { 'audioVersions.0.url': 'Format not allowed (allowed: mp4)' } } } });
    render('/o/acme?learning=l1');
    const dialog = within(await edit());
    await userEvent.click(dialog.getByLabelText('Language'));
    await userEvent.click(screen.getByRole('option', { name: 'Hindi' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Pick a language other than the video\'s')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/learnings/l1`)).toHaveLength(0);
    await userEvent.click(dialog.getByLabelText('Language'));
    await userEvent.click(screen.getByRole('option', { name: 'English' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Format not allowed (allowed: mp4)')).toBeInTheDocument();
  }, 30000);
});

describe('Who may watch, where it belongs and chapters', () => {
  const listed = record({ title: 'Start here', area: 'support', sortOrder: 0, active: true }, { id: 'p1' });
  const chaptersJson = JSON.stringify([{ startSec: 65, title: 'Sign in' }, { startSec: 0, title: 'Welcome' }]);
  const routes = (values: Record<string, unknown>) => {
    const one = { ...learning, values: { ...learning.values, ...values } };
    return {
      [`GET ${M('learning-topics')}`]: page([topic]), [`GET ${M('learning-playlists')}`]: page([listed]),
      [T('learnings')]: rows([one]), [ONE('l1')]: one, [`GET ${API}/learnings/l1/subtitles`]: { items: [], canListen: false },
      [`PUT ${API}/learnings/l1`]: { learning: one }, [`POST ${API}/learnings`]: { learning: one },
    };
  };
  const preview = async (values: Record<string, unknown>) => {
    mockApi(routes(values));
    render('/o/acme?learning=l1');
    return within(await screen.findByRole('dialog', { name: 'Getting started' }));
  };

  it('shows a chosen audience, its area, playlist and chapters in the preview', async () => {
    const dialog = await preview({ audience: 'chosen', audienceEmails: ['zed@acme.com'], audienceRoles: ['member', 'boss'], area: 'finance', playlist: 'p1', chapters: chaptersJson });
    expect(dialog.getByText('Chosen: zed@acme.com, Members, boss')).toBeInTheDocument();
    expect(dialog.getByText('Finance')).toBeInTheDocument();
    expect(dialog.getAllByText('Start here').length).toBeGreaterThan(0);
    expect(dialog.getByText('2 chapters')).toBeInTheDocument();
    expect(dialog.getByRole('navigation', { name: 'Chapters' })).toHaveTextContent('Welcome');
  });

  it('shows staff only, no area, no playlist and one chapter', async () => {
    const dialog = await preview({ audience: 'staff', chapters: JSON.stringify([{ startSec: 3, title: 'Only' }]) });
    expect(dialog.getByText('Staff')).toBeInTheDocument();
    expect(dialog.getByText('No area')).toBeInTheDocument();
    expect(dialog.getByText('No playlist')).toBeInTheDocument();
    expect(dialog.getByText('1 chapter')).toBeInTheDocument();
  });

  it('treats a learning from before the audience as for everyone, and a chosen one with nobody as empty', async () => {
    const dialog = await preview({});
    expect(dialog.getByText('Everyone')).toBeInTheDocument();
    expect(dialog.getByText('No chapters')).toBeInTheDocument();
    expect(dialog.queryByRole('navigation', { name: 'Chapters' })).not.toBeInTheDocument();
  });

  it('shows a chosen audience that names nobody', async () => {
    const dialog = await preview({ audience: 'chosen' });
    expect(dialog.getByText('Chosen:')).toBeInTheDocument();
  });

  it('adds a learning for chosen people, with an area, a playlist and chapters', async () => {
    const api = mockApi(routes({}));
    api.set(T('learnings'), rows([]));
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'New learning' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'New learning' }));
    await userEvent.type(dialog.getByLabelText('Title'), 'Month end');
    await userEvent.type(dialog.getByLabelText('Video link'), 'https://cdn.example.com/month.mp4');
    await userEvent.type(dialog.getByLabelText('Length (seconds)'), '300');
    await userEvent.click(dialog.getByRole('button', { name: 'Audience' }));
    expect(dialog.queryByLabelText('People (email addresses)')).not.toBeInTheDocument();
    await userEvent.click(dialog.getByLabelText('Who may watch'));
    await userEvent.click(await screen.findByRole('option', { name: 'Chosen people and roles' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Add learning' }));
    expect(await dialog.findByText('Choose at least one person or role')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText('People (email addresses)'), 'zed@acme.com{Enter}');
    await userEvent.click(dialog.getByLabelText('Members'));
    await userEvent.click(dialog.getByRole('button', { name: 'Placement' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Chapters and languages' }));
    await userEvent.click(dialog.getByLabelText('Area'));
    await userEvent.click(await screen.findByRole('option', { name: 'Finance' }));
    await userEvent.click(dialog.getByLabelText('Playlist'));
    await userEvent.click(await screen.findByRole('option', { name: 'Start here' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Add a chapter' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Add a chapter' }));
    const times = dialog.getAllByLabelText('Starts at');
    const names = dialog.getAllByLabelText('Chapter title');
    await userEvent.type(times[0]!, 'abc');
    await userEvent.type(names[0]!, 'Next');
    await userEvent.type(times[1]!, 'abc');
    await userEvent.click(dialog.getByRole('button', { name: 'Add learning' }));
    expect(await dialog.findAllByText('Write it like 1:05')).toHaveLength(2);
    expect(dialog.getByText('Name the chapter')).toBeInTheDocument();
    await userEvent.clear(times[0]!);
    await userEvent.type(times[0]!, '1:05');
    await userEvent.clear(times[1]!);
    await userEvent.type(times[1]!, '1:05');
    await userEvent.type(names[1]!, 'More');
    await userEvent.click(dialog.getByRole('button', { name: 'Add learning' }));
    expect(await dialog.findByText('Another chapter starts at this time')).toBeInTheDocument();
    await userEvent.clear(times[1]!);
    await userEvent.type(times[1]!, '2:00');
    await userEvent.click(dialog.getByRole('button', { name: 'Add learning' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/learnings`)).toHaveLength(1));
    expect(api.to(`POST ${API}/learnings`)[0]?.body).toMatchObject({
      audience: 'chosen', audienceEmails: ['zed@acme.com'], audienceRoles: ['member'], area: 'finance', playlist: 'p1',
      chapters: [{ startSec: 65, title: 'Next' }, { startSec: 120, title: 'More' }],
    });
  }, 60000);

  it('keeps the chapters and chosen people of a learning in its form, and drops the people when it is for everyone', async () => {
    const api = mockApi(routes({ audience: 'chosen', audienceEmails: ['zed@acme.com'], audienceRoles: ['admin'], area: 'finance', playlist: 'p1', chapters: chaptersJson }));
    render('/o/acme?learning=l1');
    const dialog = within(await edit());
    await userEvent.click(dialog.getByRole('button', { name: 'Audience' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Chapters and languages' }));
    expect(dialog.getByText('zed@acme.com')).toBeInTheDocument();
    expect(dialog.getByLabelText('Admins')).toBeChecked();
    expect(dialog.getByDisplayValue('Welcome')).toBeInTheDocument();
    expect(dialog.getByDisplayValue('1:05')).toBeInTheDocument();
    await userEvent.click(dialog.getByLabelText('Who may watch'));
    await userEvent.click(await screen.findByRole('option', { name: 'Everyone' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`PUT ${API}/learnings/l1`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/learnings/l1`)[0]?.body).toMatchObject({
      audience: 'everyone', audienceEmails: [], audienceRoles: [], area: 'finance', playlist: 'p1',
      chapters: [{ startSec: 0, title: 'Welcome' }, { startSec: 65, title: 'Sign in' }],
    });
  }, 30000);

  it('reads only a list of chapters', () => {
    expect(chaptersOf('not json')).toEqual([]);
    expect(chaptersOf('{}')).toEqual([]);
    expect(chaptersOf(null)).toEqual([]);
    expect(chaptersOf(chaptersJson)).toEqual([{ startSec: 0, title: 'Welcome' }, { startSec: 65, title: 'Sign in' }]);
  });
});

describe('The address of the library', () => {
  it('names only what narrows it', () => {
    const none = { q: '', topic: '', area: '', playlist: '', language: '', show: '', page: 1 };
    expect(libraryPath('acme', none)).toBe(`${API}/learn`);
    expect(libraryPath('acme', { ...none, q: 'a b', show: 'done', page: 2 })).toBe(`${API}/learn?q=a+b&show=done&page=2`);
  });
});
