import type { CustomSections } from '@dashapp/platform-ui';
import { Bank } from './Bank.tsx';
import { Announcements, Attendance, Checklists, Records } from './care.tsx';
import { Expenses } from './Expenses.tsx';
import { Goals, Reviews, Trainings } from './growth.tsx';
import { HandOver } from './HandOver.tsx';
import { Home } from './Home.tsx';
import { Leave } from './Leave.tsx';
import { Meetings } from './Meetings.tsx';
import { MyRecord } from './MyRecord.tsx';
import { Notices, NoticesBell } from './Notices.tsx';
import { People } from './People.tsx';
import { Payslips } from './Payslips.tsx';
import { Policies } from './Policies.tsx';
import { Requests } from './Requests.tsx';
import { Salary } from './Salary.tsx';
import { Targets } from './Targets.tsx';
import { TeamPage } from './Team.tsx';
import { TeamCalendar } from './TeamCalendar.tsx';
import { Tickets } from './Tickets.tsx';
import { TrackedHours } from './TrackedHours.tsx';

/** Pages for the `custom` sections in portal.json, and the bell in the header. */
export const custom: CustomSections = {
  header: NoticesBell,
  overview: Home,
  notices: Notices,
  'my-record': MyRecord,
  policies: Policies,
  leave: Leave,
  calendar: TeamCalendar,
  announcements: Announcements,
  attendance: Attendance,
  'tracked-hours': TrackedHours,
  meetings: Meetings,
  records: Records,
  checklists: Checklists,
  targets: Targets,
  goals: Goals,
  reviews: Reviews,
  trainings: Trainings,
  people: People,
  team: TeamPage,
  'hand-over': HandOver,
  requests: Requests,
  tickets: Tickets,
  payslips: Payslips,
  salary: Salary,
  bank: Bank,
  expenses: Expenses,
};
