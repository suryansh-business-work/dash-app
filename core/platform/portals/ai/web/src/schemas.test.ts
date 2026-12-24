import { checkForm } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import { decisionSchema, limitSchemas, monitoringSchema, promptSchema, rateSchema, requestSchema, settingsSchema, testSchema } from './schemas.ts';

/** The messages a schema gives for a value, by field. */
const errors = (...form: Parameters<typeof checkForm>) => checkForm(...form).errors;

const limit = { scope: 'app', target: 'crm', limitUsd: '', limitTokens: '', unlimited: false, note: '' };
const settings = {
  enabled: true, period: 'month', defaultPersonUsd: '5', defaultPersonTokens: '', defaultChannelUsd: '50', exemptFeatures: '',
  emailAdmins: true, emailPeople: false, alertEmails: '', utcOffsetMinutes: '330',
  keepCallsDays: '180', keepTexts: false,
};
const rate = { model: 'gpt', provider: '', inputPer1m: '1', outputPer1m: '2' };
const monitoring = { autoCheck: false,
  chipEnabled: true, chipLabel: '', dialogTitle: '', dialogIntro: '', dialogPoints: '', dialogFootnote: '', dismissLabel: '', scanModel: '',
  imagePromptText: 'Check the image for anything unsafe.',
};
const test = { contactName: '', contactEmail: '', contactPhone: '', subject: '', text: 'hi', replies: '' };

