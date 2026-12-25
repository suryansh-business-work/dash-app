/** Payroll rules as the server answers them, for tests. */
import type { PayRules, Scheme, TaxTable } from './rules.ts';

export const pension: Scheme = {
  id: 'd1', name: 'Pension', how: 'percent', base: 'basic', lines: [], employee: 5, employer: 8, bands: [], ceiling: 15000, limit: 50000,
  countries: ['ca'], employmentTypes: ['full-time'], from: '2026-01', until: '2026-12', beforeTax: true, rounding: 'whole', active: true,
};
export const levy: Scheme = {
  ...pension, id: 'd2', name: 'City levy', how: 'bands', base: 'lines', lines: ['Basic', 'HRA'], employee: 0, employer: 0, bands: [{ upTo: 10000, employee: 0, employer: 0 }, { upTo: null, employee: 200, employer: 0 }],
  ceiling: null, limit: null, countries: [], employmentTypes: [], from: '', until: '', beforeTax: false, rounding: 'cent', active: false,
};
export const table: TaxTable = {
  id: 't1', name: 'Standard', year: 2026, slabs: [{ upTo: 300000, percent: 0 }, { upTo: null, percent: 20 }], standardDeduction: 50000, rebateLimit: 0, rebateMax: 0, cess: 4, active: true,
};
export const payRules = (more: Partial<PayRules> = {}): PayRules => ({
  version: 3,
  payTypes: [
    { id: 'p1', name: 'Monthly salary', basis: 'month', active: true, uses: 4 }, { id: 'p2', name: 'Hourly', basis: 'hour', active: true, uses: 0 },
    { id: 'p3', name: 'Day rate', basis: 'day', active: true, uses: 0 }, { id: 'p4', name: 'Old stipend', basis: 'fixed', active: false, uses: 1 },
  ],
  marks: [{ mark: 'present', label: 'Present', part: 1 }, { mark: 'half-day', label: 'Half day', part: 0.5 }],
  deductions: [pension, levy],
  tax: { mode: 'slabs', label: 'Income tax', percent: 0, regime: 'Standard', startMonth: 4, rounding: 'whole' },
  taxTables: [table],
  log: [{ at: '2026-12-01T10:00:00Z', by: 'hr@acme.com', what: 'Pension changed' }],
  starter: null, currency: 'INR', taxYear: 2026, month: '2026-12',
  employmentTypes: [{ value: 'full-time', label: 'Full-time' }], countries: [{ value: 'ca', label: 'Canada' }],
  ...more,
});
