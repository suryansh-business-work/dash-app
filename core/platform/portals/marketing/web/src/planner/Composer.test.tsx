import { Form, formatDateTime, useSchemaForm } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, owner } from '../fixtures.ts';
import { composeSchema } from '../schemas.ts';
import type { Planner } from './api.ts';
import { Composer, Shown, type Start } from './Composer.tsx';
import { choose, planner, post } from './fixtures.ts';
import { AiLabel, NetworkSettings, settingsOf } from './PostSettings.tsx';

// Long dialog flows: room for a slow machine running every test file at once.
vi.setConfig({ testTimeout: 60_000 });

const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const base = {
  [`GET ${API}/m/campaigns`]: page([record({ name: 'Spring' }, { id: 'c1' })]),
  [`GET ${API}/planner/times`]: { times: ['2999-01-04T04:00:00.000Z'] },
  [`POST ${API}/planner/posts`]: { posts: [] },
};
const open = (start: Start = {}, p: Planner = planner) => {
  const done = vi.fn();
  const close = vi.fn();
  renderPage(<Composer planner={p} start={start} onClose={close} onDone={done} />, { definition, session: owner });
  return { done, close };
};
const button = (name: string | RegExp) => screen.getByRole('button', { name });

describe('Composer', () => {
  it('writes one post for two networks, with own words, hashtags, labels and a planned time', async () => {
    const api = mockApi(base);
    const { done } = open({ title: 'Opening' });
    await userEvent.click(button('More options'));
    expect(screen.getByLabelText('Title')).toHaveValue('Opening');
    expect(screen.queryByRole('heading', { name: 'X' })).toBeNull();
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'LinkedIn' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Instagram: Acme shop' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'LinkedIn' }));
    expect(screen.getAllByText('Nothing written yet.')).toHaveLength(2);
    await userEvent.type(screen.getByLabelText('Text'), 'We are open from today on');
    expect(screen.getByText('Before it can go out: 5 characters too many.')).toBeInTheDocument();
    await userEvent.click(button('Brand'));
    expect(screen.getByLabelText('Text')).toHaveValue('We are open from today on\n\n#acme #new');
    await userEvent.type(screen.getByLabelText('Own text for X'), 'Open now');
    expect(screen.getByText('8 of 20')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Link'), 'https://acme.example');
    expect(screen.queryByLabelText('What the picture shows')).toBeNull();
    await userEvent.type(screen.getByLabelText('Image or video address'), 'https://cdn.example/a.jpg');
    await userEvent.type(screen.getByLabelText('What the picture shows'), 'The shop');
    await userEvent.type(screen.getByLabelText('Made together with (Instagram)'), 'ben.k{Enter}');
    expect(screen.getAllByRole('link', { name: 'Open the picture or video' })).toHaveLength(2);
    await choose('Campaign', 'Spring');
    await userEvent.type(screen.getByLabelText('Labels'), 'launch{Enter}');
    await choose('What happens next', 'Schedule it');
    await userEvent.click(await screen.findByRole('button', { name: formatDateTime('2999-01-04T04:00:00.000Z') }, { timeout: 12_000 }));
    await userEvent.click(button('Create post'));
    await waitFor(() => expect(done).toHaveBeenCalled());
    expect(api.to(`POST ${API}/planner/posts`)[0]?.body).toEqual({
      title: 'Opening', text: 'We are open from today on\n\n#acme #new', captions: { x: 'Open now' }, targets: [{ network: 'instagram', account: 'a1' }, { network: 'x', account: '' }],
      media_url: 'https://cdn.example/a.jpg', media_urls: [], formats: {}, first_comment: '', alt_text: 'The shop', collaborators: ['ben.k'], link: 'https://acme.example', campaign: 'c1', labels: ['launch'], action: 'schedule', at: '2999-01-04T04:00:00.000Z', settings: settingsOf({}),
    });
  });

  it('has a saved post checked by itself when the settings say so', async () => {
    const check = `POST ${API}/planner/check`;
    const api = mockApi({ ...base, [`POST ${API}/planner/posts`]: { posts: [{ id: 'n1' }] }, [check]: { status: 500, body: { error: 'AI is away' } } });
    const auto = { ...planner, settings: { ...planner.settings, autoCheck: true } };
    const checked = vi.fn();
    const write = async (text: string, onChecked?: () => void) => {
      const shown = renderPage(<Composer planner={auto} start={{ title: 'Opening', text }} onClose={vi.fn()} onDone={() => shown.unmount()} onChecked={onChecked} />, { definition, session: owner });
      await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
      await userEvent.click(button('Create post'));
      await waitFor(() => expect(screen.queryByLabelText('Title')).toBeNull());
    };
    await write('');
    expect(api.to(check)).toHaveLength(0);
    await write('Open now');
    expect(api.to(check)[0]?.body).toEqual({ ids: ['n1'] });
    api.set(check, { done: 0, failed: 1, results: [{ id: 'n1', ok: false, message: 'AI is off' }] });
    await write('Open now', checked);
    await waitFor(() => expect(checked).toHaveBeenCalledTimes(1));
    api.set(check, { done: 1, failed: 0, results: [] });
    await write('Open now');
    await waitFor(() => expect(api.to(check)).toHaveLength(3));
  });

  it('takes a format for each network, several pictures and a first comment', async () => {
    const api = mockApi(base);
    const { done } = open({ title: 'Tour', text: 'Look' });
    await userEvent.click(button('More pictures and videos'));
    await userEvent.click(button('More options'));
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Instagram: Acme shop' }));
    await userEvent.type(screen.getByLabelText('Image or video address'), 'https://cdn.example/a.mp4');
    expect(screen.getByLabelText('Format on Instagram')).toHaveTextContent('By itself: Post');
    await userEvent.type(screen.getByLabelText('More images and videos'), 'https://cdn.example/b.jpg{Enter}https://cdn.example/c.jpg');
    expect(screen.getByLabelText('Format on Instagram')).toHaveTextContent('By itself: Carousel');
    expect(screen.getAllByRole('link', { name: 'Open picture or video 2' })).toHaveLength(2);
    await userEvent.type(screen.getByLabelText('First comment'), 'Book now');
    expect(screen.getAllByText('First comment: Book now')).toHaveLength(2);
    await choose('Format on Instagram', 'Story');
    expect(screen.getByText('Before it can go out: only one picture or video.')).toBeInTheDocument();
    expect(screen.getByText('Instagram takes this without the first comment.')).toBeInTheDocument();
    await choose('Format on Instagram', 'Carousel');
    await userEvent.click(button('Create post'));
    await waitFor(() => expect(done).toHaveBeenCalled());
    expect(api.to(`POST ${API}/planner/posts`)[0]?.body).toMatchObject({
      media_url: 'https://cdn.example/a.mp4', media_urls: ['https://cdn.example/b.jpg', 'https://cdn.example/c.jpg'], formats: { instagram: 'carousel' }, first_comment: 'Book now',
    });
    await userEvent.click(button('Take them all off'));
    expect(screen.getByLabelText('More images and videos')).toHaveValue('');
  });

  it('offers the settings of the picked networks and sends them', async () => {
    const api = mockApi(base);
    const { done } = open({ title: 'Launch', text: 'Look' });
    await userEvent.click(button('More options'));
    expect(screen.queryByRole('checkbox', { name: 'Made with AI (AI label)' })).toBeNull();
    await userEvent.click(screen.getByRole('checkbox', { name: 'LinkedIn' }));
    expect(screen.queryByRole('checkbox', { name: 'Made with AI (AI label)' })).toBeNull();
    await choose('Who sees it on LinkedIn', 'Connections only');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Nobody can repost it (LinkedIn)' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Made with AI (AI label)' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Paid promotion (X and YouTube)' }));
    await choose('Who can reply (Threads and X)', 'Accounts you follow');
    await userEvent.click(button('Create post'));
    await waitFor(() => expect(done).toHaveBeenCalled());
    expect(api.to(`POST ${API}/planner/posts`)[0]?.body).toMatchObject({
      settings: { aiGenerated: true, paidPartnership: true, whoCanReply: 'following', linkedinVisibility: 'connections', noReshare: true },
    });
  });

  it('shows what the server found, under its field', async () => {
    const fields = { title: 'Give it a title', targets: 'Pick one or more networks', labels: 'Too many', at: 'Pick a time', action: 'Pick one', 'x.mediaUrl': 'X needs a picture', 'linkedin.format': 'LinkedIn takes no reel', 'instagram.collaborators': 'Name up to 3 accounts', 'instagram.altText': 'Describe it shorter' };
    mockApi({ ...base, [`POST ${API}/planner/posts`]: { status: 422, body: { error: 'Check the fields', fields } } });
    open({}, { ...planner, settings: { ...planner.settings, times: [], hashtagGroups: [] }, best: [] });
    expect(screen.queryByRole('group', { name: 'Times to pick' })).toBeNull();
    expect(screen.queryByRole('group', { name: 'Hashtag groups' })).toBeNull();
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'LinkedIn' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Instagram: Acme shop' }));
    await userEvent.type(screen.getByLabelText('Image or video address'), 'https://cdn.example/a.jpg');
    await userEvent.click(button('Create post'));
    for (const text of Object.values(fields)) expect(await screen.findByText(text)).toBeInTheDocument();
  });

  it('sends a member\'s post for approval, and has no time for one that goes out now', async () => {
    mockApi(base);
    open({}, { ...planner, manager: false, settings: { ...planner.settings, approvalRequired: true } });
    expect(screen.getByText('Posts need approval here.')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('What happens next'));
    expect(await screen.findByRole('option', { name: 'Send it for approval' })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: 'Publish it now' })).toBeNull();
  });

  it('publishes now without a time', async () => {
    const api = mockApi({ ...base, [`GET ${API}/m/campaigns`]: { status: 500, body: { error: 'No campaigns now' } } });
    const { done } = open({ text: 'Hi' });
    expect(await screen.findByText('No campaigns now')).toBeInTheDocument();
    await userEvent.click(button('Create post'));
    expect(await screen.findByText('Pick where it goes')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await choose('What happens next', 'Publish it now');
    expect(screen.queryByLabelText('Day and time')).toBeNull();
    expect(screen.queryByRole('group', { name: 'Times to pick' })).toBeNull();
    await userEvent.click(button('Create post'));
    await waitFor(() => expect(done).toHaveBeenCalled());
    expect(api.to(`POST ${API}/planner/posts`)[0]?.body).toMatchObject({ action: 'now', at: '' });
  });

  it('changes one post: one network, and its status stays', async () => {
    const api = mockApi({ ...base, [`PUT ${API}/planner/posts/p1`]: { post: {} } });
    const { done } = open({ post: post('p1', { title: 'Launch', text: 'Open', network: 'instagram', account: 'gone', status: 'scheduled', scheduledAt: '2999-01-04T04:00:00Z' }), text: 'Better words' });
    expect(screen.getByLabelText('Text')).toHaveValue('Better words');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Instagram: unnamed account' }));
    expect(screen.getByRole('checkbox', { name: 'Instagram: Acme shop' })).not.toBeChecked();
    fireEvent.change(screen.getByLabelText('Day and time'), { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Tuesday 18:00' }));
    expect((screen.getByLabelText('Day and time') as HTMLInputElement).value).not.toBe('');
    fireEvent.change(screen.getByLabelText('Day and time'), { target: { value: '2999-02-01T10:00' } });
    await userEvent.click(button('Save post'));
    await waitFor(() => expect(done).toHaveBeenCalled());
    expect(api.to(`PUT ${API}/planner/posts/p1`)[0]?.body).toMatchObject({ title: 'Launch', targets: [{ network: 'instagram', account: 'a2' }], action: '', at: new Date('2999-02-01T10:00').toISOString() });
  });

  it('opens a post with nothing in it', () => {
    mockApi(base);
    open({ post: post('p1', { network: null }) });
    expect(screen.getByLabelText('Title')).toHaveValue('');
    expect(screen.getAllByRole('checkbox').every((c) => !(c as HTMLInputElement).checked)).toBe(true);
  });

  it('writes captions with the AI, and says when it cannot', async () => {
    let answer: unknown = { status: 409, body: { error: 'AI is off' } };
    const api = mockApi({ ...base, [`POST ${API}/planner/captions`]: () => answer });
    open({ brief: 'We open' });
    expect(button('Write captions with AI')).toBeDisabled();
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await userEvent.click(button('Write captions with AI'));
    expect(await screen.findByText('AI is off')).toBeInTheDocument();
    answer = { captions: [{ network: 'x', text: 'Open today', hashtags: ['new'] }] };
    await userEvent.type(screen.getByLabelText('What is the post about?'), ' today');
    await userEvent.click(button('Write captions with AI'));
    await waitFor(() => expect(screen.getByLabelText('Own text for X')).toHaveValue('Open today\n\n#new'));
    expect(screen.getByLabelText('Text')).toHaveValue('Open today\n\n#new');
    await userEvent.type(screen.getByLabelText('Text'), '!');
    await userEvent.click(button('Write captions with AI'));
    await waitFor(() => expect(api.to(`POST ${API}/planner/captions`)).toHaveLength(3));
    expect(screen.getByLabelText('Text')).toHaveValue('Open today\n\n#new!');
    expect(api.to(`POST ${API}/planner/captions`)[1]?.body).toEqual({ brief: 'We open today', networks: ['x'] });
  });

  it('takes a picture from the library and takes it off again', async () => {
    const url = `${window.location.origin}/api/p/acme/media/m1/sig/shop.png`;
    mockApi({
      ...base,
      [`GET ${API}/m/media`]: page([
        record({ name: 'Shop', altText: 'Our door', file: { id: 'f1', mime: 'image/png' } as never }, { id: 'm1' }), record({ name: 'Terms', file: { id: 'f2', mime: 'application/pdf' } as never }, { id: 'm2' }), record({ name: 'Empty', file: null }, { id: 'm3' }),
      ]),
      [`POST ${API}/media/m1/address`]: { url },
    });
    open();
    await userEvent.click(screen.getByRole('checkbox', { name: 'X' }));
    await userEvent.click(button('Pick from the media library'));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Media library' })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Media library' })).toBeNull());
    await userEvent.click(button('Pick from the media library'));
    expect(await screen.findByText('Shop')).toBeInTheDocument();
    expect(screen.queryByText('Terms')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Use' }));
    await waitFor(() => expect(screen.getByLabelText('Image or video address')).toHaveValue(url));
    const shown = await screen.findByRole('img', { name: 'The post\'s picture' });
    expect(shown).toHaveAttribute('src', url);
    fireEvent.load(shown);
    // What the library says about it comes along, unless something is written already.
    expect(screen.getByLabelText('What the picture shows')).toHaveValue('Our door');
    await userEvent.clear(screen.getByLabelText('What the picture shows'));
    await userEvent.type(screen.getByLabelText('What the picture shows'), 'Mine');
    await userEvent.click(button('Pick from the media library'));
    await userEvent.click(await screen.findByRole('button', { name: 'Use' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Media library' })).toBeNull());
    expect(screen.getByLabelText('What the picture shows')).toHaveValue('Mine');
    await userEvent.click(button('Take it off'));
    expect(screen.getByLabelText('Image or video address')).toHaveValue('');
    await userEvent.click(button('Pick from the media library'));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Media library' })).toBeNull());
    fireEvent.change(screen.getByLabelText('More images and videos'), { target: { value: 'https://cdn.example/a.jpg\n' } });
    await userEvent.click(button('More pictures and videos'));
    await userEvent.click(button('Add one from the media library'));
    await userEvent.click(await screen.findByRole('button', { name: 'Use' }));
    await waitFor(() => expect(screen.getByLabelText('More images and videos')).toHaveValue(`https://cdn.example/a.jpg\n${url}`));
    expect(await screen.findByRole('img', { name: 'Picture or video 2' })).toHaveAttribute('src', url);
  });

  it('takes a video of the Uploads library', async () => {
    const url = 'https://uploads.example/api/o/acme/library/files/v1/content';
    const path = `GET ${API}/reels/library`;
    const api = mockApi({ ...base, [path]: { status: 500, body: { error: 'Videos are away' } } });
    open();
    await userEvent.click(button('Pick a video from Uploads'));
    expect(await screen.findByText('Videos are away')).toBeInTheDocument();
    api.set(path, { items: [], total: 0, page: 1, pageSize: 48, told: false });
    await userEvent.click(button('Try again'));
    expect(await screen.findByText(/^No videos yet/)).toBeInTheDocument();
    await userEvent.click(button('Close'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Videos in Uploads' })).toBeNull());
    api.set(path, { items: [{ id: 'v1', width: 1080, height: 1920, size: 1, source: { kind: 'upload', url, name: 'Pizza.mp4', mime: 'video/mp4', thumb: '', ms: 0 } }], total: 1, page: 1, pageSize: 48, told: true });
    await userEvent.click(button('Pick a video from Uploads'));
    await userEvent.click(await screen.findByRole('button', { name: 'Pizza.mp4' }));
    await waitFor(() => expect(screen.getByLabelText('Image or video address')).toHaveValue(url));
  });

  it('links to the Uploads portal for people who have it', () => {
    mockApi(base);
    const apps = [{ id: 'uploads', name: 'Uploads', group: 'Tools', summary: '', url: 'https://uploads.example' }];
    renderPage(<Composer planner={planner} start={{}} onClose={vi.fn()} onDone={vi.fn()} />, { definition, session: { ...owner, apps } });
    expect(screen.getByRole('link', { name: 'Upload a video' })).toHaveAttribute('href', 'https://uploads.example/o/acme');
  });

  it('says when a picture does not fit the network', () => {
    const show = (check?: (w: number, h: number) => string | null) => renderPage(<Shown address={`${window.location.origin}/a.png`} check={check} />);
    const first = show((w, h) => (w === h ? null : `${w} by ${h} is too wide`));
    const img = screen.getByRole('img');
    const load = (w: number, h: number, on = img) => {
      Object.defineProperty(on, 'naturalWidth', { value: w, configurable: true });
      Object.defineProperty(on, 'naturalHeight', { value: h, configurable: true });
      fireEvent.load(on);
    };
    load(900, 300);
    expect(screen.getByText('900 by 300 is too wide')).toBeInTheDocument();
    load(900, 900);
    expect(screen.queryByText(/too wide/)).toBeNull();
    first.unmount();
    show();
    load(900, 300, screen.getByRole('img'));
    expect(screen.queryByText(/too wide/)).toBeNull();
  });

  it('shows nothing for a post without a picture', () => {
    const { container } = renderPage(<Shown address="" />);
    expect(container.querySelector('img, a')).toBeNull();
  });
});

describe('PostSettings', () => {
  it('reads what a post was set to, and shows what Threads and YouTube take', async () => {
    const kept = { aiGenerated: true, topic: 'Cars', videoTags: ['ev'], youtubeVisibility: 'unlisted', spoiler: 'yes' };
    expect(settingsOf(kept)).toMatchObject({ aiGenerated: true, topic: 'Cars', videoTags: ['ev'], youtubeVisibility: 'unlisted', spoiler: false, whoCanReply: '' });
    mockApi(base);
    const Fields = () => {
      const form = useSchemaForm(composeSchema, { defaultValues: { targets: ['x'], settings: settingsOf(kept) } as never, onSubmit: vi.fn() });
      return <Form form={form}><AiLabel networks={['threads', 'youtube', 'instagram']} /><NetworkSettings networks={['threads', 'youtube', 'instagram']} /></Form>;
    };
    renderPage(<Fields />, { definition, session: owner });
    expect(screen.getByLabelText('Topic (Threads)')).toHaveValue('Cars');
    expect(screen.getByRole('checkbox', { name: 'Made with AI (AI label)' })).toBeChecked();
    expect(screen.getByLabelText('Who sees it on YouTube')).toHaveTextContent('Unlisted');
    for (const name of ['Hide the picture or video as a spoiler (Threads)', 'Show a reel in the Reels tab only (Instagram)', 'Made for kids (YouTube)', 'Do not notify subscribers (YouTube)']) {
      expect(screen.getByRole('checkbox', { name })).not.toBeChecked();
    }
  });
});
