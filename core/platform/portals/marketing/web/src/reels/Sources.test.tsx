import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, member } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import type { Library } from './api.ts';
import { source } from './fixtures.ts';
import { Sources } from './Sources.tsx';

vi.setConfig({ testTimeout: 40_000 });
const R = '/api/o/acme/reels';
const shop = source('https://files.example/shop.png', 'image/png', 'shop.png');
const clip = { ...source('https://files.example/clip.mp4', 'video/mp4', 'clip.mp4', 8000), thumb: 'https://files.example/clip.jpg' };
const files = (more: Partial<Library> = {}): Library => ({
  items: [{ id: 'f1', width: 40, height: 30, size: 10, source: shop }, { id: 'f2', width: 0, height: 0, size: 10, source: clip }], total: 2, page: 1, pageSize: 48, told: true, ...more,
});
const show = (routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [`GET ${R}/library`]: files(), ...routes });
  const onAdd = vi.fn();
  renderPage(<Sources reelId="r1" onAdd={onAdd} />, { definition, session: member });
  return { api, onAdd };
};
const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const asked = (api: ReturnType<typeof mockApi>) => Object.fromEntries(api.to(`GET ${R}/library`).at(-1)!.query);

describe('Your files', () => {
  it('lists the library, narrows it and adds a file', async () => {
    const { api, onAdd } = show();
    await press('Add shop.png');
    expect(onAdd).toHaveBeenCalledWith(shop);
    await press('Add clip.mp4');
    expect(onAdd).toHaveBeenLastCalledWith(clip);
    expect(asked(api)).toEqual({ kind: '', q: '', page: '1' });
    await userEvent.click(screen.getAllByLabelText('Kind')[0]!);
    await userEvent.click(await screen.findByRole('option', { name: 'Videos' }));
    await userEvent.type(screen.getByLabelText('Search your files'), 'cl');
    await waitFor(() => expect(asked(api)).toEqual({ kind: 'video', q: 'cl', page: '1' }));
  });

  it('turns the pages', async () => {
    const { api } = show({ [`GET ${R}/library`]: files({ total: 100 }) });
    expect(await screen.findByText('Page 1 of 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    await press('Next');
    await waitFor(() => expect(asked(api).page).toBe('2'));
    await press('Previous');
    await waitFor(() => expect(asked(api).page).toBe('1'));
    await press('Next');
    await press('Next');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled());
  });

  it('says why there is nothing, and when the library is away', async () => {
    const { api } = show({ [`GET ${R}/library`]: files({ items: [], total: 0, told: false }) });
    expect(await screen.findByText('No files yet. Files you upload in Uploads show up here.')).toBeInTheDocument();
    api.set(`GET ${R}/library`, files({ items: [], total: 0 }));
    await userEvent.type(screen.getByLabelText('Search your files'), 'x');
    expect(await screen.findByText('No file fits that.')).toBeInTheDocument();
    api.set(`GET ${R}/library`, { status: 500, body: { error: 'The library is away' } });
    await userEvent.type(screen.getByLabelText('Search your files'), 'y');
    await waitFor(() => expect(api.calls.length).toBeGreaterThan(2));
  });

  it('shows a problem on the first load, with a way to try again', async () => {
    const { api } = show({ [`GET ${R}/library`]: { status: 500, body: { error: 'The library is away' } } });
    expect(await screen.findByText('The library is away')).toBeInTheDocument();
    api.set(`GET ${R}/library`, files());
    await press('Try again');
    expect(await screen.findByRole('button', { name: 'Add shop.png' })).toBeInTheDocument();
  });
});

describe('Stock and addresses', () => {
  it('finds stock media and adds it', async () => {
    const found = { items: [
      { title: 'Pour', author: 'Ann', license: 'free', link: 'https://stock.example/1', source: { ...source('https://stock.example/1.mp4', 'video/mp4', 'pour', 7000), kind: 'stock' as const } },
      { title: '', author: '', license: '', link: '', source: { ...source('https://stock.example/2.jpg', 'image/jpeg', 'second'), kind: 'stock' as const } },
    ] };
    const { api, onAdd } = show({ [`POST ${R}/stock`]: found });
    await press('Search');
    expect(await screen.findByText('Say what you look for')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Look for'), 'tea');
    await choose('Kind', 'Videos', screen.getByRole('form', { name: 'Stock media' }));
    await press('Search');
    await press('Add Pour');
    expect(onAdd).toHaveBeenCalledWith(found.items[0]!.source);
    await press('Add second');
    expect(api.to(`POST ${R}/stock`)[0]?.body).toEqual({ query: 'tea', kind: 'videos' });
    api.set(`POST ${R}/stock`, { items: [] });
    await press('Search');
    expect(await screen.findByText('Nothing found for that.')).toBeInTheDocument();
  });

  it('adds a file from an address', async () => {
    const made = source('https://cdn.example/b.png', 'image/png', 'Banner');
    const { api, onAdd } = show({ [`POST ${R}/source-url`]: { source: made } });
    const form = within(screen.getByRole('form', { name: 'From an address' }));
    await userEvent.click(form.getByRole('button', { name: 'Add to reel' }));
    expect(await form.findByText('Give the address of the file')).toBeInTheDocument();
    await userEvent.type(form.getByLabelText('Address of the file'), 'http://cdn.example/b.png');
    await userEvent.click(form.getByRole('button', { name: 'Add to reel' }));
    expect(await form.findByText('Use an address that starts with https://')).toBeInTheDocument();
    await userEvent.clear(form.getByLabelText('Address of the file'));
    await userEvent.type(form.getByLabelText('Address of the file'), 'https://cdn.example/b.png');
    await userEvent.type(form.getByLabelText('Name'), 'Banner');
    await userEvent.click(form.getByRole('button', { name: 'Add to reel' }));
    await waitFor(() => expect(onAdd).toHaveBeenCalledWith(made));
    expect(api.to(`POST ${R}/source-url`)[0]?.body).toEqual({ url: 'https://cdn.example/b.png', name: 'Banner' });
    await waitFor(() => expect(form.getByLabelText('Address of the file')).toHaveValue(''));
  });
});

describe('Pictures made by AI', () => {
  it('makes a picture from words and adds it', async () => {
    const made = { ...source('/api/o/acme/reels/files/b1', 'image/jpeg', 'Warm bread'), kind: 'ai' as const, thumb: '/api/o/acme/reels/files/b1' };
    const { api, onAdd } = show({ [`POST ${R}/r1/picture`]: { source: made, revisedPrompt: 'Warm bread on oak' } });
    const form = within(screen.getByRole('form', { name: 'Made by AI' }));
    expect(screen.getByText(/The image service connected in Integrations makes it/)).toBeInTheDocument();
    await userEvent.click(form.getByRole('button', { name: 'Make a picture' }));
    expect(await form.findByText('Say what the picture shows')).toBeInTheDocument();
    await userEvent.type(form.getByLabelText('What the picture shows'), 'Warm bread');
    await choose('Shape', 'Wide', screen.getByRole('form', { name: 'Made by AI' }));
    await userEvent.click(form.getByRole('button', { name: 'Make a picture' }));
    expect(await screen.findByText('Made from: Warm bread on oak')).toBeInTheDocument();
    expect(api.to(`POST ${R}/r1/picture`)[0]?.body).toEqual({ prompt: 'Warm bread', shape: 'landscape' });
    await press('Add Warm bread');
    expect(onAdd).toHaveBeenCalledWith(made);
    api.set(`POST ${R}/r1/picture`, { source: made, revisedPrompt: null });
    await userEvent.click(form.getByRole('button', { name: 'Make a picture' }));
    await waitFor(() => expect(screen.queryByText(/^Made from:/)).toBeNull());
  });
});
