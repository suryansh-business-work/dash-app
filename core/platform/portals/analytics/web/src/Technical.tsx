import type { TechnicalArea } from './api.ts';
import { Dashboard } from './Dashboards.tsx';

const page = (area: TechnicalArea, description: string, empty: string) => function TechnicalPage({ title }: Readonly<{ title: string }>) {
  return <Dashboard title={title} area={area} description={description} empty={empty} told="platform" />;
};

/** Dashboards of the platform itself, for its team only: what the Tech portal measures, and what every portal tells about its tools and errors. */
export const ServerUse = page(
  'server',
  'How busy the server is and how full its memory and disk are, from a reading every five minutes in the Tech portal. The newest reading is there.',
  'No reading was taken in this period.',
);
export const DatabaseUse = page(
  'database',
  'How large the database is, what makes it grow and how fast it answers, from an hourly reading in the Tech portal. It holds the databases that portal may look into.',
  'No reading was taken in this period.',
);
export const AnswerTimes = page(
  'answers',
  'How long the portals and their tools take, and how often a server had an error. Each portal is asked for its health every 15 minutes, and tells how long every call of a tool took. Nobody is named.',
  'No portal was asked and no tool was called in this period.',
);
export const BackgroundJobs = page(
  'background',
  'Background jobs of all portals that failed, and when they failed last. A portal tells only of a run that failed, so a job that is not here had no failure or did not run.',
  'No background job failed in this period.',
);
export const ServerKeys = page(
  'keys',
  'Configuration keys that are needed and not set, per service and environment, from the key list in the Tech portal. Only counts come here, never a key or its value.',
  'The key list in the Tech portal has nothing for this period.',
);
export const StressTests = page(
  'stress',
  'Stress tests by scenario: how many ran to their end, failed requests, requests per second, the slowest answers and the most users at once. From the stress tests in Tests, which only the platform team sees.',
  'No stress test was started in this period.',
);
