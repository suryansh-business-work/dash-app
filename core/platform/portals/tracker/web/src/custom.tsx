/** The Time Tracker's own pages, by section id (`../../portal.json`). */
import type { CustomSections } from '@dashapp/platform-ui';
import { Activity } from './Activity.tsx';
import { Approvals } from './Approvals.tsx';
import { Billing } from './Billing.tsx';
import { Board } from './Board.tsx';
import { Devices } from './Devices.tsx';
import { Downloads } from './Downloads.tsx';
import { Health } from './Health.tsx';
import { Live } from './Live.tsx';
import { Messages } from './Messages.tsx';
import { MyTime } from './MyTime.tsx';
import { OffComputer } from './OffComputer.tsx';
import { Overview } from './Overview.tsx';
import { People } from './People.tsx';
import { Releases } from './Releases.tsx';
import { Reports } from './Reports.tsx';
import { Settings } from './Settings.tsx';
import { Sprints } from './Sprints.tsx';

export const custom: CustomSections = {
  overview: Overview, 'my-time': MyTime, 'off-computer': OffComputer, messages: Messages, downloads: Downloads, live: Live, activity: Activity, approvals: Approvals, reports: Reports,
  billing: Billing, people: People, devices: Devices, settings: Settings, releases: Releases, board: Board, sprints: Sprints, health: Health,
};
