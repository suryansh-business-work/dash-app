import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Connected } from './Connected.tsx';
import { API, definition, member } from './fixtures.ts';

const PATH = `GET ${API}/channel-connections`;

describe('the connections of the channels', () => {
  it('says what each channel goes out through and where to set it up', async () => {
    mockApi({
      [PATH]: {
        setup: 'https://integrations.example/o/acme/connections',
        items: [
          { slot: 'email', name: 'Email', state: 'working', message: 'Sends through Resend.' },
          { slot: 'sms', name: 'SMS', state: 'attention', message: 'The last test of Twilio failed.' },
          { slot: 'whatsapp', name: 'WhatsApp', state: 'off', message: 'AiSensy is switched off.' },
          { slot: 'voice', name: 'Calls', state: 'none', message: 'Nothing is connected.' },
        ],
      },
    });
    renderPage(<Connected />, { definition, session: member });
    const rows = within(await screen.findByRole('list', { name: 'Connections' })).getAllByRole('listitem');
    expect(rows.map((r) => r.textContent)).toEqual([
      'Email WorkingSends through Resend.', 'SMS Needs attentionThe last test of Twilio failed.', 'WhatsApp OffAiSensy is switched off.', 'Calls Not connectedNothing is connected.',
    ]);
    expect(screen.getByRole('link', { name: 'Set up in Integrations' })).toHaveAttribute('href', 'https://integrations.example/o/acme/connections');
  });

  it('leaves the page alone when Integrations does not answer', async () => {
    mockApi({ [PATH]: { status: 504, body: { error: 'No answer' } } });
    renderPage(<Connected />, { definition, session: member });
    expect(await screen.findByText(/could not be read: No answer/)).toBeInTheDocument();
  });

  it('says so when Integrations is away', async () => {
    mockApi({ [PATH]: { items: [], setup: '', away: true } });
    renderPage(<Connected />, { definition, session: member });
    expect(await screen.findByText(/does not answer just now/)).toBeInTheDocument();
    expect(screen.queryByRole('list')).not.toBeInTheDocument();
  });
});
