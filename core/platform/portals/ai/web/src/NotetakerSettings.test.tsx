import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, FAILED, member, show } from './fixtures.ts';
import { NT, settings } from './notetakerFixtures.ts';
import { NotetakerSettings } from './NotetakerSettings.tsx';

const GET = `GET ${NT}/settings`;
const PUT = `PUT ${NT}/settings`;
const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe('the note taker settings', () => {
  it('is for owners and admins', () => {
    mockApi({});
    renderPage(<NotetakerSettings title="Settings" />, { session: member });
    expect(screen.getByText('Only owners and admins see the note taker settings')).toBeInTheDocument();
  });

  it('shows how it works now and what it says when nothing is written', async () => {
    mockApi({ [GET]: settings() });
    show(<NotetakerSettings title="Settings" />);
    expect(await screen.findByLabelText(/^Name it joins with/)).toHaveValue('Note Taker');
    expect(screen.getByLabelText('Longest meeting, in minutes')).toHaveValue(120);
    expect(screen.getByLabelText('Keep the words, in days')).toHaveValue(180);
    expect(screen.getByLabelText('People who read every meeting')).toHaveValue('hr@acme.com');
    expect(screen.getByLabelText('People may share their meetings with colleagues')).toBeChecked();
    expect(screen.getByText(/Leave it empty to say: "This meeting is being recorded to write notes\."/)).toBeInTheDocument();
    expect(screen.queryByText(/recording service is not connected/)).not.toBeInTheDocument();
  });

  it('says when the recording service is not connected', async () => {
    mockApi({ [GET]: settings({ workerConfigured: false }) });
    show(<NotetakerSettings title="Settings" />);
    expect(await screen.findByText(/recording service is not connected yet/)).toBeInTheDocument();
  });

  it('saves the changes, with numbers as numbers and the readers as a list', async () => {
    const api = mockApi({ [GET]: settings(), [PUT]: settings({ botName: 'Scribe' }) });
    show(<NotetakerSettings title="Settings" />);
    await screen.findByLabelText(/^Name it joins with/);
    type(/^Name it joins with/, 'Scribe');
    type('Longest meeting, in minutes', '60');
    type('Keep the recording, in hours', '24');
    type('Keep the words, in days', '0');
    type('What it writes in the meeting chat', 'We record this meeting.');
    type('People who read every meeting', 'hr@acme.com, cfo@acme.com\nHR@acme.com');
    await userEvent.click(screen.getByLabelText('The note taker may join meetings'));
    await userEvent.click(screen.getByLabelText('People may share their meetings with colleagues'));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Note taker settings saved.')).toBeInTheDocument();
    expect(api.to(PUT)[0]?.body).toEqual({
      enabled: false, allowSharing: false, botName: 'Scribe', defaultLanguage: 'mixed', consentMessage: 'We record this meeting.', maxMinutes: 60, segmentSeconds: 300, aloneMinutes: 5, maxQueue: 20,
      audioRetentionHours: 24, transcriptRetentionDays: 0, viewerEmails: ['hr@acme.com', 'cfo@acme.com', 'HR@acme.com'],
    });
  });

  it('holds every number and every address to its limits', async () => {
    const api = mockApi({ [GET]: settings() });
    show(<NotetakerSettings title="Settings" />);
    await screen.findByLabelText(/^Name it joins with/);
    type(/^Name it joins with/, ' ');
    type('Longest meeting, in minutes', '2');
    type('Leave when alone for, in minutes', '99');
    type('Length of each recorded part, in seconds', '10');
    type('Most meetings waiting at once', '0');
    type('Keep the recording, in hours', '1000');
    type('Keep the words, in days', '1.5');
    type('People who read every meeting', 'nobody');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Give the note taker a name.')).toBeInTheDocument();
    expect(screen.getByText('Enter a whole number of minutes from 5 to 240.')).toBeInTheDocument();
    expect(screen.getByText('Enter a whole number of minutes from 1 to 60.')).toBeInTheDocument();
    expect(screen.getByText('Enter a whole number of seconds from 60 to 900.')).toBeInTheDocument();
    expect(screen.getByText('Enter a whole number of meetings from 1 to 200.')).toBeInTheDocument();
    expect(screen.getByText('Enter a whole number of hours from 0 to 720.')).toBeInTheDocument();
    expect(screen.getByText('Enter a whole number of days from 0 to 3650.')).toBeInTheDocument();
    expect(screen.getByText('Enter email addresses separated by commas or lines.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('shows what the server refuses', async () => {
    mockApi({ [GET]: settings(), [PUT]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { viewerEmails: '"x@y" is not an email address.' } } } });
    show(<NotetakerSettings title="Settings" />);
    await screen.findByLabelText(/^Name it joins with/);
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('"x@y" is not an email address.')).toBeInTheDocument();
  });

  it('says when it cannot be loaded', async () => {
    mockApi({ [GET]: FAILED });
    show(<NotetakerSettings title="Settings" />, { session: admin });
    expect(await screen.findByText(/Something went wrong on our side/)).toBeInTheDocument();
  });
});
