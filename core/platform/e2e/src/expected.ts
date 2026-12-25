/** Errors a page causes on purpose. Each needs a reason; everything else fails the test. */
export type Expected = { portal?: string; problem: RegExp; reason: string };

export const expected: readonly Expected[] = [
  // Integrations does not run in this check, so what a page asks it (the Slack workspace, the Drive) is refused, and the page says so.
  { portal: 'support', problem: /^answer: GET \/support\/alert-rules\/channels 502$/, reason: 'The Slack channels of an alert rule are read through Integrations' },
  { portal: 'tech', problem: /^answer: GET \/tech\/builds\/channels 502$/, reason: 'The Slack channels of the build messages are read through Integrations' },
  { portal: 'marketing', problem: /^answer: GET \/drive\/(drives|files\?.*) 502$/, reason: 'The Google Drive is read through Integrations' },
  { portal: 'crm', problem: /^answer: GET \/crm\/mail 502$/, reason: 'The mailboxes of the team are read through Integrations' },
  // A provider nobody has chosen what to read from answers 400 "Nothing to read yet", and the page tells how to choose.
  { portal: 'analytics', problem: /^answer: GET \/analytics\/outside\/(google|stores|code)(\?.*)? 400$/, reason: 'No property, app or project is chosen in a new organization' },
  // "My seller pages" is for the shop's sellers; the owner is staff, and the page says to open Sellers instead.
  { portal: 'ecomm', problem: /^answer: GET \/shop\/seller 403$/, reason: 'The owner is not one of the shop\'s sellers' },
];
