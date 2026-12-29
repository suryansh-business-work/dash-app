/** Accounts, comments and chats for the tests of the social pages. */
import { API } from '../fixtures.ts';
import type { Account, Action, Automation, Chat, Mention, Rule, Saved, Thread } from './api.ts';

export const AT = Date.UTC(2026, 11, 1, 10);
export const SOCIAL = `${API}/social`;
const can = { reply: true, hide: true, remove: true, message: true, private: true, mentions: true, hashtags: true };
const cannot = { reply: false, hide: false, remove: false, message: false, private: false, mentions: false, hashtags: false };
export const account = (more: Partial<Account> = {}): Account => ({
  connection: 'k1', network: 'instagram', name: 'Acme Café', handle: 'acme', url: '', picture: 'https://cdn.x/p.png', label: 'Main page', followers: 1200, posts: 30, status: 'connected', error: '', can, synced: AT,
  webhooks: { possible: true, address: true, signed: true, lastAt: '2026-12-01T09:00:00Z' }, ...more,
});
export const plain = account({ connection: 'k2', network: 'threads', name: '', handle: 'acme.t', picture: '', followers: null, posts: null, status: 'off', can: cannot, synced: null, webhooks: { possible: false, address: false, signed: false, lastAt: null } });
export const action = (more: Partial<Action> = {}): Action => ({
  id: 'a1', kind: 'reply', state: 'waiting', source: 'ai', ruleName: '', network: 'instagram', to: 'Asha', about: 'Are you open?', text: 'Yes, from 9!', picture: '', due: AT, sent: null, error: '', createdAt: '2026-12-01T10:00:00Z', ...more,
});
export const settings: Automation = {
  read: false, answer: false, rules: false, accounts: [], approve: true, sentiments: ['positive'], hide: false, answerChats: false, followUp: false, followAfter: 6, closeAfter: 0, followText: 'Still there, {first_name}?', daily: 50, gap: 24, maxAge: 24, delay: 5, quietOn: false, quietFrom: 21, quietTo: 8, offset: 0,
  hold: ['refund'], stop: ['stop'], guidelines: '', chatHours: 'always', chatFrom: 9, chatTo: 18, tone: '', language: '', knowledge: '', assistantLine: '', pauseChats: true, late: false, since: 0, version: 3,
};
export const rule = (more: Partial<Rule> = {}): Rule => ({ id: 'r1', rev: 2, name: 'Prices', on: true, trigger: 'comment', words: ['price', 'cost'], any: false, posts: [], exact: false, action: 'reply', text: 'See our list', link: '', public: '', accounts: [], approve: false, sentThisWeek: 1, ...more });
export const saved = (more: Partial<Saved> = {}): Saved => ({ id: 's1', rev: 1, title: 'Hours', text: 'We open at 9.', picture: '', ...more });
export const chat = (more: Partial<Chat> = {}): Chat => ({
  id: 'c1', connection: 'k1', network: 'instagram', name: 'Asha', handle: '@asha', picture: '', lastText: 'Hello?', lastAt: AT, unread: 0, waiting: AT, status: 'open', assignee: null, lead: null, leadReason: '', stopped: false, paused: '', judged: null, judgedAt: 0, passedOn: 0, ...more,
});
export const thread = (more: Partial<Thread> = {}): Thread => ({
  chat: chat(), messages: [{ id: 'm2', text: 'Hello?', files: [], out: false, at: AT, sender: '', auto: '' }], more: false, pending: [], window: 'open', account: 'Acme Café', ready: true, limit: 1000, ...more,
});
export const mention = (more: Partial<Mention> = {}): Mention => ({ id: 'n1', network: 'instagram', kind: 'tagged', text: 'Love this place', author: 'asha', url: 'https://x.y/1', picture: 'https://cdn.x/1.png', likes: 4, comments: 2, at: AT, done: false, ...more });
