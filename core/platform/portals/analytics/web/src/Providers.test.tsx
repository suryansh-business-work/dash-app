import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, board, member, show, tile, toast, window2 } from './fixtures.ts';
import { CodeQuality, GoogleInsights, type Outside, StoreInsights } from './Providers.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const SETTINGS = `${API}/outside`;
const empty: Outside = { gaProperty: '', gaConnection: '', appleAppId: '', appleConnection: '', playPackage: '', playConnection: '', sonarProject: '', sonarBranch: '', sonarConnection: '' };
const LOG = `GET ${API}/outside/stores/log`;
const unset = (what: string) => ({ status: 400, body: { error: `Nothing to read yet: write the ${what} under Choose what is read.` } });
const review = (over = {}) => ({ store: 'apple', rating: 4, title: 'Nice', text: 'Works well', author: 'kim', at: '2026-12-02T10:00:00Z', version: '2.1', territory: 'IND', replied: false, ...over });

describe('GoogleInsights', () => {
  it('says what to write first, and saves the property', async () => {
    const api = mockApi({ [`GET ${API}/outside/google`]: unset('Google Analytics property id'), [`GET ${SETTINGS}`]: empty, [`PUT ${SETTINGS}`]: empty });
    show(<GoogleInsights title="Google Analytics" />);
    expect(await screen.findByText(/Nothing to read yet: write the Google Analytics property id/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Choose what is read' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'What Analytics reads' }));
    const property = await dialog.findByRole('textbox', { name: /GA4 property id/ });
    await userEvent.type(property, 'G-123');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('The property id is a number, like 312345678')).toBeInTheDocument();
    await userEvent.clear(property);
    await userEvent.type(property, '312345678');
    await userEvent.type(dialog.getByRole('textbox', { name: /Connection id/ }), 'bad id!');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText(/Paste the connection’s id/)).toBeInTheDocument();
    await userEvent.clear(dialog.getByRole('textbox', { name: /Connection id/ }));
    api.set(`GET ${API}/outside/google`, { window: window2, board: board([tile('ga-users', 'Users', 120, 100)]), property: '312345678' });
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await toast('Saved. The provider is read again.');
    expect(api.to(`PUT ${SETTINGS}`)[0]?.body).toEqual({ ...empty, gaProperty: '312345678' });
    expect(await screen.findByText('Users')).toBeInTheDocument();
  });

  it('shows other errors with a retry, and hides settings from members', async () => {
    mockApi({ [`GET ${API}/outside/google`]: { status: 502, body: { error: 'Google said no' } } });
    show(<GoogleInsights title="Google Analytics" />, member);
    expect(await screen.findByText('Google said no')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Choose what is read' })).not.toBeInTheDocument();
  });

  it('closes the settings without saving', async () => {
    const api = mockApi({ [`GET ${API}/outside/google`]: unset('x'), [`GET ${SETTINGS}`]: empty });
    show(<GoogleInsights title="Google Analytics" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Choose what is read' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${SETTINGS}`)).toHaveLength(0);
  });
});

describe('StoreInsights', () => {
  it('shows ratings, reviews and what a store could not tell', async () => {
    mockApi({
      [LOG]: { keptDays: 90, pulls: [
        { id: 'a', store: 'App Store', at: '2026-12-02T03:00:00Z', read: 0, new: 0, error: 'The key is not valid.' },
        { id: 'b', store: 'Google Play', at: '2026-12-02T03:00:00Z', read: 12, new: 3, error: '' },
      ] },
      [`GET ${API}/outside/stores`]: {
        window: window2, board: board([tile('stores-rating', 'Average rating', 4.2, 4)]),
        reviews: [review(), review({ store: 'play', rating: null, title: '', text: '', author: '', version: '', territory: '', replied: true, at: '2026-12-01T10:00:00Z' })],
        problems: [{ store: 'Google Play', error: 'The key cannot read reviews' }],
      },
    });
    show(<StoreInsights title="Store ratings" />);
    expect(await screen.findByText('Google Play: The key cannot read reviews')).toBeInTheDocument();
    expect(screen.getByText('Average rating')).toBeInTheDocument();
    expect(screen.getByText('Works well')).toBeInTheDocument();
    expect(screen.getByText('App Store')).toBeInTheDocument();
    expect(screen.getByText('Answered')).toBeInTheDocument();
    expect(screen.getByText(/^★★★★ Nice/)).toBeInTheDocument();
    expect(screen.getAllByText(/—/).length).toBeGreaterThan(0);
    const daily = within(await screen.findByRole('table', { name: 'Daily readings' }));
    expect(daily.getByRole('row', { name: /App Store Failed The key is not valid/ })).toBeInTheDocument();
    expect(daily.getByRole('row', { name: /Google Play Read 12 3/ })).toBeInTheDocument();
    expect(screen.getByText(/Readings of the last 90 days are kept/)).toBeInTheDocument();
  });

  it('says when there is no review, and asks for the app ids', async () => {
    const api = mockApi({ [`GET ${API}/outside/stores`]: { window: window2, board: board([]), reviews: [], problems: [] }, [LOG]: { keptDays: 90, pulls: [] }, [`GET ${SETTINGS}`]: empty, [`PUT ${SETTINGS}`]: empty });
    show(<StoreInsights title="Store ratings" />);
    expect(await screen.findByText('No review yet.')).toBeInTheDocument();
    expect(await screen.findByText(/The first reading comes within a day/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Choose what is read' }));
    const dialog = within(await screen.findByRole('dialog'));
    await userEvent.type(await dialog.findByRole('textbox', { name: /App Store app id/ }), '12');
    await userEvent.type(dialog.getByRole('textbox', { name: /Google Play package/ }), 'shop');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('The Apple ID of the app is a number, like 1234567890')).toBeInTheDocument();
    expect(dialog.getByText('Write the package name like com.example.app')).toBeInTheDocument();
    await userEvent.clear(dialog.getByRole('textbox', { name: /App Store app id/ }));
    await userEvent.type(dialog.getByRole('textbox', { name: /App Store app id/ }), '1234567890');
    await userEvent.clear(dialog.getByRole('textbox', { name: /Google Play package/ }));
    await userEvent.type(dialog.getByRole('textbox', { name: /Google Play package/ }), 'com.acme.shop');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await toast('Saved. The provider is read again.');
    expect(api.to(`PUT ${SETTINGS}`)[0]?.body).toMatchObject({ appleAppId: '1234567890', playPackage: 'com.acme.shop' });
  });
});

describe('CodeQuality', () => {
  const answer = (over = {}) => ({
    project: 'shop', gate: 'OK', conditions: [{ metric: 'coverage', status: 'OK', actual: '81.4', threshold: '80' }], board: board([tile('code-bugs', 'Bugs', 2, null)]),
    issues: [{ type: 'BUG', severity: 'MAJOR', message: 'Null here', file: 'src/a.rs', line: 12, rule: 'r1' }, { type: 'CODE_SMELL', severity: 'MINOR', message: 'Long', file: 'src/b.rs', line: null, rule: 'r2' }],
    analysedAt: '2026-12-02T10:00:00Z', ...over,
  });

  it('shows the gate, its conditions and the worst issues', async () => {
    mockApi({ [`GET ${API}/outside/code`]: answer() });
    show(<CodeQuality title="Code quality" />);
    expect(await screen.findByText('Passed')).toBeInTheDocument();
    expect(screen.getByText(/analysed/)).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Conditions of the gate' })).getByText('81.4')).toBeInTheDocument();
    const issues = within(screen.getByRole('table', { name: 'Worst open issues' }));
    expect(issues.getByText('src/a.rs:12')).toBeInTheDocument();
    expect(issues.getByText('src/b.rs')).toBeInTheDocument();
  });

  it('shows a failed gate, one not computed, and no issues', async () => {
    const api = mockApi({ [`GET ${API}/outside/code`]: answer({ gate: 'ERROR', conditions: [], issues: [], analysedAt: '' }), [`GET ${SETTINGS}`]: empty, [`PUT ${SETTINGS}`]: empty });
    show(<CodeQuality title="Code quality" />);
    expect(await screen.findByText('Failed')).toBeInTheDocument();
    expect(screen.getByText('No open issue.')).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Conditions of the gate' })).not.toBeInTheDocument();
    api.set(`GET ${API}/outside/code`, answer({ gate: '' }));
    await userEvent.click(screen.getByRole('button', { name: 'Choose what is read' }));
    const dialog = within(await screen.findByRole('dialog'));
    await userEvent.type(await dialog.findByRole('textbox', { name: /SonarQube project key/ }), 'my project');
    await userEvent.type(dialog.getByRole('textbox', { name: /Branch/ }), 'main branch');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Write the project key as SonarQube shows it, without spaces')).toBeInTheDocument();
    expect(dialog.getByText('Write the branch name without spaces')).toBeInTheDocument();
    await userEvent.clear(dialog.getByRole('textbox', { name: /SonarQube project key/ }));
    await userEvent.type(dialog.getByRole('textbox', { name: /SonarQube project key/ }), 'shop');
    await userEvent.clear(dialog.getByRole('textbox', { name: /Branch/ }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await toast('Saved. The provider is read again.');
    expect(await screen.findByText('Not computed')).toBeInTheDocument();
  });

  it('shows a gate SonarQube named otherwise as it is', async () => {
    mockApi({ [`GET ${API}/outside/code`]: answer({ gate: 'WARN' }) });
    show(<CodeQuality title="Code quality" />);
    expect(await screen.findByText('WARN')).toBeInTheDocument();
  });
});
