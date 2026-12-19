// AI-native copy: the home section, the agent demo and /ai. Every claim is a behaviour of the portals in
// core/platform (see the README of the portal named beside it); the demo conversations are illustrative.
import type { IconName } from './site';

export const AI_HREF = '/ai';

// ---- What AI-native means: three places agents work. ----
export const PILLARS = [
  {
    id: 'build', icon: 'code', title: 'Agents build the software',
    body: 'Agents write the plan, the code and the tests to our engineering standards. An engineer reviews each change before it merges.',
    agent: 'Plan, code, tests', person: 'Review and release',
  },
  {
    id: 'run', icon: 'bolt', title: 'Agents run the routine',
    body: 'They reply to customers, sort requests, draft emails and move work along in the portals that come with your app.',
    agent: 'Replies, sorting, drafts', person: 'Exceptions and decisions',
  },
  {
    id: 'connect', icon: 'layers', title: 'Your own AI plugs in',
    body: 'Every portal is an MCP server. Connect Claude, ChatGPT or Cursor, and it works with the access you have and no more.',
    agent: 'Reads and prepares', person: 'Allows changes',
  },
] as const satisfies readonly { id: string; icon: IconName; title: string; body: string; agent: string; person: string }[];

// ---- Agent demo (illustrative). `who` sets the side and colour of a line. ----
export type Who = 'customer' | 'agent' | 'person' | 'system';
export interface DemoLine { who: Who; name: string; text: string }
export interface Demo {
  id: string;
  tab: string;
  where: string;
  title: string;
  lines: DemoLine[];
  log: [event: string, result: string][];
  note: string;
}

export const DEMOS: Demo[] = [
  {
    id: 'whatsapp', tab: 'WhatsApp agent', where: 'agents portal · live chat', title: 'It answers first and knows when to stop.',
    lines: [
      { who: 'customer', name: 'Customer', text: 'Hi, I booked the wrong class. Can I move to Sunday?' },
      { who: 'agent', name: 'Agent', text: 'I can help with that. What name is the booking under?' },
      { who: 'customer', name: 'Customer', text: 'Meera' },
      { who: 'agent', name: 'Agent', text: 'Thanks, Meera. A paid booking is changed by our team, so I am passing this on with your details.' },
      { who: 'person', name: 'Rohit, studio team', text: 'Hi Meera, you are in for Sunday at 9:00.' },
    ],
    log: [['Sorted message', 'change a booking'], ['Saved answer', 'name'], ['Handed over', 'studio team'], ['Agent paused', '4 hours']],
    note: 'When a person replies, the agent goes quiet. A customer who writes STOP gets no more bot messages.',
  },
  {
    id: 'workflow', tab: 'Workflow decision', where: 'workflows portal · run', title: 'It asks when it is not sure.',
    lines: [
      { who: 'system', name: 'Trigger', text: 'New support ticket: “Charged twice for one class.”' },
      { who: 'agent', name: 'AI decision', text: 'Refund request. 64% sure, and this workflow needs 80%.' },
      { who: 'system', name: 'Approval', text: 'Is this a refund request? Sent to Asha.' },
      { who: 'person', name: 'Asha, owner', text: 'Yes, refund.' },
      { who: 'agent', name: 'Workflow', text: 'Ticket updated and the finance team told.' },
    ],
    log: [['Decision', '64%, needs 80%'], ['Asked', 'a person'], ['Answered', 'approved'], ['Run', 'finished']],
    note: 'You set how sure it must be. Every step keeps its input, its output and its time.',
  },
  {
    id: 'ask', tab: 'Ask your business', where: 'intel portal · question', title: 'It shows where the answer came from.',
    lines: [
      { who: 'person', name: 'Asha, owner', text: 'Why did bookings drop last week?' },
      { who: 'agent', name: 'Answer', text: 'Two classes were cancelled on Tuesday [1], and three customers wrote that the deposit step failed [2].' },
      { who: 'system', name: 'Sources', text: '[1] Bookings, Tuesday classes. [2] Support, three tickets about deposits.' },
    ],
    log: [['Searched', 'your own records'], ['Sources', '2 named'], ['Changed', 'nothing']],
    note: 'Answers come from your records and notes, and each statement names the record behind it.',
  },
  {
    id: 'mcp', tab: 'Your own AI app', where: 'Claude · connected to crm', title: 'It works as you, inside your limits.',
    lines: [
      { who: 'person', name: 'You, in Claude', text: 'Which leads have had no follow-up this week? Set a reminder for each.' },
      { who: 'agent', name: 'Claude', text: 'I found 4 leads. Adding reminders changes data in the CRM. Shall I go ahead?' },
      { who: 'person', name: 'You, in Claude', text: 'Yes.' },
      { who: 'agent', name: 'Claude', text: 'Done. 4 reminders are set for Monday.' },
    ],
    log: [['Read leads', 'ok'], ['Added reminders', 'ok, 4 times'], ['Reason given', 'saved'], ['Signed in as', 'you']],
    note: 'Read only is the default. You choose the portal and switch changes on yourself.',
  },
];

