import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Playlist, Playlists as Overview, PlaylistVideo } from './api.ts';
import { agent, API, definition } from './fixtures.ts';
import { Playlists } from './Playlists.tsx';

const LIST = `GET ${API}/playlists`;
const video = (id: string, over: Partial<PlaylistVideo> = {}): PlaylistVideo => ({ id, title: `Video ${id}`, status: 'published', durationSec: 60, ...over });
const playlist = (over: Partial<Playlist> = {}): Playlist => ({
  id: 'p1', version: 3, title: 'Start here', description: 'First steps', area: 'support', areaLabel: 'Support', active: true, sortOrder: 0,
  videos: [video('a'), video('b'), video('c', { status: 'draft' })], ...over,
});
const overview = (items: Playlist[] = [playlist()], unplaced: PlaylistVideo[] = [video('z')]): Overview => ({ items, unplaced });
const render = () => renderPage(<Playlists title="Playlists" />, { definition, session: agent, path: '/o/acme' });
const ORDER = `POST ${API}/playlists/p1/order`;

describe('Playlists', () => {
  it('shows each playlist with its videos in order', async () => {
    mockApi({ [LIST]: overview([playlist(), playlist({ id: 'p2', title: 'Money', description: null, areaLabel: null, active: false, videos: [] })], [video('y'), video('z')]) });
    render();
    expect(await screen.findByText('Start here')).toBeInTheDocument();
    expect(screen.getByText('First steps')).toBeInTheDocument();
    expect(screen.getByText('Support')).toBeInTheDocument();
    expect(screen.getByText('Hidden')).toBeInTheDocument();
    const list = within(screen.getByRole('list', { name: 'Videos of Start here' }));
    expect(list.getAllByRole('listitem')).toHaveLength(3);
    expect(list.getByText('1. Video a')).toBeInTheDocument();
    expect(list.getByText('3. Video c')).toBeInTheDocument();
    expect(screen.getByText('No videos in this playlist.')).toBeInTheDocument();
    expect(screen.getByText('2 videos are in no playlist.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Move Video a up' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move Video c down' })).toBeDisabled();
  });

  it('says so when there is nothing yet', async () => {
    mockApi({ [LIST]: overview([], []) });
    render();
    expect(await screen.findByText('No playlists yet.')).toBeInTheDocument();
    expect(screen.queryByText(/in no playlist/)).not.toBeInTheDocument();
  });

  it('shows what went wrong and tries again', async () => {
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'The playlists are not there.' } } });
    render();
    expect(await screen.findByText('The playlists are not there.')).toBeInTheDocument();
    api.set(LIST, overview());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Start here')).toBeInTheDocument();
  });

  it('moves a video, takes one out and adds one, keeping the order the server answers', async () => {
    const api = mockApi({ [LIST]: overview([playlist()], [video('z'), video('y')]), [ORDER]: overview([playlist({ videos: [video('b'), video('a')] })], []) });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Move Video a down' }));
    expect(api.to(ORDER)[0]?.body).toEqual({ ids: ['b', 'a', 'c'] });
    expect(await screen.findByText('1. Video b')).toBeInTheDocument();
    expect(screen.queryByText(/in no playlist/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Move Video a up' }));
    expect(api.to(ORDER)[1]?.body).toEqual({ ids: ['a', 'b'] });
    await userEvent.click(screen.getByRole('button', { name: 'Take Video b out' }));
    expect(api.to(ORDER)[2]?.body).toEqual({ ids: ['a'] });
  });

  it('adds a video that is in no playlist', async () => {
    const api = mockApi({ [LIST]: overview([playlist({ videos: [video('a')] })], [video('z')]), [ORDER]: overview([playlist({ videos: [video('a'), video('z')] })], []) });
    render();
    const add = await screen.findByRole('button', { name: 'Add video' });
    expect(add).toBeDisabled();
    await userEvent.click(screen.getByLabelText('Add to Start here'));
    await userEvent.click(await screen.findByRole('option', { name: 'Video z' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add video' }));
    expect(api.to(ORDER)[0]?.body).toEqual({ ids: ['a', 'z'] });
    expect(await screen.findByText('2. Video z')).toBeInTheDocument();
  });

  it('shows what the server refuses when the order cannot be kept', async () => {
    mockApi({ [LIST]: overview(), [ORDER]: { status: 422, body: { error: 'A learning is not there any more' } } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Take Video a out' }));
    expect(await screen.findByText('A learning is not there any more')).toBeInTheDocument();
  });

  it('makes a playlist after checking the form', async () => {
    const api = mockApi({ [LIST]: overview([], []), [`POST ${API}/playlists`]: { playlist: { id: 'p9' } } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'New playlist' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'New playlist' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Add playlist' }));
    expect(await dialog.findByText('Give the playlist a name')).toBeInTheDocument();
    expect(api.to(`POST ${API}/playlists`)).toHaveLength(0);
    await userEvent.type(dialog.getByLabelText('Name'), 'Start here');
    await userEvent.type(dialog.getByLabelText('About'), 'First steps');
    await userEvent.click(dialog.getByLabelText('Area'));
    await userEvent.click(await screen.findByRole('option', { name: 'Finance' }));
    await userEvent.clear(dialog.getByLabelText('Order'));
    await userEvent.type(dialog.getByLabelText('Order'), '4');
    await userEvent.click(dialog.getByRole('button', { name: 'Add playlist' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/playlists`)[0]?.body).toEqual({ title: 'Start here', description: 'First steps', area: 'finance', sortOrder: 4, active: true });
  }, 20000);

  it('changes a playlist with the version it was read at, and cancels', async () => {
    const api = mockApi({ [LIST]: overview(), [`PUT ${API}/playlists/p1`]: { playlist: { id: 'p1' } } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Start here' }));
    let dialog = within(await screen.findByRole('dialog', { name: 'Edit playlist' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Edit Start here' }));
    dialog = within(await screen.findByRole('dialog', { name: 'Edit playlist' }));
    await userEvent.clear(dialog.getByLabelText('Name'));
    await userEvent.type(dialog.getByLabelText('Name'), 'Begin');
    await userEvent.click(dialog.getByLabelText('Shown in the Learning console'));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${API}/playlists/p1`)[0]?.body).toEqual({ title: 'Begin', description: 'First steps', area: 'support', sortOrder: 0, active: false, version: 3 });
  }, 20000);

  it('edits a playlist that has no area, about or order yet', async () => {
    const bare = playlist({ description: null, area: '', areaLabel: null });
    const api = mockApi({ [LIST]: overview([bare]), [`PUT ${API}/playlists/p1`]: { status: 409, body: { error: 'Somebody changed this playlist.' } } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Start here' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Edit playlist' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Somebody changed this playlist.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/playlists/p1`)[0]?.body).toMatchObject({ description: '', area: '' });
  });

  it('is deleted once it is sure', async () => {
    const api = mockApi({ [LIST]: overview(), [`DELETE ${API}/playlists/p1`]: { status: 204 } });
    render();
    const answer = async (button: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete Start here' }));
      const ask = within(await screen.findByRole('dialog', { name: 'Delete “Start here”?' }));
      await userEvent.click(ask.getByRole('button', { name: button }));
    };
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${API}/playlists/p1`)).toHaveLength(0);
    await answer('Delete');
    await waitFor(() => expect(api.to(`DELETE ${API}/playlists/p1`)).toHaveLength(1));
  });

  it('shows why a playlist could not be deleted', async () => {
    mockApi({ [LIST]: overview(), [`DELETE ${API}/playlists/p1`]: { status: 422, body: { error: '3 learnings are in this playlist. Take them out first.' } } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Start here' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete “Start here”?' })).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('3 learnings are in this playlist. Take them out first.')).toBeInTheDocument();
  });

  it('says "1 video is" when only one is in no playlist', async () => {
    mockApi({ [LIST]: overview() });
    render();
    expect(await screen.findByText('1 video is in no playlist.')).toBeInTheDocument();
  });
});
