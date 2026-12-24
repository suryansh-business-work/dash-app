/** Sample answers of the Salon server, and a visit to a page of the portal. */
export { answer, click, find, here, late, list, pick, rec, refused, type } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { list, opener, rec } from '@dashapp/platform-ui/testing';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { AppointmentPage, AppointmentValues, Line } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/salon';
export const M = '/api/o/acme/m';

/** A moment of 28 December in the browser's zone. */
export const at = (time: string): string => new Date(`2026-12-28T${time}:00`).toISOString();

export const line = (id: string, change: Partial<Line> = {}): Line => ({
  id, appointment: 'a1', service: 's1', what: 'Haircut', staff: 'p1', staffName: 'Asha', startsAt: at('10:00'), endsAt: at('10:30'), status: 'open', price: 500, net: 500, covered: 'client', ...change,
});
export const page = (values: Partial<AppointmentValues> = {}, change: Partial<AppointmentPage> = {}): AppointmentPage => ({
  appointment: rec('a1', {
    number: 'S1001', client: 'c1', clientName: 'Ida Moe', branch: 'b1', what: 'Haircut, Facial', startsAt: at('10:00'), endsAt: at('11:15'), status: 'booked', bookedBy: 'phone', subtotal: 1300, discount: 0,
    total: 1300, tip: 0, paid: 0, due: 1300, payment: 'unpaid', ...values,
  }) as unknown as AppointmentPage['appointment'],
  lines: [line('l1'), line('l2', { what: 'Facial', service: 's2', staff: 'p2', staffName: 'Bela', startsAt: at('10:30'), endsAt: at('11:15'), price: 800, net: 800 })],
  payments: [], ...change,
});

const CHOICES = {
  [`GET ${M}/branches`]: list(rec('b1', { name: 'Main' }), rec('b2', { name: 'Mall' })),
  [`GET ${M}/services`]: list(rec('s1', { name: 'Haircut' }), rec('s2', { name: 'Facial' })),
  [`GET ${M}/staff`]: list(rec('p1', { name: 'Asha' }), rec('p2', { name: 'Bela' })),
  [`GET ${M}/clients`]: list(rec('c1', { name: 'Ida Moe', phone: '+91 98765 43210' })),
  [`GET ${M}/packages`]: list(rec('k1', { name: '5 cuts' })),
  [`GET ${M}/memberships`]: list(rec('m1', { name: 'Club' })),
};

export const open = opener(portal as PortalDefinition, CHOICES);
