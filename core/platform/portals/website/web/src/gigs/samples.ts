/** Test data shared by the gig pages' tests. */
import { record } from '@dashapp/platform-ui/testing';
import type { Category, Freelancer, GigList, GigRow, GigSetup } from './model.ts';

export const photo: Category = { id: 'photo', name: 'Photo', description: '', roles: ['Photographer', 'Editor'], active: true };
export const other: Category = { id: 'other', name: 'Other', description: '', roles: [], active: true };
export const old: Category = { id: 'old', name: 'Old', description: '', roles: ['Printer'], active: false };

export const setup: GigSetup = {
  version: 3, open: true, partnerPosts: 'review', revealBy: 'managers', alertEmail: '', intro: 'Work at our fairs', consent: '', standardConsent: 'I agree.',
  categories: [photo, other, old],
};

export const row = (id: string, values: Record<string, unknown> = {}, extra: Partial<GigRow> = {}): GigRow => ({
  gig: record({
    title: 'Shoot our fair', description: 'Bring a camera', category: 'photo', roles: ['Photographer'], city: 'Pune', area: 'Baner', budget: 5000, budgetPer: 'day', openings: 2,
    workStart: '2026-12-20', workEnd: '2026-12-21', status: 'open', postedBy: 'team', ...values,
  }, { id, version: 4 }),
  categoryName: 'Photo', over: false, interests: 1, ...extra,
});

export const list = (rows: GigRow[], extra: Partial<GigList> = {}): GigList => ({
  rows, canReveal: true, setup, boardUrl: 'https://website.test/gigs/acme',
  numbers: { total: rows.length, open: 11, closed: 12, review: 13, interests: 14, freelancers: 15, posters: 16, categories: 17 }, ...extra,
});

export const asha: Freelancer = {
  freelancer: 'f1', name: 'Asha Rao', categories: ['Photo'], skills: ['Photographer', 'Drone'], city: 'Pune', area: 'Baner', bio: 'Ten years of fairs', portfolioUrl: 'https://asha.test',
  experienceYears: 10, available: true, blocked: false, joinedAt: '2026-12-01T10:00:00Z',
};
export const om: Freelancer = { ...asha, freelancer: 'f2', name: 'Om Das', area: '', bio: '', portfolioUrl: '', experienceYears: 0, available: false, blocked: true };