describe('AI form checks', () => {
  it('checks limit amounts and tokens', () => {
    expect(checkForm(limitSchemas.set, limit)).toEqual({ value: { ...limit, limitUsd: null, limitTokens: null }, errors: {} });
    expect(checkForm(limitSchemas.set, { ...limit, limitUsd: 'abc', limitTokens: '0', unlimited: true }).value).toMatchObject({ limitUsd: null, limitTokens: null });
    expect(errors(limitSchemas.set, { ...limit, limitUsd: 'abc' })).toEqual({ limitUsd: 'Enter a number.' });
    expect(errors(limitSchemas.set, { ...limit, limitUsd: '-1' })).toEqual({ limitUsd: 'Enter 0 or more.' });
    expect(errors(limitSchemas.set, { ...limit, limitUsd: '100001' })).toEqual({ limitUsd: 'Enter 100000 or less.' });
    expect(errors(limitSchemas.set, { ...limit, limitTokens: '0' })).toEqual({ limitTokens: 'Enter a whole number of 1 or more.' });
    expect(errors(limitSchemas.set, { ...limit, limitTokens: '1.5' })).toEqual({ limitTokens: 'Enter a whole number of 1 or more.' });
    expect(errors(limitSchemas.set, { ...limit, limitTokens: '1000' })).toEqual({});
  });

  it('needs an amount for extra money', () => {
    expect(errors(limitSchemas.extra, { scope: 'app', target: 'crm', amountUsd: '', note: '' })).toEqual({ amountUsd: 'Enter an amount.' });
    expect(errors(limitSchemas.extra, { scope: 'app', target: 'crm', amountUsd: '0.001', note: '' })).toEqual({ amountUsd: 'Enter 0.01 or more.' });
  });

  it('checks a request for more', () => {
    const reason = 'For the launch week';
    expect(errors(requestSchema, { amountUsd: '', reason })).toEqual({ amountUsd: 'Enter an amount in USD' });
    expect(errors(requestSchema, { amountUsd: '0', reason })).toEqual({ amountUsd: 'Enter at least 0.01 USD' });
    expect(errors(requestSchema, { amountUsd: '200000', reason })).toEqual({ amountUsd: 'The most you can ask for is 100000 USD' });
    expect(errors(requestSchema, { amountUsd: '5', reason })).toEqual({});
  });

  it('checks a decision', () => {
    const base = { answer: 'give', amountUsd: '5', mode: 'this-period', note: '' };
    expect(errors(decisionSchema, base)).toEqual({});
    expect(errors(decisionSchema, { ...base, amountUsd: 'x' })).toEqual({ amountUsd: 'Enter a number.' });
    expect(errors(decisionSchema, { ...base, amountUsd: '0' })).toEqual({ amountUsd: 'Enter 0.01 or more.' });
    expect(errors(decisionSchema, { ...base, amountUsd: '100001' })).toEqual({ amountUsd: 'Enter 100000 or less.' });
    expect(errors(decisionSchema, { ...base, answer: 'decline' })).toEqual({ note: 'Say why you decline.' });
    expect(errors(decisionSchema, { ...base, answer: 'decline', note: 'Not now' })).toEqual({});
  });

  it('checks who a limit is for', () => {
    expect(errors(limitSchemas.reset, { scope: 'person', target: 'asha' })).toEqual({ target: "Enter the person's email." });
    expect(errors(limitSchemas.reset, { scope: 'app', target: 'x'.repeat(61) })).toEqual({ target: 'Enter the app or portal id, e.g. crm.' });
    expect(errors(limitSchemas.reset, { scope: 'app', target: 'crm' })).toEqual({});
  });

  it('checks the limit settings', () => {
    expect(errors(settingsSchema, settings)).toEqual({});
    expect(errors(settingsSchema, { ...settings, defaultPersonTokens: '0' })).toEqual({ defaultPersonTokens: 'Enter a whole number of 1 or more.' });
    expect(errors(settingsSchema, { ...settings, alertEmails: 'a@b.co, nope' })).toEqual({ alertEmails: 'Enter email addresses separated by commas.' });
    expect(errors(settingsSchema, { ...settings, utcOffsetMinutes: '900' })).toHaveProperty('utcOffsetMinutes');
    for (const keepCallsDays of ['34', '731', '1.5']) expect(errors(settingsSchema, { ...settings, keepCallsDays })).toHaveProperty('keepCallsDays');
  });

  it('checks the key of a prompt', () => {
    const prompt = { title: 'Reply', kind: 'feature', key: '', role: 'system', category: 'general', description: '', model: '', status: 'draft', tags: '', prompt: 'Be kind.' };
    expect(errors(promptSchema(true), prompt)).toEqual({ key: 'Give the key the AI feature reads it by.' });
    expect(errors(promptSchema(true), { ...prompt, key: 'Support Reply' })).toHaveProperty('key');
    expect(errors(promptSchema(true), { ...prompt, key: 'support.reply' })).toEqual({});
    expect(errors(promptSchema(true), { ...prompt, kind: 'library' })).toEqual({});
  });

  it('checks a rate card', () => {
    expect(errors(rateSchema, rate)).toEqual({});
    expect(errors(rateSchema, { ...rate, inputPer1m: '-1', outputPer1m: '' })).toEqual({ inputPer1m: 'Cannot be negative', outputPer1m: 'Enter a number' });
    expect(errors(rateSchema, { ...rate, inputPer1m: 'x', outputPer1m: '-2' })).toEqual({ inputPer1m: 'Enter a number', outputPer1m: 'Cannot be negative' });
  });

  it('checks the upload notice points', () => {
    expect(errors(monitoringSchema, { ...monitoring, dialogPoints: 'one\n\ntwo' })).toEqual({});
    expect(errors(monitoringSchema, { ...monitoring, dialogPoints: Array.from({ length: 13 }, (_, i) => `p${i}`).join('\n') })).toEqual({ dialogPoints: 'Use 12 points at most.' });
    expect(errors(monitoringSchema, { ...monitoring, dialogPoints: 'x'.repeat(301) })).toEqual({ dialogPoints: 'Keep each point to 300 characters.' });
  });

  it('checks the test contact email', () => {
    expect(errors(testSchema, test)).toEqual({});
    expect(errors(testSchema, { ...test, contactEmail: 'ravi' })).toEqual({ contactEmail: 'Enter a valid email address' });
    expect(errors(testSchema, { ...test, contactEmail: 'ravi@acme.com' })).toEqual({});
  });
});
