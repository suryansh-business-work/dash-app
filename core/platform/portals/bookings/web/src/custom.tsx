/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { BookingsPage } from './bookings/BookingsPage.tsx';
import { CalendarPage } from './CalendarPage.tsx';
import { CheckIn } from './CheckIn.tsx';
import { EventsPage } from './events/EventsPage.tsx';
import { SeriesSection } from './events/SeriesSection.tsx';
import { MeetingsSection } from './meetings/Meetings.tsx';
import { InsightsPage } from './InsightsPage.tsx';
import { SettingsSection } from './setup/SettingsPage.tsx';
import { PlacesSection, ResourcesSection, ServicesSection } from './setup/SetupPages.tsx';
import { Today } from './Today.tsx';

export const custom: CustomSections = {
  today: Today, calendar: CalendarPage, bookings: BookingsPage, events: EventsPage, series: SeriesSection, 'check-in': CheckIn, notetaker: MeetingsSection, services: ServicesSection, resources: ResourcesSection, places: PlacesSection,
  settings: SettingsSection, insights: InsightsPage,
};
