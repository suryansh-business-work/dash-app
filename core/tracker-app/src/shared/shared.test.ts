import { afterEach, describe, expect, it } from 'vitest';
import { contrast, isColor, textOn, withOpacity } from './contrast.ts';
import { isMap, isOurs, mapOf, supportLabel, supportTarget } from './links.ts';
import { setTexts, t, tn } from './texts.ts';
import { addDays, addMonths, clockTime, dayIn, monthOf, partsIn, timer, weekStart } from './time.ts';

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;

describe('time', () => {
  it('writes durations like a clock and never below zero', () => {
    expect(clockTime(7 * HOUR + 5 * MINUTE + 59 * SECOND)).toBe('7:05');
    expect(clockTime(-HOUR)).toBe('0:00');
    expect(timer(26 * HOUR + 3 * MINUTE + 9 * SECOND)).toBe('26:03:09');
    expect(timer(-1)).toBe('0:00:00');
  });

  it('counts days, weeks and months over every border', () => {
    expect(addDays('2026-12-31', 1)).toBe('2027-01-01');
    expect(addDays('2028-03-01', -1)).toBe('2028-02-29');
    expect(monthOf('2026-02-14')).toEqual({ from: '2026-02-01', to: '2026-02-28' });
    expect(monthOf('2026-12-31')).toEqual({ from: '2026-12-01', to: '2026-12-31' });
    expect(addMonths('2026-12-31', 2)).toBe('2027-02-01');
    expect(addMonths('2026-01-31', -1)).toBe('2025-12-01');
    expect(weekStart('2026-09-21')).toBe('2026-09-21');
    expect(weekStart('2026-09-27')).toBe('2026-09-21');
  });

  it('knows the day and the time of day in another time zone', () => {
    const at = Date.UTC(2026, 8, 21, 23, 30);
    expect(dayIn(at, 'UTC')).toBe('2026-09-21');
    expect(dayIn(at, 'Asia/Tokyo')).toBe('2026-09-22');
    expect(partsIn(Date.UTC(2026, 8, 21), 'UTC')).toMatchObject({ hour: '00', minute: '00', weekday: 'Mon' });
  });

  it('uses the time zone of the computer for a name it does not know', () => {
    const at = Date.UTC(2026, 8, 21, 12);
    expect(dayIn(at, 'Nowhere/Land')).toBe(dayIn(at, new Intl.DateTimeFormat().resolvedOptions().timeZone));
  });
});

describe('contrast', () => {
  it('measures like WCAG', () => {
    expect(contrast('#000000', '#ffffff')).toBeCloseTo(21);
    expect(contrast('#ffffff', '#000000')).toBeCloseTo(21);
    expect(contrast('#767676', '#ffffff')).toBeGreaterThan(4.5);
  });

  it.each(['#ffc107', '#4a1fb8', '#777777', '#ffffff', '#000000', '#d10f49', '#00ff00'])('finds a readable text colour on %s', (color) => {
    expect(contrast(color, textOn(color))).toBeGreaterThanOrEqual(4.5);
  });

  it('accepts six digits and nothing else as a colour', () => {
    expect(isColor('#A1b2C3')).toBe(true);
    for (const value of ['red', '#fff', '#12345g', '#1234567', 'url(x)', null, 5]) expect(isColor(value)).toBe(false);
    expect(withOpacity('#ff8000', 0.5)).toBe('rgb(255 128 0 / 0.5)');
  });
});

describe('links', () => {
  it('opens only pages of dashapp.cloud over https', () => {
    for (const address of ['https://dashapp.cloud', 'https://app.dashapp.cloud/login/acme?next=%2F', 'https://tracker.dashapp.cloud/o/acme']) expect(isOurs(address)).toBe(true);
    const others = ['http://app.dashapp.cloud', 'https://dashapp.cloud.example.com', 'https://evildashapp.cloud', 'https://dashapp.cloud@example.com', 'https://x@app.dashapp.cloud',
      'https://app.dashapp.cloud:8443', 'file:///C:/Windows/system32/calc.exe', 'ms-settings:privacy', 'javascript:alert(1)', 'not an address'];
    for (const address of others) expect(isOurs(address)).toBe(false);
  });

  it('lets a press on the support contact write a mail or open our own page only', () => {
    expect(supportTarget('help@acme.example')).toBe('mailto:help@acme.example');
    expect(supportTarget('mailto:help@acme.example')).toBe('mailto:help@acme.example');
    expect(supportTarget('https://help.dashapp.cloud/')).toBe('https://help.dashapp.cloud/');
    for (const other of ['https://acme.example/help', 'mailto:a@b.c?body=x', 'tel:+123', '']) expect(supportTarget(other)).toBeNull();
    expect(supportLabel('mailto:help@acme.example')).toBe('help@acme.example');
    expect(supportLabel('https://acme.example/')).toBe('acme.example');
  });
});

describe('texts', () => {
  afterEach(() => setTexts(null));

  it('fills in values and picks the form for one and for many', () => {
    expect(t('settings.version', { version: '1.2.3' })).toContain('1.2.3');
    expect(tn('waiting.intervals', 1)).toBe('1 piece of time');
    expect(tn('waiting.intervals', 4)).toBe('4 pieces of time');
  });

  it('uses another language and stays English where that has a hole', () => {
    setTexts({ 'app.cancel': 'Abbrechen' });
    expect(t('app.cancel')).toBe('Abbrechen');
    expect(t('app.close')).toBe('Close');
  });
});

describe('a map', () => {
  it('is a page with one pin, and no other address passes for it', () => {
    expect(isMap(mapOf(-33.9, 151.2))).toBe(true);
    for (const address of ['https://www.openstreetmap.org/', 'https://www.openstreetmap.org.evil.test/?mlat=1&mlon=2#map=16/1/2', `${mapOf(1, 2)}/x`]) expect(isMap(address)).toBe(false);
  });
});
