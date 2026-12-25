/** Ready-made website campaigns to start from; every word can be changed before it is started. */
import { newCampaign, newVariant, type CampaignInput } from './api.ts';

type Start = { label: string; about: string; campaign: () => CampaignInput };
const of = (kind: string, name: string, variant: object, more: Partial<CampaignInput> = {}): CampaignInput => ({ ...newCampaign(kind), name, variants: [{ ...newVariant(), ...variant }], ...more });
const asks = (kind: string, more: object) => ({ ...newCampaign(kind).form, on: true, ...more });

export const STARTS: Record<string, Start> = {
  news: {
    label: 'Newsletter sign-up', about: 'A pop-up after 15 seconds that asks for an email address.',
    campaign: () => of('popup', 'Newsletter sign-up', { title: 'Be the first to know', text: 'New things and offers, once or twice a month.', buttonLabel: 'Sign me up' }, { trigger: 'delay', triggerValue: 15, form: asks('popup', { askName: false }) }),
  },
  leaving: {
    label: 'Offer before they leave', about: 'A pop-up when a visitor is about to go, not on the pages where people pay.',
    campaign: () => of('popup', 'Offer before they leave', { title: 'Before you go', text: 'Take 10% off your first order with the code WELCOME10.', buttonLabel: 'Use it', buttonLink: '/' }, { trigger: 'exit', exceptPages: ['/cart*', '/checkout*'] }),
  },
  bar: {
    label: 'Announcement bar', about: 'One line at the top of every page.',
    campaign: () => of('bar', 'Announcement', { title: 'We are open on Sundays now', buttonLabel: 'Opening hours', buttonLink: '/contact' }, { againHours: 24 }),
  },
  lastDays: {
    label: 'Last days of an offer', about: 'A bar at the bottom that counts down. Give it the day it ends.',
    campaign: () => of('bottom', 'Last days', { title: 'The sale ends soon', buttonLabel: 'Shop', buttonLink: '/sale' }, { countdown: true, againHours: 24 }),
  },
  call: {
    label: 'Call me back', about: 'A corner card that asks for a name and a phone number.',
    campaign: () => of('card', 'Call me back', { title: 'Questions?', text: 'Leave your number and we call you back.', buttonLabel: 'Call me back' }, { trigger: 'scroll', triggerValue: 50, form: asks('card', { askPhone: true, askMessage: true, consent: 'Call me back about my question.' }) }),
  },
  season: {
    label: 'Season of the year', about: 'A colour and a ribbon for some days, every year.',
    campaign: () => of('look', 'Season', { title: 'Happy holidays', text: 'Thank you for a good year.' }, { accent: '#14532d' }),
  },
};
