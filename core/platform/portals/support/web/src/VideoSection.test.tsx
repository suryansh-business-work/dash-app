import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { agent, API, definition, M, page, rows, T } from './fixtures.ts';
import { Learnings } from './Learnings.tsx';
import { describe as told } from './VideoSection.tsx';

const topic = record({ label: 'Basics', key: 'basics', active: true }, { id: 'tp1' });
const at = `${API}/learnings/video`;
const clip = () => new File(['abcdefgh'], 'tour.mp4', { type: 'video/mp4' });
const done = { video: { id: 'u1', name: 'tour.mp4', mime: 'video/mp4', size: 3_145_728 }, durationSec: 42, width: 720, height: 1280, vertical: true };

/** The new-learning form, open. */
async function open(extra: Record<string, unknown> = {}) {
  const api = mockApi({
    [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: rows([]),
    [`POST ${at}`]: { upload: 'u1', partBytes: 4 },
    [`POST ${at}/u1/0`]: {}, [`POST ${at}/u1/1`]: {},
    [`POST ${at}/u1/done`]: done,
    [`POST ${API}/learnings`]: { learning: record({}, { id: 'l9' }) },
    ...extra,
  });
  renderPage(<Learnings title="Learnings" />, { definition, session: agent });
  await userEvent.click(await screen.findByRole('button', { name: 'New learning' }));
  return { api, dialog: within(screen.getByRole('dialog')) };
}
const send = (dialog: ReturnType<typeof within>, file = clip()) => userEvent.upload(dialog.getByLabelText('Video file'), file);

describe('Sending a video', () => {
  it('describes a video in a few words', () => {
    expect(told(42, { width: 720, height: 1280, bytes: 3_145_728 })).toBe('42 seconds · vertical 720×1280 · 3.0 MB');
    expect(told(5, { width: 1920, height: 1080 })).toBe('5 seconds · wide 1920×1080');
    expect(told(7, {})).toBe('7 seconds');
  });

  it('sends the pieces, shows what was read and saves the learning with the video', async () => {
    const { api, dialog } = await open();
    await userEvent.type(dialog.getByLabelText('Title'), 'Tour');
    await send(dialog);
    expect(await dialog.findByText(/tour\.mp4: 42 seconds · vertical 720×1280 · 3\.0 MB/)).toBeInTheDocument();
    expect(api.to(`POST ${at}/u1/0`)).toHaveLength(1);
    expect(api.to(`POST ${at}/u1/1`)).toHaveLength(1);
    expect(api.to(`POST ${at}`)[0]?.body).toEqual({ name: 'tour.mp4', size: 8 });
    expect(dialog.queryByLabelText('Video link')).not.toBeInTheDocument();
    expect(dialog.getByLabelText('Length (seconds)')).toBeDisabled();
    expect(dialog.getByRole('button', { name: 'Send another video' })).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Add learning' }));
    await waitFor(() => expect(api.to(`POST ${API}/learnings`)).toHaveLength(1));
    expect(api.to(`POST ${API}/learnings`)[0]?.body).toMatchObject({ title: 'Tour', videoFile: 'u1', durationSec: 42 });
  }, 20000);

  it('takes the video off and asks for a link again', async () => {
    const { dialog } = await open();
    await send(dialog);
    await userEvent.click(await dialog.findByRole('button', { name: 'Take it off' }));
    expect(dialog.getByLabelText('Video link')).toBeInTheDocument();
    expect(dialog.getByRole('button', { name: 'Send a video' })).toBeInTheDocument();
  });

  it('says what the server found wrong with the video', async () => {
    const { dialog } = await open({ [`POST ${at}/u1/done`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { video: 'The video is longer than 900 seconds' } } } });
    await send(dialog);
    expect(await dialog.findByText('The video is longer than 900 seconds')).toBeInTheDocument();
    expect(dialog.getByLabelText('Video link')).toBeInTheDocument();
  });

  it('says it when the server refuses without naming a field', async () => {
    const { dialog } = await open({ [`POST ${at}`]: { status: 413, body: { error: 'Use a video of at most 100 MB' } } });
    await send(dialog);
    expect(await dialog.findByText('Use a video of at most 100 MB')).toBeInTheDocument();
  });

  it('copes with a video whose length the server could not read, and shows what the save refuses', async () => {
    const { dialog } = await open({
      [`POST ${at}/u1/done`]: { ...done, durationSec: null, width: null, height: null },
      [`POST ${API}/learnings`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { videoFile: 'This video was not kept' } } },
    });
    await userEvent.type(dialog.getByLabelText('Title'), 'Tour');
    await send(dialog);
    expect(await dialog.findByText(/tour\.mp4: 0 seconds · 3\.0 MB/)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Add learning' }));
    expect(await dialog.findByText('This video was not kept')).toBeInTheDocument();
  });

  it('says it when a piece does not arrive', async () => {
    const { dialog } = await open({ [`POST ${at}/u1/1`]: { status: 500, body: null } });
    await send(dialog);
    expect(await dialog.findByText('The video could not be sent. Try again.')).toBeInTheDocument();
  });

  it('does nothing when no file is chosen', async () => {
    const { api, dialog } = await open();
    await userEvent.click(dialog.getByRole('button', { name: 'Send a video' }));
    fireEvent.change(dialog.getByLabelText('Video file'), { target: { files: [] } });
    expect(api.to(`POST ${at}`)).toHaveLength(0);
  });

  it('shows the video a learning already holds', async () => {
    const held = record(
      { title: 'Held', topic: 'tp1', language: 'en', videoFile: 'u7', videoBytes: 2_097_152, videoWidth: 1920, videoHeight: 1080, durationSec: 30, status: 'draft' },
      { id: 'l7', version: 3 },
    );
    mockApi({
      [`GET ${M('learning-topics')}`]: page([topic]), [T('learnings')]: rows([held]), [`GET ${M('learnings')}/l7`]: held,
      [`GET ${API}/learnings/l7/subtitles`]: { items: [], canListen: false },
    });
    renderPage(<Learnings title="Learnings" />, { definition, session: agent, path: '/o/acme?learning=l7' });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Edit learning' }));
    expect(dialog.getByText(/Video from your device: 30 seconds · wide 1920×1080 · 2\.0 MB/)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: vi.fn(async () => undefined) }, configurable: true });
    await userEvent.click(await screen.findByRole('button', { name: 'Copy video link' }));
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(`${window.location.origin}${API}/learnings/l7/video`);
  });
});
