import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Caption, VideoCaptions } from '../api.ts';
import { admin, API, M, page } from '../fixtures.ts';
import { Captions } from './Captions.tsx';

vi.setConfig({ testTimeout: 30_000 });

const tour = record({ title: 'Tour', url: 'https://cdn.acme.com/tour.mp4' }, { id: 'v1' });
const AT = `${API}/videos/v1/captions`;
const languages = [{ value: 'en', label: 'English' }, { value: 'hi', label: 'Hindi' }];
const caption = (more: Partial<Caption> = {}): Caption => ({
  language: 'en', label: 'English', status: 'ready', source: 'auto', error: '', provider: 'OpenAI', by: 'ravi@acme.com', at: 1,
  cues: [{ start: 0, end: 1500, text: 'Welcome' }, { start: 1500, end: 3000, text: 'We open at nine' }], ...more,
});
const answer = (captions: Caption[], file = true): VideoCaptions => ({
  video: { id: 'v1', title: 'Tour', url: 'https://cdn.acme.com/tour.mp4', file }, captions, languages,
});
const open = () => renderPage(<Captions title="Captions" />, { ...admin, path: '/o/acme?video=v1' });

afterEach(() => { vi.unstubAllGlobals(); });

describe('Captions', () => {
  it('lists the videos and opens one', async () => {
    mockApi({ [`GET ${M('videos')}`]: page([tour]), [`GET ${AT}`]: answer([], false) });
    renderPage(<Captions title="Captions" />, admin);
    await userEvent.click(await screen.findByRole('button', { name: 'Captions of Tour' }));
    expect(await screen.findByText(/YouTube and Vimeo make captions of their own/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All videos' }));
    expect(await screen.findByText('https://cdn.acme.com/tour.mp4')).toBeInTheDocument();
  });

  it('says when there is no video yet', async () => {
    mockApi({ [`GET ${M('videos')}`]: page([]) });
    renderPage(<Captions title="Captions" />, admin);
    expect(await screen.findByText('Add a video under Videos first.')).toBeInTheDocument();
  });

  it('writes captions from the video, and says when that failed', async () => {
    const api = mockApi({ [`GET ${AT}`]: answer([]), [`POST ${AT}`]: caption({ language: 'hi', label: 'Hindi' }) });
    open();
    expect(await screen.findByText('No captions yet. Write them from the video above.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Language spoken' }));
    await userEvent.click(screen.getByRole('option', { name: 'Hindi' }));
    api.set(`GET ${AT}`, answer([caption({ language: 'hi', label: 'Hindi' })]));
    await userEvent.click(screen.getByRole('button', { name: 'Write captions' }));
    await vi.waitFor(() => expect(api.to(`POST ${AT}`)[0]?.body).toEqual({ language: 'hi' }));
    expect(await screen.findByText('Captions written.')).toBeInTheDocument();
    expect(await screen.findByRole('tab', { name: 'Hindi' })).toBeInTheDocument();
    api.set(`POST ${AT}`, caption({ status: 'failed', error: 'No connection makes a transcript.' }));
    await userEvent.click(screen.getByRole('button', { name: 'Write captions' }));
    expect(await screen.findByText('No connection makes a transcript.')).toBeInTheDocument();
  });

  it('edits, reads files, downloads and deletes captions', async () => {
    const tracks: Array<{ cues: unknown[]; mode: string }> = [];
    vi.stubGlobal('VTTCue', class { constructor(public start: number, public end: number, public text: string) {} });
    const addTextTrack = vi.fn(() => {
      const t = { cues: [] as unknown[], mode: 'disabled', addCue(c: unknown) { this.cues.push(c); } };
      tracks.push(t);
      return t;
    });
    Object.defineProperty(HTMLMediaElement.prototype, 'addTextTrack', { value: addTextTrack, configurable: true });
    const extra = caption({ language: 'sw', label: 'SW', source: 'edited', by: '', status: 'pending', cues: [] });
    const api = mockApi({
      [`GET ${AT}`]: answer([caption(), extra]),
      [`PUT ${AT}/en`]: caption({ source: 'edited' }),
      [`DELETE ${AT}/en`]: { ok: true },
    });
    open();
    expect(await screen.findByText('2 lines, last by ravi@acme.com')).toBeInTheDocument();
    expect(screen.getByText('Ready')).toBeInTheDocument();
    expect(screen.getByText('Made by the speech service')).toBeInTheDocument();
    expect(tracks[0]!.mode).toBe('showing');
    expect(tracks[0]!.cues).toHaveLength(2);
    expect(screen.getByRole('link', { name: 'Download .vtt' })).toHaveAttribute('href', expect.stringContaining('data:text/vtt;charset=utf-8,WEBVTT'));

    // A line is changed; a mistake shows under it.
    const words = screen.getAllByLabelText('Words');
    await userEvent.clear(words[1]!);
    await userEvent.click(screen.getByRole('button', { name: 'Save captions' }));
    expect(await screen.findByText('Write what is said')).toBeInTheDocument();
    await userEvent.type(words[1]!, 'Open at nine');
    await userEvent.click(screen.getByRole('button', { name: 'Add a line' }));
    const from = screen.getAllByLabelText('From (seconds)');
    expect(from[2]).toHaveValue(3);
    await userEvent.type(screen.getAllByLabelText('Words')[2]!, 'Bye');
    await userEvent.click(screen.getByRole('button', { name: 'Save captions' }));
    await vi.waitFor(() => expect(api.to(`PUT ${AT}/en`)[0]?.body).toEqual({ cues: [
      { start: 0, end: 1500, text: 'Welcome' }, { start: 1500, end: 3000, text: 'Open at nine' }, { start: 3000, end: 5000, text: 'Bye' },
    ] }));
    expect(await screen.findByText('Captions saved.')).toBeInTheDocument();

    // A file is read into the lines; one without captions is refused.
    const input = screen.getByLabelText('Captions file');
    await userEvent.upload(input, new File(['nothing here'], 'x.vtt', { type: 'text/vtt' }));
    expect(await screen.findByText('No captions were found in this file.')).toBeInTheDocument();
    await userEvent.upload(input, new File(['1\n00:00:01,000 --> 00:00:02,000\nHello\n'], 'x.srt'));
    expect(await screen.findByText('1 lines read. Save to keep them.')).toBeInTheDocument();
    expect(screen.getAllByLabelText('Words')).toHaveLength(1);
    fireEvent.change(input, { target: { files: [] } });

    // Captions being written; another language.
    await userEvent.click(screen.getByRole('tab', { name: 'SW' }));
    expect(await screen.findByText('The speech service is writing these captions.')).toBeInTheDocument();
    expect(screen.getByText('Changed by a person')).toBeInTheDocument();
    expect(screen.getByText('0 lines')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Reload' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add a line' }));
    expect(screen.getAllByLabelText('From (seconds)')[0]).toHaveValue(0);

    // Deleting asks first; afterwards the other language shows.
    await userEvent.click(screen.getByRole('tab', { name: 'English' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${AT}/en`)).toHaveLength(0);
    api.set(`GET ${AT}`, answer([caption({ language: 'hi', label: 'Hindi', status: 'failed', error: 'It took too long.' })]));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('It took too long.')).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    Reflect.deleteProperty(HTMLMediaElement.prototype, 'addTextTrack');
  });
});
