import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { when } from './common.tsx';
import { API, FAILED, pageOf, show } from './fixtures.ts';
import { Flows } from './Flows.tsx';
import { starter } from './flowKinds.tsx';

const LIST = `${API}/m/flows`;
const RUNS = `${API}/m/flow-runs`;
const RUN = `${API}/flows/w1/run`;
const CANCEL = `${API}/runs/r1/cancel`;
const DONE = '2026-12-02T10:00:00Z';
const flow = record({ name: 'Price mail', channel: 'email', status: 'active', trigger: 'manual', graph: JSON.stringify(starter()), testMode: true, testContacts: ['dev@acme.com'] }, { id: 'w1' });
const live = record({
  title: 'Price mail with Ravi', mode: 'live', status: 'waiting-delay', contactName: 'Ravi',
  transcript: JSON.stringify([{ node: 'mail', kind: 'send_email', exit: 'next', note: 'Sent to ravi@shop.com: Prices', at: DONE }]),
}, { id: 'r1' });

/** Opens the flow in the builder, with these answers of the server. */
async function builder(answers: Record<string, unknown> = {}) {
  const api = mockApi({ [`GET ${LIST}`]: pageOf([flow]), [`GET ${RUNS}`]: pageOf([live]), ...answers });
  show(<Flows title="Flows" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Price mail' }));
  return api;
}

async function openDialog(button: string) {
  await userEvent.click(screen.getByRole('button', { name: button }));
  return within(screen.getByRole('dialog'));
}

const openRun = async () => {
  await userEvent.click(await screen.findByText('Ravi'));
  return within(screen.getByRole('dialog'));
};

describe('Running a flow', () => {
  it('starts a run for a contact and reads the runs again', async () => {
    const api = await builder({ [`POST ${RUN}`]: live });
    const dialog = await openDialog('Run now');
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await dialog.findByText('Enter an email address.')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/Contact email/), 'ravi@shop.com');
    await userEvent.type(dialog.getByLabelText('Contact name'), 'Ravi');
    await userEvent.type(dialog.getByLabelText('Message'), 'What does it cost?');
    const before = api.to(`GET ${RUNS}`).length;
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await screen.findByText('The flow is running. Follow it under Latest runs.')).toBeInTheDocument();
    expect(api.to(`POST ${RUN}`)[0]?.body).toEqual({ contactEmail: 'ravi@shop.com', contactName: 'Ravi', text: 'What does it cost?' });
    await waitFor(() => expect(api.to(`GET ${RUNS}`).length).toBeGreaterThan(before));
  });

  it('marks the steps that cannot run for real', async () => {
    await builder({ [`POST ${RUN}`]: { status: 422, body: { error: 'Some steps of this flow cannot run for real yet.', issues: [{ node: null, message: 'Write a subject and a text' }] } } });
    const dialog = await openDialog('Run now');
    await userEvent.type(dialog.getByLabelText(/Contact email/), 'ravi@shop.com');
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await screen.findByText('Some steps of this flow cannot run for real yet.')).toBeInTheDocument();
    expect(screen.getByText('Write a subject and a text')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps the form open when the server refuses the contact', async () => {
    await builder({ [`POST ${RUN}`]: { status: 422, body: { error: 'Check the form.', fields: { contactEmail: 'The flow is in test mode.' } } } });
    const dialog = await openDialog('Run now');
    await userEvent.type(dialog.getByLabelText(/Contact email/), 'ravi@shop.com');
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await dialog.findByText('The flow is in test mode.')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when the server cannot be reached', async () => {
    await builder({ [`POST ${RUN}`]: FAILED });
    const dialog = await openDialog('Run now');
    await userEvent.type(dialog.getByLabelText(/Contact email/), 'ravi@shop.com');
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await dialog.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
  });

  it('runs only a flow that is on', async () => {
    await builder({ [`GET ${LIST}`]: pageOf([{ ...flow, values: { ...flow.values, status: 'draft', trigger: 'inbound-email' } }]) });
    expect(screen.queryByRole('button', { name: 'Run now' })).not.toBeInTheDocument();
    expect(screen.getByText(/every email a person writes to the mailbox of its trigger starts it/)).toBeInTheDocument();
  });
});

describe("Running a WhatsApp flow", () => {
  it("starts a run for a WhatsApp number", async () => {
    const chat = { ...flow, values: { ...flow.values, channel: "whatsapp", trigger: "inbound-message" } };
    const api = await builder({ [`GET ${LIST}`]: pageOf([chat]), [`POST ${RUN}`]: live });
    const dialog = await openDialog("Run now");
    await userEvent.click(dialog.getByRole("button", { name: "Run now" }));
    expect(await dialog.findByText("Enter the contact's WhatsApp number.")).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/Contact WhatsApp number/), "919800000000");
    await userEvent.type(dialog.getByLabelText("Message"), "Price?");
    await userEvent.click(dialog.getByRole("button", { name: "Run now" }));
    expect(await screen.findByText("The flow is running. Follow it under Latest runs.")).toBeInTheDocument();
    expect(api.to(`POST ${RUN}`)[0]?.body).toEqual({ contactPhone: "919800000000", contactName: "", text: "Price?" });
  });
});

