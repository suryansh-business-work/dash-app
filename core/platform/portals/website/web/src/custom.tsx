import type { CustomSections } from '@dashapp/platform-ui';
import { FormSettings } from './audience/FormSettings.tsx';
import { Newsletter } from './audience/Newsletter.tsx';
import { Submissions } from './audience/Submissions.tsx';
import { BannerResults } from './banners/BannerResults.tsx';
import { Applications } from './careers/Applications.tsx';
import { Careers } from './careers/Careers.tsx';
import { CareerSettings } from './careers/CareerSettings.tsx';
import { Blog, Entries, Newsroom, Products, Solutions } from './content/Content.tsx';
import { Freelancers } from './gigs/Freelancers.tsx';
import { Gigs } from './gigs/Gigs.tsx';
import { GigSettings } from './gigs/GigSettings.tsx';
import { Images } from './images/Images.tsx';
import { ErrorPages } from './sites/ErrorPages.tsx';
import { Navigation } from './sites/Navigation.tsx';
import { PartnerPages } from './sites/PartnerPages.tsx';
import { Sites } from './sites/Sites.tsx';
import { Captions } from './videos/Captions.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  sites: Sites,
  entries: Entries,
  'error-pages': ErrorPages,
  navigation: Navigation,
  'partner-pages': PartnerPages,
  blog: Blog,
  newsroom: Newsroom,
  solutions: Solutions,
  products: Products,
  images: Images,
  captions: Captions,
  'banner-results': BannerResults,
  careers: Careers,
  applications: Applications,
  'career-settings': CareerSettings,
  gigs: Gigs,
  freelancers: Freelancers,
  'gig-settings': GigSettings,
  submissions: Submissions,
  newsletter: Newsletter,
  'form-settings': FormSettings,
};
