import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { E2e } from './E2e.tsx';
import { API, definition, e2eRun, e2eRuns, owner, safety } from './fixtures.ts';

const open = () => renderPage(<E2e title="End to end runs" />, { definition, session: owner });
const GET = `GET ${API}/e2e/runs`;
const POST = `POST ${API}/e2e/runs`;
const END = `POST ${API}/e2e/safety/end`;
const write = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe('End to end runs', () => {
  it('lists how the runs went and who started them', async () => {
    mockApi({
      [GET]: e2eRuns({ items: [e2eRun({ status: 'failed', message: '1 of 3 tests failed.' }), e2eRun({ status: 'started', trigger: 'schedule', suites: [], startedBy: 'schedule@tests' }, 'e2')] }),
    });
    open();
    expect(await screen.findByText('1 of 3 tests failed.')).toBeInTheDocument();
    expect(screen.getByText('Schedule')).toBeInTheDocument();
    expect(screen.getByText('All')).toBeInTheDocument();
    expect(screen.getByText('checkout')).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getAllByText('Started')).toHaveLength(2);
  });

  it('starts a run with the branch and suites that were written', async () => {
    const api = mockApi({ [GET]: e2eRuns(), [POST]: e2eRun({ status: 'started' }) });
    open();
    expect(await screen.findByLabelText('Branch or tag')).toHaveValue('main');
    expect(screen.getByLabelText('Suites')).toHaveValue('checkout');
    write('Branch or tag', 'release/1');
    write('Suites', 'login, cart');
    await userEvent.click(screen.getByRole('button', { name: 'Start run' }));
    expect(await screen.findByText('The run is starting. Its results arrive when your CI is done.')).toBeInTheDocument();
    expect(api.to(POST)[0]?.body).toEqual({ ref: 'release/1', suites: ['login', 'cart'] });
    expect(api.to(GET)).toHaveLength(2);
  });

  it('leaves out what is empty, so the settings decide', async () => {
    const api = mockApi({ [GET]: e2eRuns(), [POST]: e2eRun({ status: 'started' }) });
    open();
    await screen.findByLabelText('Branch or tag');
    write('Branch or tag', '');
    write('Suites', '');
    await userEvent.click(await screen.findByRole('button', { name: 'Start run' }));
    expect(await screen.findByText('The run is starting. Its results arrive when your CI is done.')).toBeInTheDocument();
    expect(api.to(POST)[0]?.body).toEqual({});
  });

  it('says what is wrong beside the field, and what the server says when no run can start', async () => {
    const api = mockApi({ [GET]: e2eRuns(), [POST]: { status: 409, body: { error: 'An end to end run is already going. Wait for its results.' } } });
    open();
    await screen.findByLabelText('Branch or tag');
    write('Branch or tag', 'a b');
    write('Suites', `${'x, '.repeat(51)}y`);
    await userEvent.click(await screen.findByRole('button', { name: 'Start run' }));
    expect(await screen.findByText('Write a branch or tag, like main.')).toBeInTheDocument();
    expect(screen.getByText('Use up to 50 suites, each at most 100 characters.')).toBeInTheDocument();
    expect(api.to(POST)).toHaveLength(0);
    write('Branch or tag', 'main');
    write('Suites', 'cart');
    await userEvent.click(screen.getByRole('button', { name: 'Start run' }));
    expect(await screen.findByText('An end to end run is already going. Wait for its results.')).toBeInTheDocument();
  });

  it('shows the safety mode and ends it on request', async () => {
    const api = mockApi({ [GET]: e2eRuns({ safety: safety() }), [END]: { ended: true } });
    open();
    expect(await screen.findByText(/Safety mode is on: messages to real people are held while the run is on, at most until/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'End safety mode' }));
    expect(await screen.findByText('Safety mode ended.')).toBeInTheDocument();
    expect(api.to(END)).toHaveLength(1);
    expect(api.to(GET)).toHaveLength(2);
  });

  it('names no end for a mode that has none, and shows nothing once it is over', async () => {
    mockApi({ [GET]: e2eRuns({ safety: safety({ until: '' }) }) });
    open();
    expect(await screen.findByText(/while the run is on\.$/)).toBeInTheDocument();
  });

  it('shows nothing about a safety mode that is over', async () => {
    mockApi({ [GET]: e2eRuns({ safety: safety({ active: false }) }) });
    open();
    expect(await screen.findByRole('button', { name: 'Start run' })).toBeEnabled();
    expect(screen.queryByText(/Safety mode is on/)).not.toBeInTheDocument();
  });

  it('points to the settings while nothing can start', async () => {
    mockApi({ [GET]: e2eRuns({ items: [], ready: false }) });
    open();
    expect(await screen.findByText('No run was started from here yet.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'End to end settings' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Start run' })).toBeDisabled();
  });

  it('says when the runs cannot be read', async () => {
    mockApi({ [GET]: { status: 403, body: { error: 'Only the platform team can see the end to end runs.' } } });
    open();
    expect(await screen.findByText('Only the platform team can see the end to end runs.')).toBeInTheDocument();
  });
});