// ---- Where agents work in the portals ----
export const AGENT_JOBS = [
  { icon: 'mail', portal: 'agents', title: 'WhatsApp agents', body: 'Build one on a canvas, test it without sending anything, then let it answer, collect details and hand over.' },
  { icon: 'users', portal: 'support', title: 'First reply in live chat', body: 'AI answers from your published articles. When it cannot help, the chat goes to your team.' },
  { icon: 'target', portal: 'crm', title: 'A second pair of hands on leads', body: 'Ask about a lead, get an email draft or a reminder to accept, and read a summary after a call.' },
  { icon: 'repeat', portal: 'workflows', title: 'Workflows that can decide', body: 'Describe the work and AI draws the steps. Decisions below your limit go to a person.' },
  { icon: 'chart', portal: 'intel', title: 'Answers from your own data', body: 'Ask in plain words. Each statement names the record it came from.' },
  { icon: 'spark', portal: 'marketing', title: 'Posts and campaigns, drafted', body: 'Captions for each network, content ideas and a quality check before anything is published.' },
] as const satisfies readonly { icon: IconName; portal: string; title: string; body: string }[];

// ---- Guardrails ----
export const GUARDRAILS = [
  ['Same access as the person', 'An AI app sees only what the person who connected it may see. Remove the person and the connection ends with them.'],
  ['Read only first', 'Changing data is a separate permission. Risky steps, such as deleting, also need a clear yes.'],
  ['A spending limit', 'Set an AI allowance per person, channel and app. When it is used up, the next call stops.'],
  ['An off switch', 'Turn off one AI feature or pause every workflow from the portal.'],
  ['A written record', 'See who or what acted, which tool it used, the reason it gave and how it ended.'],
  ['Your own model account', 'You connect the AI provider, so the key, the bill and the choice of model stay with you.'],
] as const;

// ---- How one change ships ----
export const SHIP_STEPS = [
  { who: 'Agent', title: 'Writes the plan', body: 'It reads the PRD and our standards, then lists what will change and how it will be tested.' },
  { who: 'Person', title: 'Approves the plan', body: 'An engineer corrects it or sends it back. No code is written before this.' },
  { who: 'Agent', title: 'Writes code and tests', body: 'Every app uses the same architecture and components, so agents start from patterns that already work.' },
  { who: 'CI', title: 'Runs the checks', body: 'Unit, end-to-end and load tests run on GitHub Actions. A red check blocks the change.' },
  { who: 'Person', title: 'Reviews and releases', body: 'An engineer reads the change. You approve the release to production and to the stores.' },
] as const;

export const AI_FAQ = [
  ['Does AI write all of the code?', 'Agents write the plan, the code and the tests. Engineers set the standards and the architecture, and review each change before it merges.'],
  ['Can an agent change my data without asking?', 'Only where you allowed it. AI apps start as read only, and steps such as deleting need a clear yes each time. A workflow you switch on runs the steps you drew.'],
  ['Which AI model do you use?', 'In the portals you connect your own provider account, and you can choose the model for each AI feature.'],
  ['What happens when AI is off or over its limit?', 'The portals keep working. The AI step stops or goes to a person, and the log says why.'],
  ['Do I need AI in my app?', 'No. The app can launch without any AI feature. The portals and the MCP connection are there when you want them.'],
] as const;
