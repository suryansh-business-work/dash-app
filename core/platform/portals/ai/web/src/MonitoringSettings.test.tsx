import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { MonitoringView } from './api.ts';
import { admin, API, member } from './fixtures.ts';
import { MonitoringSettings } from './MonitoringSettings.tsx';

const view: MonitoringView = {
  id: null, version: null,
  values: { autoCheck: false, chipEnabled: true, chipLabel: 'AI checks uploads', dialogTitle: 'How uploaded images are checked', dialogIntro: 'Images are checked.', dialogPoints: 'Low risk goes through.\nThe rest waits.', dialogFootnote: '', dismissLabel: 'Got it', scanModel: null },
  imagePromptText: '',
};

describe('Monitoring settings', () => {
  it('is for owners and admins', () => {
    mockApi({});
    renderPage(<MonitoringSettings title="Settings" />, { session: member });
    expect(screen.getByText('Only owners and admins see monitoring settings')).toBeInTheDocument();
  });

  it('previews the notice as people will see it', async () => {
    mockApi({ [`GET ${API}/monitoring/settings`]: view });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    const preview = await screen.findByRole('region', { name: 'Preview' });
    expect(within(preview).getByText('The rest waits.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Notice label'));
    await userEvent.type(screen.getByLabelText('Notice label'), 'Checked by AI');
    expect(within(preview).getByText('Checked by AI')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Show the notice on upload screens'));
    expect(within(preview).getByText('The notice is hidden.')).toBeInTheDocument();
  });

  it('needs the image prompt and holds the notice to its lengths', async () => {
    const api = mockApi({ [`GET ${API}/monitoring/settings`]: view });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    await userEvent.type(await screen.findByLabelText('Close button'), 'x'.repeat(60));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use at most 60 characters')).toBeInTheDocument();
    expect(screen.getByText('Write the prompt the image check uses.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Image check prompt'), 'short');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByText('Use at least 20 characters')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/monitoring/settings`)).toHaveLength(0);
  });

  it('saves the notice and the prompt', async () => {
    const api = mockApi({ [`GET ${API}/monitoring/settings`]: view, [`PUT ${API}/monitoring/settings`]: { ...view, imagePromptText: 'Rate this image as low, medium or high risk.' } });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    await userEvent.type(await screen.findByLabelText('Image check prompt'), 'Rate this image as low, medium or high risk.');
    await userEvent.click(screen.getByLabelText('Check pictures as they are uploaded, in every portal'));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Monitoring settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/monitoring/settings`)[0]?.body).toEqual({
      autoCheck: true, chipEnabled: true, chipLabel: 'AI checks uploads', dialogTitle: 'How uploaded images are checked', dialogIntro: 'Images are checked.',
      dialogPoints: 'Low risk goes through.\nThe rest waits.', dialogFootnote: '', dismissLabel: 'Got it', scanModel: null,
      imagePromptText: 'Rate this image as low, medium or high risk.',
    });
  });

  it('shows a server refusal', async () => {
    mockApi({
      [`GET ${API}/monitoring/settings`]: { ...view, imagePromptText: 'Rate this image as low, medium or high risk.' },
      [`PUT ${API}/monitoring/settings`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { chipLabel: 'Use 80 characters at most.' } } },
    });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Check the highlighted fields.')).toBeInTheDocument();
    expect(screen.getByText('Use 80 characters at most.')).toBeInTheDocument();
  });

  it('previews the defaults for blank fields and the footnote when there is one', async () => {
    mockApi({ [`GET ${API}/monitoring/settings`]: {
      ...view, values: { chipEnabled: true, chipLabel: '', dialogTitle: '', dialogIntro: '', dialogPoints: '', dialogFootnote: 'Ask support if unsure.', dismissLabel: '', scanModel: null },
    } });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    const preview = await screen.findByRole('region', { name: 'Preview' });
    expect(within(preview).getByText('AI checks uploads')).toBeInTheDocument();
    expect(within(preview).getByText('How uploaded images are checked')).toBeInTheDocument();
    expect(within(preview).getByText('Ask support if unsure.')).toBeInTheDocument();
    expect(within(preview).getByRole('button', { name: 'Got it' })).toBeInTheDocument();
    expect(within(preview).queryByRole('list')).not.toBeInTheDocument();
  });

  it('sends the model when one is set', async () => {
    const prompt = 'Rate this image as low, medium or high risk.';
    const api = mockApi({ [`GET ${API}/monitoring/settings`]: { ...view, imagePromptText: prompt }, [`PUT ${API}/monitoring/settings`]: { ...view, imagePromptText: prompt } });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    await userEvent.type(await screen.findByLabelText('Model'), 'gpt-4o-mini');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Monitoring settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/monitoring/settings`)[0]?.body).toMatchObject({ scanModel: 'gpt-4o-mini' });
  });

  it('says when the save never reached the server', async () => {
    mockApi({
      [`GET ${API}/monitoring/settings`]: { ...view, imagePromptText: 'Rate this image as low, medium or high risk.' },
      [`PUT ${API}/monitoring/settings`]: () => { throw new TypeError('Failed to fetch'); },
    });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${API}/monitoring/settings`]: { status: 500, body: { error: 'Something went wrong on our side. Try again.' } } });
    renderPage(<MonitoringSettings title="Settings" />, { session: admin });
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