describe('Running a WhatsApp flow', () => {
  it('starts a run for a WhatsApp number', async () => {
    const chat = { ...flow, values: { ...flow.values, channel: 'whatsapp', trigger: 'inbound-message' } };
    const api = await builder({ [`GET ${LIST}`]: pageOf([chat]), [`POST ${RUN}`]: live });
    const dialog = await openDialog('Run now');
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await dialog.findByText("Enter the contact's WhatsApp number.")).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/Contact WhatsApp number/), '919800000000');
    await userEvent.type(dialog.getByLabelText('Message'), 'Price?');
    await userEvent.click(dialog.getByRole('button', { name: 'Run now' }));
    expect(await screen.findByText('The flow is running. Follow it under Latest runs.')).toBeInTheDocument();
    expect(api.to(`POST ${RUN}`)[0]?.body).toEqual({ contactPhone: '919800000000', contactName: '', text: 'Price?' });
  });
});

describe('Test mode', () => {
  it('changes who the flow may run for', async () => {
    const fresh = { ...flow, version: 7 };
    const saved = { ...fresh, values: { ...flow.values, testMode: false } };
    const api = await builder({ [`GET ${LIST}/w1`]: fresh, [`PUT ${LIST}/w1`]: saved });
    const dialog = await openDialog('Test mode: on');
    const contacts = dialog.getByLabelText('Test contacts');
    expect(contacts).toHaveValue('dev@acme.com');
    await userEvent.type(contacts, '{enter}asha@acme.com');
    await userEvent.click(dialog.getByRole('switch', { name: 'Test mode' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByRole('button', { name: 'Test mode: off' })).toBeInTheDocument();
    expect(api.to(`PUT ${LIST}/w1`)[0]?.body).toEqual({ version: 7, values: { ...flow.values, testMode: false, testContacts: ['dev@acme.com', 'asha@acme.com'] } });
  });

  it('takes 50 contacts at most', async () => {
    await builder({ [`GET ${LIST}`]: pageOf([{ ...flow, values: { ...flow.values, testContacts: Array.from({ length: 51 }, (_, i) => `p${i}@acme.com`) } }]) });
    const dialog = await openDialog('Test mode: on');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('List 50 contacts at most.')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('A live run', () => {
  it('shows each step with its time, and can be cancelled', async () => {
    const api = await builder({ [`POST ${CANCEL}`]: live });
    const drawer = await openRun();
    expect(within(drawer.getByRole('list', { name: 'Step by step' })).getByText(`1. mail · ${when(DONE)}`)).toBeInTheDocument();
    await userEvent.click(drawer.getByRole('button', { name: 'Cancel run' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Keep it' }));
    expect(api.to(`POST ${CANCEL}`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Keep it' })).not.toBeInTheDocument());
    await userEvent.click(await drawer.findByRole('button', { name: 'Cancel run' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Cancel this run?' })).getByRole('button', { name: 'Cancel run' }));
    expect(await screen.findByText('The run is cancelled.')).toBeInTheDocument();
    expect(api.to(`POST ${CANCEL}`)).toHaveLength(1);
  });

  it('says when a run could not be cancelled', async () => {
    await builder({ [`POST ${CANCEL}`]: { status: 409, body: { error: 'This run has ended already.' } } });
    const drawer = await openRun();
    await userEvent.click(drawer.getByRole('button', { name: 'Cancel run' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Cancel this run?' })).getByRole('button', { name: 'Cancel run' }));
    expect(await screen.findByText('This run has ended already.')).toBeInTheDocument();
  });

  it('shows who cancelled a run that has ended, and any other record of its steps', async () => {
    const ended = record({ ...live.values, status: 'cancelled', error: 'Cancelled by dev@acme.com', finishedAt: DONE, transcript: '{"steps":1}' }, { id: 'r1' });
    await builder({ [`GET ${RUNS}`]: pageOf([ended]) });
    const drawer = await openRun();
    expect(drawer.getByText('Cancelled by dev@acme.com')).toBeInTheDocument();
    expect(drawer.getByText(/"steps": ?1/)).toBeInTheDocument();
    expect(drawer.queryByRole('button', { name: 'Cancel run' })).not.toBeInTheDocument();
  });
});
