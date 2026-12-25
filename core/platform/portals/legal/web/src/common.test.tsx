import { Form, useSchemaForm, y } from '@dashapp/platform-ui';
import { checkForm, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { isSigned, num, str } from './api.ts';
import { Confirm, OptionField, toneOf, useLabel, useModule } from './common.tsx';
import { custom } from './custom.tsx';
import { definition, member, nda, signedNda } from './fixtures.ts';
import { answerSchema, appealSchema, askSchema, grievanceSchema, phoneOk, policySchema, settingsSchema } from './schemas.ts';

function Label({ value }: Readonly<{ value: unknown }>) {
  const label = useLabel('appeals', 'reason');
  return <span>[{label(value)}]</span>;
}

function Plain({ value }: Readonly<{ value: unknown }>) {
  const label = useLabel('appeals', 'message');
  return <span>({label(value)})</span>;
}

function Choices() {
  const form = useSchemaForm(y.object(), { defaultValues: { reason: '', nope: '' } });
  return <Form form={form}><OptionField module="appeals" field="reason" /><OptionField module="appeals" field="nope" /></Form>;
}

function Missing() {
  useModule('nothing');
  return null;
}

describe('Shared pieces', () => {
  it('registers every custom section of the portal', () => {
    expect(Object.keys(custom).sort()).toEqual(['acceptance-log', 'appeals', 'consents', 'content-checks', 'contracts', 'documents', 'grievance-officer', 'grievances', 'paper-groups', 'policies', 'reports', 'requests', 'risk-overview', 'settings', 'signatures', 'templates', 'types']);
  });

  it('labels a select value, keeps an unknown text and blanks anything else', () => {
    renderPage(<><Label value="incorrect" /><Label value="made-up" /><Label value={7} /></>, { definition, session: member });
    expect(screen.getByText('[This is a mistake]')).toBeInTheDocument();
    expect(screen.getByText('[made-up]')).toBeInTheDocument();
    expect(screen.getByText('[]')).toBeInTheDocument();
  });

  it('keeps the text of a field that has no options', () => {
    renderPage(<Plain value="Free text" />, { definition, session: member });
    expect(screen.getByText('(Free text)')).toBeInTheDocument();
  });

  it('refuses a module the portal does not have', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    expect(() => renderPage(<Missing />, { definition, session: member })).toThrow('The Legal portal has no nothing module');
  });

  it('labels an option field by its field, or by its key when the field is unknown', async () => {
    renderPage(<Choices />, { definition, session: member });
    await userEvent.click(screen.getByRole('combobox', { name: /nope/ }));
    expect(screen.queryAllByRole('option')).toHaveLength(0);
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('combobox', { name: /Appeal reason/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'This is a mistake' }));
    expect(screen.getByRole('combobox', { name: /Appeal reason/ })).toHaveTextContent('This is a mistake');
  });

  it('confirms before acting', async () => {
    const onConfirm = vi.fn(async () => {});
    renderPage(<Confirm title="Sure?" confirmLabel="Go" danger onConfirm={onConfirm} onClose={() => {}}>It cannot be undone.</Confirm>, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('It cannot be undone.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Go' }));
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it('tones the statuses it knows', () => {
    expect(toneOf('status', 'signed')).toBe('good');
    expect(toneOf('status', 'whatever')).toBeUndefined();
  });

  it('reads record values safely', () => {
    expect(str('a')).toBe('a');
    expect(str(1)).toBe('');
    expect(num(2)).toBe(2);
    expect(num(Number.NaN)).toBeNull();
    expect(num('2')).toBeNull();
    expect(isSigned(signedNda)).toBe(true);
    expect(isSigned(nda)).toBe(false);
  });
});

describe('Form rules', () => {
  const policy = {
    title: 'Privacy', slug: 'privacy', category: 'privacy', policyType: '', revision: '', status: 'draft', requiresAcceptance: true,
    sortOrder: '', effectiveDate: '', nextReview: '', owner: '', url: '', content: '',
  };

  it('takes a policy link only with http(s)', () => {
    expect(policySchema.isValidSync({ ...policy, url: 'https://acme.com/privacy' })).toBe(true);
    expect(policySchema.isValidSync({ ...policy, url: 'acme.com' })).toBe(false);
    expect(policySchema.isValidSync({ ...policy, sortOrder: 'x' })).toBe(false);
  });

  it('wants the words of a consent', () => {
    expect(checkForm(policySchema, { ...policy, category: 'consent' }).errors).toEqual({ content: 'Consent text is required' });
  });

  it('needs a phone for a grievance that did not come by email, and checks one given', () => {
    const g = { name: 'Ravi', email: 'ravi@x.com', phone: '', address: '', supportTicketRef: '', subject: 'Refund', description: 'No refund', raisedVia: 'email' };
    expect(grievanceSchema.isValidSync(g)).toBe(true);
    expect(grievanceSchema.isValidSync({ ...g, raisedVia: 'phone' })).toBe(false);
    expect(grievanceSchema.isValidSync({ ...g, raisedVia: 'phone', phone: '+91 98765 43210' })).toBe(true);
    expect(phoneOk('1234567890123456')).toBe(false);
  });

  it('needs a reason to decline a request', () => {
    expect(checkForm(answerSchema, { status: 'declined' }).errors).toEqual({ answer: 'Say why the request is declined' });
    expect(checkForm(answerSchema, { status: 'done' }).errors).toEqual({});
  });

  it('asks somebody at least, or everyone', () => {
    expect(checkForm(askSchema(true), { people: ' ', everyone: false }).errors).toEqual({ people: 'Add at least one person' });
    expect(checkForm(askSchema(true), { people: '', everyone: true }).value).toMatchObject({ people: [], everyone: true });
  });

  it('keeps one way of signing', () => {
    const ways = { alertEmails: '', expiryDays: '30', reminderDays: '0', renewalDays: '30', allowDraw: false, allowType: false, allowUpload: false };
    expect(checkForm(settingsSchema, ways).errors).toEqual({ allowDraw: 'Allow at least one way of signing' });
    expect(checkForm(settingsSchema, { ...ways, allowUpload: true }).value).toMatchObject({ alertEmails: [], reminderDays: 0 });
  });

  it('takes appeal points only above zero', () => {
    const a = { subject: 'S', account: '', accountType: 'customer', appellantName: '', appellantEmail: 'c@x.com', action: 'deduction', points: '0', remark: '', actionDate: '', reason: 'incorrect', message: 'm' };
    expect(appealSchema.isValidSync(a)).toBe(false);
    expect(appealSchema.isValidSync({ ...a, points: '3', actionDate: '2026-12-01' })).toBe(true);
    expect(appealSchema.isValidSync({ ...a, points: '', actionDate: 'yesterday' })).toBe(false);
  });
});
