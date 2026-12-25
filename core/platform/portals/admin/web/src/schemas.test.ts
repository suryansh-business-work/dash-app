import { checkForm } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import { accessSchema, addressSchema, badgeSchema, brandingSchema, categorySchema, giveSchema, isEmail, isHttpUrl, keyOf, TOKENS } from './schemas.ts';

const badge = { title: 'Helper', description: '', condition: 'manual', threshold: null, role: null, category: null, active: true, image: [] };
const none = Object.fromEntries(Object.keys(TOKENS).map((name) => [name, '']));
const branding = {
  appName: 'Acme', tagline: '', primaryColor: '', accentColor: '', primaryColorDark: '', accentColorDark: '', colorMode: 'system', fontFamily: 'inter', supportEmail: '', supportPhone: '',
  website: '', termsUrl: '', privacyUrl: '', emailFooter: '', tokens: { light: none, dark: none }, logo: [], logoDark: [], favicon: [], loginBackground: [], emailLogo: [], appIcon: [], appSplash: [],
};

describe('Admin form rules', () => {
  it('asks for portals only for a plain member, and for a reason always', () => {
    const ask = { email: ' Asha@Acme.com ', name: '', role: 'member', portals: [] as string[], reason: 'ok' };
    expect(checkForm(accessSchema, ask).errors).toEqual({ reason: 'Say why, in a few words', portals: 'Choose at least one portal' });
    expect(checkForm(accessSchema, { ...ask, role: 'admin', reason: 'Leads the team' }).value).toMatchObject({ email: 'asha@acme.com' });
    expect(checkForm(accessSchema, { ...ask, role: 'boss' }).errors).toHaveProperty('role');
  });

  it('accepts only web addresses with a host', () => {
    expect(isHttpUrl('https://acme.com')).toBe(true);
    expect(isHttpUrl('http://acme.com/terms')).toBe(true);
    expect(isHttpUrl('ftp://acme.com')).toBe(false);
    expect(isHttpUrl('not a url')).toBe(false);
    expect(isEmail('a@b.co')).toBe(true);
    expect(isEmail('a@b')).toBe(false);
  });

  it('makes a key from a name', () => {
    expect(keyOf('Café Owners!')).toBe('cafe-owners');
  });

  it('asks a badge only for what its condition needs', () => {
    expect(checkForm(badgeSchema, badge).errors).toEqual({});
    const tenure = checkForm(badgeSchema, { ...badge, condition: 'tenure-days', threshold: 1.5 });
    expect(tenure.errors).toEqual({ threshold: 'Enter a whole number from 1 to 100000' });
    expect(checkForm(badgeSchema, { ...badge, condition: 'tenure-days', threshold: 30 }).errors).toEqual({});
    const category = checkForm(badgeSchema, { ...badge, condition: 'category-activity', threshold: 3 });
    expect(category.errors).toEqual({ category: 'Choose the category' });
    expect(checkForm(badgeSchema, { ...badge, condition: 'category-activity', threshold: 3, category: 'c1' }).errors).toEqual({});
    expect(checkForm(badgeSchema, { ...badge, condition: 'role-granted', role: 'r1' }).errors).toEqual({});
  });

  it('takes an icon by name or by address, and nothing that runs', () => {
    const card = { name: 'Arts', description: '', icon: 'brush', iconDark: '', sortOrder: '', active: true, image: [], gallery: [] };
    expect(checkForm(categorySchema, card).value).toMatchObject({ sortOrder: 0 });
    expect(checkForm(categorySchema, { ...card, iconDark: 'https://acme.com/a.png' }).errors).toEqual({});
    expect(Object.keys(checkForm(categorySchema, { ...card, icon: 'javascript:alert(1)' }).errors)).toEqual(['icon']);
  });

  it('asks who gets a badge and why', () => {
    expect(Object.keys(checkForm(giveSchema, { badge: '', email: '', reason: '' }).errors).sort()).toEqual(['badge', 'email', 'reason']);
  });

  it('checks the support email of the branding', () => {
    const wrong = checkForm(brandingSchema, { ...branding, supportEmail: 'help' });
    expect(wrong.errors).toEqual({ supportEmail: 'Enter a valid email address' });
    expect(checkForm(brandingSchema, { ...branding, supportEmail: 'help@acme.com', website: 'https://acme.com' }).errors).toEqual({});
  });
});

describe('Address rules', () => {
  const address = { label: '', name: '', phone: '', line1: '12 Park Road', line2: '', landmark: '', city: 'Lucknow', state: '', postalCode: '', country: '', lat: '', lng: '', placeId: '', isDefault: false };

  it('needs the street and the city, and keeps the rest optional', () => {
    expect(checkForm(addressSchema, address).errors).toEqual({});
    expect(checkForm(addressSchema, { ...address, line1: ' ', city: '' }).errors).toEqual({ line1: 'Write the house and street.', city: 'Write the city.' });
  });

  it('checks the number, the postal code and the place', () => {
    expect(checkForm(addressSchema, { ...address, phone: '+91 98765 43210', postalCode: 'SW1A 1AA', placeId: 'abc' }).errors).toEqual({});
    const bad = checkForm(addressSchema, { ...address, phone: '12', postalCode: '1', placeId: 'two words' }).errors;
    expect(bad).toEqual({ phone: expect.any(String), postalCode: expect.any(String), placeId: 'This place id is not valid.' });
    expect(checkForm(addressSchema, { ...address, phone: 'call me' }).errors).toHaveProperty('phone');
  });

  it('wants both halves of a pin, or none', () => {
    expect(checkForm(addressSchema, { ...address, lat: '26.85', lng: '80.95' }).errors).toEqual({});
    expect(checkForm(addressSchema, { ...address, lat: '26.85' }).errors).toEqual({ lat: 'Give both the latitude and the longitude, or neither.' });
    expect(checkForm(addressSchema, { ...address, lat: '95', lng: '181' }).errors).toEqual({ lat: 'Latitude is a number from -90 to 90.', lng: 'Longitude is a number from -180 to 180.' });
    expect(checkForm(addressSchema, { ...address, lat: 'north', lng: '1' }).errors).toHaveProperty('lat');
  });
});
