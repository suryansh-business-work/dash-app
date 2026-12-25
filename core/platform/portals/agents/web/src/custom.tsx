import type { CustomSections } from '@dashapp/platform-ui';
import { Bots } from './Bots.tsx';
import { Chats } from './Chats.tsx';
import { EventLog } from './Log.tsx';
import { Numbers } from './Numbers.tsx';
import { Report } from './Report.tsx';
import { Runs } from './Runs.tsx';
import { Settings } from './Settings.tsx';
import { WaitingBell } from './Waiting.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  header: WaitingBell,
  bots: Bots,
  numbers: Numbers,
  settings: Settings,
  chats: Chats,
  report: Report,
  runs: Runs,
  log: EventLog,
};
